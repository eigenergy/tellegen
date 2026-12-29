//! Cross-check a named DC screen against fresh solves at the same setpoints.
#![cfg(feature = "contingency")]

use powerio::{
    apply_updates, BalancedNetwork, BranchSusceptanceFormula, BusId, CalculationUpdate,
    ComponentId, ContingencyAction, ContingencySet, DcBusSpecification, DcPfInstance, Diagnostic,
    MonitorStatement, MonitoredSet, OperatingPointUpdate, PioModule, PioValue, Source,
    SubsystemSet,
};
use powerio_tx::HvdcTreatment;
use tellegen::contingency::{
    engine::Screener,
    list::ContingencyListReport,
    report::{IslandPolicy, OutageStatus, ScreenOptions},
    Basis, ContingencyList, DcModel, Rating,
};

mod adapter;
mod benchmark;
mod coverage;
mod dispatch;
use adapter::*;

// Unmodified MATPOWER case9, PowerIO tests/data/case9.m, blob af12acf2bf6578362a0ad2d9a13bf2db518ee95e.
const CASE: &[u8] = include_bytes!("../data/case9.m");
const CON: &str = "CONTINGENCY 'same'
OPEN BRANCH FROM BUS 4 TO BUS 5 CKT 1
END
CONTINGENCY 'same'
OPEN BRANCH FROM BUS 7 TO BUS 8 CKT 1
END
CONTINGENCY 'radial'
OPEN BRANCH FROM BUS 1 TO BUS 4 CKT 1
END
CONTINGENCY 'absent'
OPEN BRANCH FROM BUS 4 TO BUS 5 CKT ZZ
END
END
";
const SUB: &str = "SUBSYSTEM 'pair'\nBUS 4\nBUS 5\nEND\nEND\n";
const MON: &str = "MONITOR BRANCH FROM BUS 5 TO BUS 6 CKT 1\nEND\n";
const FORMULA: BranchSusceptanceFormula = BranchSusceptanceFormula::SeriesSusceptanceNoPhaseShift;

fn read(name: &str, bytes: &[u8]) -> PioModule<BalancedNetwork> {
    let source = Source::from_memory(name, bytes.to_vec()).unwrap();
    tellegen::ir::balanced_module(powerio::parse(source).unwrap()).unwrap()
}

fn pf(net: BalancedNetwork) -> DcPfInstance {
    DcPfInstance::from_network_with_hvdc(net, HvdcTreatment::FixedInjection)
        .unwrap()
        .with_branch_susceptance_formula(FORMULA)
}

fn run(load: f64, generation: f64) -> Batch {
    let mut source = read("case9.m", CASE);
    let net = source.value_mut();
    net.loads_mut()
        .iter_mut()
        .find(|l| l.bus == BusId(5))
        .unwrap()
        .p = load;
    net.generators_mut()
        .iter_mut()
        .find(|g| g.bus == BusId(3))
        .unwrap()
        .pg = generation;
    Batch::bind(
        pf(net.clone()),
        source.diagnostics(),
        CON,
        SUB,
        MON,
        Rating::A,
    )
    .unwrap()
}

fn near(actual: f64, expected: f64) {
    assert!(
        (actual - expected).abs() < 1e-6,
        "{actual} vs {expected} MW"
    );
}

fn ir(pf: &DcPfInstance) -> String {
    tellegen::ir::serialize_module(&PioModule::new(PioValue::DcPfInstance(pf.clone()))).unwrap()
}

fn opened(batch: &Batch, position: usize) -> DcPfInstance {
    let Binding::Open(id, loads) = &batch.input.bindings[position] else {
        panic!("unbound outage")
    };
    let mut post = batch.base.clone();
    let trip = OperatingPointUpdate::BranchInService {
        branch: id.clone(),
        in_service: false,
    };
    apply_updates(&mut post, &[CalculationUpdate::OperatingPoint(trip)]).unwrap();
    assert_eq!(post.specifications(), batch.base.specifications());
    assert_eq!(post.branch_susceptance_formula(), FORMULA);
    assert_eq!(post.hvdc_treatment(), HvdcTreatment::FixedInjection);
    let mut expected = batch.base.network().clone();
    let line = expected
        .branches_mut()
        .iter_mut()
        .find(|b| b.uid.as_deref() == Some(id.local_id()))
        .unwrap();
    assert!(line.in_service);
    line.in_service = false;
    assert_eq!(
        ir(&post),
        ir(&batch.base.clone().with_network(expected).unwrap())
    );
    if loads.is_empty() {
        return post;
    }
    // Take each removed load out of service and restate the bus injections.
    let mut network = post.network().clone();
    for removed in loads {
        let load = network
            .loads_mut()
            .iter_mut()
            .find(|l| l.uid.as_deref() == Some(removed.local_id()))
            .unwrap();
        assert!(load.in_service);
        load.in_service = false;
    }
    pf(network)
}

// Case9 has neither shunts nor taps. Check each nodal balance and the
// terminal law independently of the monitored subset and native violations.
fn replay(input: &DcPfInstance, monitor: &ComponentId) -> (f64, f64, f64) {
    use tellegen::contingency::{assembly::dc_pf, basis::committed_injection};
    let model = DcModel::from_instance(input).unwrap();
    let injection = committed_injection(&model, &model.gen_pg, &vec![0.; model.n]).unwrap();
    let solved = dc_pf(&model, &injection).unwrap();
    let net = input.network();
    let mut balance = vec![0.; net.buses().len()];
    let mut flows = vec![f64::NAN; net.branches().len()];
    assert_eq!(model.bus_ids, (1..=9).collect::<Vec<_>>());
    assert_eq!(model.base_mva, 100.);
    assert_eq!(model.ref_bus, 0);
    assert_eq!(
        input.specifications()[0],
        DcBusSpecification::Reference { va_degrees: 0. }
    );
    near(solved.va[0], 0.);
    for (e, &pu) in solved.f.iter().enumerate() {
        let raw = model.branch_source_rows[e].unwrap();
        let b = &net.branches()[raw];
        let (i, j) = (b.from.0 - 1, b.to.0 - 1);
        let mw = pu * 100.;
        let w = b.x / (b.r * b.r + b.x * b.x);
        near(
            mw,
            if b.in_service {
                100. * w * (solved.va[i] - solved.va[j])
            } else {
                0.
            },
        );
        flows[raw] = mw;
        balance[i] += mw;
        balance[j] -= mw;
    }
    let slack = solved.reference_injection * 100.;
    let mut residual: f64 = 0.;
    for (i, spec) in input.specifications().iter().enumerate() {
        let expected = match spec {
            DcBusSpecification::Reference { .. } => slack,
            DcBusSpecification::NetActivePower { p_mw } => *p_mw,
            _ => panic!("unexpected case9 bus"),
        };
        residual = residual.max((balance[i] - expected).abs());
        near(balance[i], expected);
    }
    let solution = powerio::DcPfSolution::new(
        input.clone().into(),
        powerio::Termination::Converged,
        solved.va.iter().map(|a| a.to_degrees()).collect(),
        balance,
        flows.clone(),
        flows.iter().map(|p| -p).collect(),
        vec![],
    )
    .unwrap();
    let encoded =
        tellegen::ir::serialize_module(&PioModule::new(PioValue::DcPfSolution(solution))).unwrap();
    let decoded = tellegen::ir::deserialize_module(&encoded).unwrap();
    let PioValue::DcPfSolution(solution) = decoded.value() else {
        panic!("wrong solution type")
    };
    assert_eq!(solution.termination(), &powerio::Termination::Converged);
    assert_eq!(ir(solution.instance()), ir(input));
    (
        solution
            .branch_from_active_flow(monitor.local_id())
            .unwrap(),
        slack,
        residual,
    )
}

fn verify(batch: &Batch, position: usize, mw: f64) -> f64 {
    let brute = batch
        .screen
        .case_brute_force(&batch.list.cases()[position], &batch.options)
        .unwrap();
    let line = brute
        .iter()
        .find(|b| b.uid.as_deref() == Some(batch.input.monitor.local_id()))
        .unwrap();
    let (fresh, slack, residual) = replay(&opened(batch, position), &batch.input.monitor);
    near(mw, batch.sign * line.post_mw);
    near(mw, batch.sign * fresh);
    println!(
        "position={position} batch={mw:.12} brute={:.12} replay={fresh:.12} residual={residual:e}",
        batch.sign * line.post_mw,
        fresh = batch.sign * fresh
    );
    slack
}

#[test]
fn case9() {
    for (name, load, generation, slack, base_mw, connected) in [
        ("A", 90., 85., 67., -61.047828899, [-90., 15.]),
        ("B", 107., 85., 84., -63.349088540, [-107., 15.]),
        ("C", 90., 95., 57., -67.148066066, [-90., 5.]),
    ] {
        let batch = run(load, generation);
        let (report, rows) = batch.all();
        let input = &batch.input;
        assert_eq!(
            (
                report.total,
                report.screened,
                report.splits_network,
                report.unresolved
            ),
            (4, 2, 1, 1)
        );
        assert!(report.violations.is_empty());
        assert_eq!(report.monitored[0].rate_a_mw, Some(150.));
        assert_eq!(input.expanded.cases[0].name, input.expanded.cases[1].name);
        let original = ContingencyList::from_set(input.selections.clone())
            .with_subsystems(input.subsystems.clone());
        assert_eq!(batch.screen.expand(&original).set, input.expanded);
        let base = report.monitored[0].pre_mw * batch.sign;
        let (fresh, reference, residual) = replay(&batch.base, &input.monitor);
        near(base, base_mw);
        near(base, fresh);
        near(reference, slack);
        println!("{name} base={base:.12} slack={reference:.12} residual={residual:e}");
        assert_eq!(rows.len(), 4);
        for (i, row) in rows.into_iter().enumerate() {
            assert_eq!(row.position, i);
            match (i, row.outcome) {
                (0 | 1, Outcome::Measured(mw)) => {
                    near(mw, connected[i]);
                    near(verify(&batch, i, mw), slack);
                }
                (2, Outcome::Split) => {}
                (3, Outcome::Unresolved(reason)) => assert_eq!(
                    reason,
                    "no_such_branch: OPEN LINE FROM BUS 4 TO BUS 5 CIRCUIT ZZ"
                ),
                other => panic!("{other:?}"),
            }
        }
    }
}
