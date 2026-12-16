use super::*;
use crate::distribution::{plan, Request};
use crate::Region;
use tellegen::McComplex;

fn sample(feeder_kw: f64) -> Plan {
    let mut request = Request {
        region: Region::bbox(-0.1, -0.1, 0.1, 0.1, "streets"),
        seed: 73,
        settings: Default::default(),
    };
    request.settings.feeder_kw = feeder_kw;
    plan(
        request,
        include_str!("../circuit/synthetic-streets.json"),
        None,
    )
    .unwrap()
}

fn solved() -> (MulticonductorNetwork, McPfResult) {
    let n = sample(5000.).circuit(0, 1.).unwrap();
    let case = McAcPfInstance::from_network(n.clone()).unwrap();
    let r = solve_mc_ac_pf_instance(&case, &McPfOptions::default()).unwrap();
    (n, r)
}

#[test]
fn measured_peak_light_and_idle_are_qualified_at_both_sector_limits() {
    for limit in [5000., 100.] {
        let p = sample(limit);
        for f in 0..p.feeders.len() {
            for k in [1., 0.3, 0.] {
                let c = p.check(f, Demand::Fraction(k)).unwrap();
                assert!(c.passed(), "{c:?}");
                assert!(c.iterations > 0 && c.kcl_residual_a < 1e-5);
                assert!(c.winding.ratio >= 0. && c.line.ratio >= 0.);
                if limit == 5000. && k == 1. {
                    let percent = c.head_unbalance_pct.unwrap();
                    assert!((5.0..=15.).contains(&percent), "{c:?}");
                }
            }
        }
    }
}

#[test]
fn gates_are_inclusive_and_require_original_law_convergence() {
    let mut c = sample(5000.).check(0, Demand::Hour(8)).unwrap();
    c.min_service.pu = 0.95;
    c.max_service.pu = 1.05;
    c.line.ratio = 1.;
    c.winding.ratio = 1.;
    assert!(c.passed());
    c.converged = false;
    assert!(!c.passed());
    c.converged = true;
    c.original_loads = false;
    assert!(!c.passed());
    c.original_loads = true;
    c.winding.ratio = 1.00001;
    assert!(!c.passed());
    c.winding.ratio = 1.;
    c.max_service.pu = 1.05001;
    assert!(!c.passed());
}

#[test]
fn loss_of_one_phase_angle_breaks_line_voltage_even_with_nominal_phase_magnitudes() {
    let (n, mut r) = solved();
    let meter = n
        .buses()
        .iter()
        .find(|b| b.id.starts_with("meter_") && b.terminals.len() == 4)
        .unwrap();
    for t in r
        .terminals
        .iter_mut()
        .filter(|t| t.bus == meter.id && t.terminal != "4")
    {
        t.voltage = McComplex {
            re: 480. / 3_f64.sqrt(),
            im: 0.,
        };
    }
    let (min, _) = service_voltages(&n, &r).unwrap();
    assert_eq!(min.pu, 0.);
    assert_eq!(min.bus, meter.id);
    assert_eq!(min.nominal_v, 480.);
}

#[test]
fn limits_include_receiving_neutrals_split_legs_and_three_phase_coils() {
    let (n, mut r) = solved();
    let line = &n.lines()[0];
    let port = r
        .element_ports
        .iter_mut()
        .find(|p| p.element == line.name && p.bus == line.bus_to && p.terminal == "4")
        .unwrap();
    port.current_into_element = McComplex {
        re: 0.,
        im: 2. * line.i_max.as_ref().unwrap()[3],
    };
    let leg = n.transformers().iter().find(|t| t.phases == 1).unwrap();
    let port = r
        .element_ports
        .iter_mut()
        .find(|p| p.element == leg.name && p.bus == leg.windings[2].bus && p.terminal == "2")
        .unwrap();
    port.power_into_element = McComplex {
        re: leg.windings[2].s_rating,
        im: 0.,
    };
    let (wire, coil) = thermal(&n, &r).unwrap();
    assert_eq!(wire.ratio, 2.);
    assert_eq!(wire.terminal, "4");
    assert_eq!(coil.ratio, 2.);
    assert_eq!(coil.terminal, "2");
    assert_eq!(coil.quantity, Quantity::ApparentVa);

    let pad = n.transformers().iter().find(|t| t.phases == 3).unwrap();
    let port = r
        .element_ports
        .iter_mut()
        .find(|p| p.element == pad.name && p.terminal == "1")
        .unwrap();
    port.power_into_element = McComplex {
        re: pad.windings[0].s_rating,
        im: 0.,
    };
    let (_, coil) = thermal(&n, &r).unwrap();
    assert_eq!(coil.ratio, 3.);
    assert_eq!(coil.element, pad.name);
    r.element_ports.retain(|p| p.element != pad.name);
    assert!(thermal(&n, &r).is_err());
}

#[test]
fn typed_circuit_topology_must_still_cover_every_planned_customer() {
    let p = sample(5000.);
    let mut n = p.circuit(0, 1.).unwrap();
    let f = &p.feeders[0];
    let mut missing = n.clone();
    missing.loads_mut().retain(|load| load.bus != "meter_0");
    assert!(radial(f, &missing).is_err());
    let to = n.lines()[0].bus_to.clone();
    n.lines_mut()[0].bus_from = to;
    assert!(radial(f, &n).is_err());
}

#[test]
fn thermal_ties_keep_the_first_equipment_unless_a_limit_is_crossed() {
    assert!(!heavier(0.45966783121305677, 0.4596678312130516));
    assert!(heavier(0.45968, 0.45967));
    assert!(heavier(1. + f64::EPSILON, 1.));
    assert!(!heavier(1., 1. + f64::EPSILON));
}
