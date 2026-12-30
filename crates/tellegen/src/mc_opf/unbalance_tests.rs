//! The voltage unbalance factor cap (`vuf_max`).
use super::*;
use num_complex::Complex64 as C;
use powerio_dist::{
    Configuration, DistBus, DistGenerator, DistLine, DistLineCode, DistLoad, MulticonductorNetwork,
    VoltageSource,
};

fn names(xs: &[&str]) -> Vec<String> {
    xs.iter().map(|s| (*s).into()).collect()
}

/// A balanced source feeding one four-wire bus with a load mostly on phase a,
/// and a generator there that costs more than the grid.
fn network(cap: Option<f64>, generator: bool) -> MulticonductorNetwork {
    network_at(230.0, cap, generator)
}
/// The same network in per unit at another voltage: powers grow with its square.
fn network_at(volts: f64, cap: Option<f64>, generator: bool) -> MulticonductorNetwork {
    let watts = (volts / 230.0).powi(2);
    let wires = names(&["a", "b", "c", "n"]);
    let mut n = MulticonductorNetwork::new();
    let mut source = DistBus::new("s", wires.clone());
    source.grounded = names(&["n"]);
    n.buses_mut().push(source);
    let mut bus = DistBus::new("b", wires.clone());
    if let Some(cap) = cap {
        bus.extras.insert("vuf_max".into(), cap.into());
    }
    n.buses_mut().push(bus);
    let diagonal = |x: f64| -> Vec<Vec<f64>> {
        (0..4)
            .map(|i| (0..4).map(|j| if i == j { x } else { 0. }).collect())
            .collect()
    };
    n.line_codes_mut()
        .push(DistLineCode::new("c", diagonal(0.5), diagonal(0.1)));
    n.lines_mut().push(DistLine::new(
        "l",
        "s",
        "b",
        wires.clone(),
        wires.clone(),
        "c",
        1.,
    ));
    n.loads_mut().push(DistLoad::new(
        "d",
        "b",
        wires.clone(),
        Configuration::Wye,
        vec![4000. * watts, 500. * watts, 500. * watts],
        vec![0.; 3],
    ));
    if generator {
        let mut g = DistGenerator::new(
            "g",
            "b",
            wires.clone(),
            Configuration::Wye,
            vec![0.; 3],
            vec![0.; 3],
        );
        g.p_min = Some(vec![0.; 3]);
        g.p_max = Some(vec![4000. * watts; 3]);
        g.q_min = Some(vec![0.; 3]);
        g.q_max = Some(vec![0.; 3]);
        g.cost = Some(vec![1.0]);
        n.generators_mut().push(g);
    }
    let angle = 2.0 * std::f64::consts::PI / 3.0;
    let mut grid = VoltageSource::new(
        "grid",
        "s",
        wires,
        vec![volts, volts, volts, 0.],
        vec![0., -angle, angle, 0.],
    );
    grid.energy_cost_rate = Some(vec![0.2]);
    n.sources_mut().push(grid);
    n
}

fn solve(n: MulticonductorNetwork) -> Result<McOpfResult, McOpfError> {
    solve_mc_ac_opf_instance(
        Arc::new(McAcOpfInstance::from_network(n).unwrap()),
        &Default::default(),
    )
}

/// |V2| / |V1| at bus `b`, from the reported terminal voltages.
fn unbalance(result: &McOpfResult) -> f64 {
    let v = ["a", "b", "c"].map(|phase| {
        let t = result
            .terminals
            .iter()
            .find(|t| t.terminal.bus == "b" && t.terminal.terminal == phase)
            .unwrap();
        C::new(t.voltage_v[0], t.voltage_v[1])
    });
    let a = C::from_polar(1.0, 2.0 * std::f64::consts::PI / 3.0);
    let positive = v[0] + a * v[1] + a * a * v[2];
    let negative = v[0] + a * a * v[1] + a * v[2];
    negative.norm() / positive.norm()
}

fn generation(result: &McOpfResult) -> f64 {
    result
        .devices
        .iter()
        .find(|d| d.kind == powerio_matrix::McOpfDeviceKind::Generator)
        .unwrap()
        .coil_power_va
        .iter()
        .map(|p| p[0])
        .sum()
}

#[test]
fn a_binding_cap_is_met_by_dispatching_the_dearer_generator() {
    let free = solve(network(None, true)).unwrap();
    let natural = unbalance(&free);
    assert!(natural > 0.005, "{natural}");
    assert!(generation(&free) < 1.0);

    // A cap above the natural unbalance changes nothing.
    let loose = solve(network(Some(2.0 * natural), true)).unwrap();
    let scale = free.solution.objective().abs();
    assert!((loose.solution.objective() - free.solution.objective()).abs() < 1e-6 * scale);

    let cap = 0.5 * natural;
    let capped = solve(network(Some(cap), true)).unwrap();
    assert!(
        unbalance(&capped) <= cap * (1.0 + 1e-6),
        "{}",
        unbalance(&capped)
    );
    // It binds, and meeting it costs money.
    assert!(
        unbalance(&capped) >= cap * (1.0 - 1e-3),
        "{}",
        unbalance(&capped)
    );
    assert!(generation(&capped) > 100.0);
    assert!(capped.solution.objective() > free.solution.objective() * (1.0 + 1e-4));
}

#[test]
fn a_cap_nothing_can_meet_gives_no_solution() {
    let natural = unbalance(&solve(network(None, false)).unwrap());
    assert!(solve(network(Some(0.5 * natural), false)).is_err());
    // The limit belongs to the bus's voltage bounds and leaves with them.
    let instance = McAcOpfInstance::from_network(network(Some(0.5 * natural), false)).unwrap();
    let mut constraints = instance.constraints().clone();
    constraints.terminal_voltage_bounds = powerio_prob::ConstraintSelection::None;
    let relaxed = solve_mc_ac_opf_instance(
        Arc::new(instance.with_constraints(constraints)),
        &Default::default(),
    )
    .unwrap();
    assert!((unbalance(&relaxed) - natural).abs() < 1e-6);
}

#[test]
fn the_acceptance_check_sees_a_violated_cap() {
    use pounce_nl::nl_reader::NlTnlp;
    use pounce_rs::{ApplicationReturnStatus, IpoptApplication};
    use std::{cell::RefCell, rc::Rc};
    // Solve under a loose cap, then tighten the cap of the prepared problem
    // under the same point: the model's own row is no longer what is checked.
    let natural = unbalance(&solve(network(None, false)).unwrap());
    let instance = McAcOpfInstance::from_network(network(Some(2.0 * natural), false)).unwrap();
    let mut m = model::compile(initial::prepare(&instance, &Default::default()).unwrap()).unwrap();
    let t = Rc::new(RefCell::new(NlTnlp::try_new(m.problem.clone()).unwrap()));
    let mut app = IpoptApplication::new();
    app.initialize_with_options_str("linear_solver feral\nprint_level 0\ntol 1e-9\n")
        .unwrap();
    app.initialize().unwrap();
    assert_eq!(
        app.optimize_tnlp(t.clone()),
        ApplicationReturnStatus::SolveSucceeded
    );
    let t = t.borrow();
    let x = t.final_x().unwrap().to_vec();
    validate::check(&m, &x, t.final_obj(), 1e-6).unwrap();
    m.unbalance_limits[0].upper = 0.5 * natural;
    let Err(error) = validate::check(&m, &x, t.final_obj(), 1e-6) else {
        panic!("the tightened cap must fail the check");
    };
    assert_eq!(error.kind, McOpfErrorKind::PhysicalValidationFailure);
    let witness = error
        .violations
        .iter()
        .find(|v| v.quantity == "relative_limit_violation")
        .unwrap();
    assert_eq!(witness.component, "b:sequence:unbalance");
    // Twice the cap is a relative excess of one.
    assert!((witness.residual.unwrap() - 1.0).abs() < 1e-3);
}

#[test]
fn every_scaling_mode_meets_the_cap() {
    let natural = unbalance(&solve(network(None, true)).unwrap());
    let cap = 0.5 * natural;
    let reference = solve(network(Some(cap), true)).unwrap();
    for scaling in [
        McOpfScaling::PerUnit { power_base_va: 1e5 },
        McOpfScaling::ZonalAmpacity(McOpfAmpacityBases::default()),
    ] {
        let result = solve_mc_ac_opf_instance(
            Arc::new(McAcOpfInstance::from_network(network(Some(cap), true)).unwrap()),
            &McOpfOptions {
                scaling: scaling.clone(),
                ..Default::default()
            },
        )
        .unwrap();
        let scale = reference.solution.objective().abs();
        assert!(
            (result.solution.objective() - reference.solution.objective()).abs() < 1e-6 * scale,
            "{scaling:?}"
        );
        assert!(unbalance(&result) <= cap * (1.0 + 1e-6), "{scaling:?}");
    }
}

/// The cap row at an 11 kV bus is as large as at a 230 V bus, although the
/// working base is 230 V for both.
#[test]
fn the_cap_row_does_not_grow_with_the_voltage() {
    let row = |volts: f64, scaling: Option<McOpfScaling>| {
        let instance = McAcOpfInstance::from_network(network_at(volts, Some(0.02), true)).unwrap();
        let m = model::compile(initial::prepare(&instance, &Default::default()).unwrap()).unwrap();
        let row = (0..m.problem.m)
            .find(|&r| {
                m.dual_map.origins[m.dual_map.rows[r]].label
                    == "unbalance:b:sequence:unbalance:upper"
            })
            .unwrap();
        let factor = scaling.map_or(1.0, |scaling| {
            let resolved = scaling::resolve(&m, instance.network(), &scaling)
                .unwrap()
                .unwrap();
            resolved.factors.rows[row]
        });
        factor * pounce_nl::nl_reader::eval_expr(&m.problem.con_expr(row), &m.problem.x0)
    };
    for scaling in [
        None,
        Some(McOpfScaling::PerUnit { power_base_va: 1e6 }),
        Some(McOpfScaling::ZonalAmpacity(McOpfAmpacityBases::default())),
    ] {
        // Balanced at the source voltage: no negative sequence, |V1| at base.
        for volts in [230.0, 6350.0] {
            let value = row(volts, scaling.clone());
            assert!(
                (value + 1.0).abs() < 1e-9,
                "{volts} V, {scaling:?}: {value}"
            );
        }
    }
}

#[test]
fn a_medium_voltage_bus_meets_its_cap_in_every_mode() {
    let watts = (6350.0_f64 / 230.0).powi(2);
    let natural = unbalance(&solve(network(None, true)).unwrap());
    let cap = 0.5 * natural;
    let low = solve(network(Some(cap), true)).unwrap();
    let expected = low.solution.objective() * watts;
    for scaling in [
        McOpfScaling::Global,
        McOpfScaling::PerUnit { power_base_va: 1e6 },
        McOpfScaling::ZonalAmpacity(McOpfAmpacityBases::default()),
    ] {
        let result = solve_mc_ac_opf_instance(
            Arc::new(McAcOpfInstance::from_network(network_at(6350.0, Some(cap), true)).unwrap()),
            &McOpfOptions {
                power_base_va: 1e6,
                scaling: scaling.clone(),
                ..Default::default()
            },
        )
        .unwrap();
        let reached = unbalance(&result);
        assert!(
            reached <= cap * (1.0 + 1e-6) && reached >= cap * (1.0 - 1e-3),
            "{scaling:?}: {reached}"
        );
        // The same optimum in per unit as at 230 V.
        assert!(
            (result.solution.objective() - expected).abs() < 1e-5 * expected.abs(),
            "{scaling:?}: {} {expected}",
            result.solution.objective()
        );
    }
}

#[test]
fn the_dual_audit_runs_with_a_binding_cap() {
    let natural = unbalance(&solve(network(None, true)).unwrap());
    let result = solve_mc_ac_opf_instance(
        Arc::new(McAcOpfInstance::from_network(network(Some(0.5 * natural), true)).unwrap()),
        &McOpfOptions {
            collect_duals: true,
            ..Default::default()
        },
    )
    .unwrap();
    let duals = result.duals.as_ref().unwrap();
    // The cap's row carries a multiplier and the point is stationary with it.
    let row = duals
        .constraints
        .iter()
        .find(|c| c.identity.label == "unbalance:b:sequence:unbalance:upper")
        .unwrap();
    assert!(row.multiplier.abs() > 1e-6, "{}", row.multiplier);
    assert!(duals.kkt.stationarity_relative_inf < 1e-6);
}

#[test]
fn a_zero_cap_balances_the_bus() {
    let natural = unbalance(&solve(network(None, true)).unwrap());
    let half = solve(network(Some(0.5 * natural), true)).unwrap();
    let zero = solve(network(Some(0.0), true)).unwrap();
    assert!(unbalance(&zero) < 1e-6, "{}", unbalance(&zero));
    assert!(zero.solution.objective() > half.solution.objective());
    // The positive sequence voltage has no row to serve, so it is not lifted.
    let names = |cap| {
        let instance = McAcOpfInstance::from_network(network(Some(cap), true)).unwrap();
        model::compile(initial::prepare(&instance, &Default::default()).unwrap())
            .unwrap()
            .problem
            .var_names
            .iter()
            .filter(|name| name.contains(":positive"))
            .count()
    };
    assert_eq!((names(0.0), names(0.02)), (0, 2));
    // Without a generator nothing can remove the unbalance.
    assert!(solve(network(Some(0.0), false)).is_err());
}

#[test]
fn a_saved_result_keeps_its_cap() {
    let natural = unbalance(&solve(network(None, true)).unwrap());
    let print = |cap| {
        let instance = McAcOpfInstance::from_network(network(cap, true)).unwrap();
        let prep = initial::prepare(&instance, &Default::default()).unwrap();
        assert_eq!(prep.unbalance_limits.len(), usize::from(cap.is_some()));
        result::fingerprint(&prep.preparation, &prep.unbalance_limits).unwrap()
    };
    assert_ne!(print(None), print(Some(0.01)));
    assert_ne!(print(Some(0.02)), print(Some(0.01)));

    let capped = solve(network(Some(0.5 * natural), true)).unwrap();
    let read = McOpfResult::from_module_json(&capped.to_module_json().unwrap()).unwrap();
    assert_eq!(read.fingerprint, capped.fingerprint);
}

#[cfg(feature = "distribution-opf")]
#[test]
fn the_limit_analysis_reads_a_capped_study() {
    use crate::distribution_opf::{Dispatch, DispatchPlan, NonlinearOptions};
    let instance = McAcOpfInstance::from_network(network(Some(0.5), true)).unwrap();
    let study = DispatchPlan::new(&instance, &Dispatch::default())
        .unwrap()
        .nonlinear(&NonlinearOptions::default(), crate::SolveControl::new())
        .unwrap();
    assert_eq!(study.stopped, None);
    study.analyze().unwrap();
}
