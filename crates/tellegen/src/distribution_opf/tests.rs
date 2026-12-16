use super::*;
use powerio::PioModule;
use powerio_dist::{
    Configuration, DistBus, DistGenerator, DistIbr, DistLine, DistLineCode, DistLoad,
    IbrPrimeMover, IbrTopology, MulticonductorNetwork, VoltageSource,
};

fn phase() -> Vec<String> {
    vec!["a".into()]
}

fn feeder() -> MulticonductorNetwork {
    let mut net = MulticonductorNetwork::named("harbor");
    net.buses_mut().push(DistBus::new("quay", phase()));
    let mut inland = DistBus::new("inland", phase());
    inland.v_min = Some(205.0);
    inland.v_max = Some(248.0);
    net.buses_mut().push(inland);
    net.sources_mut().push(VoltageSource::new(
        "shore",
        "quay",
        phase(),
        vec![230.0],
        vec![0.0],
    ));
    net.line_codes_mut().push(DistLineCode::new(
        "wire",
        vec![vec![0.48]],
        vec![vec![0.12]],
    ));
    let mut line = DistLine::new("pier", "quay", "inland", phase(), phase(), "wire", 1.0);
    line.i_max = Some(vec![14.0]);
    line.s_max = Some(vec![3000.0]);
    net.lines_mut().push(line);
    net.loads_mut().push(DistLoad::new(
        "pump",
        "inland",
        phase(),
        Configuration::Wye,
        vec![2200.0],
        vec![450.0],
    ));
    let mut local = DistGenerator::new(
        "roof",
        "inland",
        phase(),
        Configuration::Wye,
        vec![340.0],
        vec![0.0],
    );
    local.p_min = Some(vec![0.0]);
    local.p_max = Some(vec![1450.0]);
    local.q_min = Some(vec![-350.0]);
    local.q_max = Some(vec![350.0]);
    local.s_max = Some(vec![1500.0]);
    net.generators_mut().push(local);
    net
}

fn instance() -> McAcOpfInstance {
    McAcOpfInstance::from_network(feeder()).unwrap()
}

fn request() -> Dispatch {
    Dispatch {
        controls: vec![DispatchBounds {
            target: ChannelId {
                kind: DeviceKind::Generator,
                device: "roof".into(),
                channel: 0,
            },
            active_w: [75.0, 1100.0],
            reactive_var: [0.0, 0.0],
        }],
        ..Dispatch::default()
    }
}

#[test]
fn controls_are_opt_in_and_explicit_zero_stays_fixed() {
    let source = instance();
    let fixed = DispatchPlan::new(&source, &Dispatch::default()).unwrap();
    let g = &fixed.instance.network().generators()[0];
    assert_eq!(g.p_min, Some(vec![340.0]));
    assert_eq!(g.p_max, Some(vec![340.0]));
    let active = DispatchPlan::new(&source, &request()).unwrap();
    assert_eq!(active.objective, Objective::SourceImport);
    let g = &active.instance.network().generators()[0];
    assert_eq!(g.p_min, Some(vec![75.0]));
    assert_eq!(g.p_max, Some(vec![1100.0]));
    assert_eq!(g.q_min, Some(vec![0.0]));
    assert_eq!(g.q_max, Some(vec![0.0]));
    assert_eq!(g.s_max, Some(vec![1500.0]));
    assert_eq!(source.network().generators(), feeder().generators());
    assert_eq!(source.network().sources(), feeder().sources());
}

#[test]
fn bad_controls_cannot_expand_physical_capability() {
    let source = instance();
    for active in [[0.0, 1451.0], [100.0, 0.0], [f64::NAN, 0.0], [-1.0, 0.0]] {
        let mut edits = request();
        edits.controls[0].active_w = active;
        assert!(DispatchPlan::new(&source, &edits).is_err());
    }
    let mut repeated = request();
    repeated.controls.push(repeated.controls[0].clone());
    assert!(DispatchPlan::new(&source, &repeated).is_err());
    let mut stale = request();
    stale.controls[0].target.channel = 1;
    assert!(DispatchPlan::new(&source, &stale).is_err());
    let mut constraints = source.constraints().clone();
    constraints.generator_capability = powerio_prob::ConstraintSelection::None;
    assert!(DispatchPlan::new(&source.with_constraints(constraints), &request()).is_err());
}

#[test]
fn costs_and_typed_modules_round_trip() {
    let mut network = feeder();
    network.sources_mut()[0].energy_cost_rate = Some(vec![0.22]);
    let pf = powerio_prob::McAcPfInstance::from_network(network.clone()).unwrap();
    let opf = McAcOpfInstance::from_network(network.clone()).unwrap();
    for value in [
        PioValue::MulticonductorNetwork(network.clone()),
        PioValue::McAcPfInstance(pf),
        PioValue::McAcOpfInstance(opf),
    ] {
        let input = crate::ir::serialize_module(&PioModule::new(value)).unwrap();
        let model = instance_from_module(&input).unwrap();
        let plan = DispatchPlan::new(&model, &request()).unwrap();
        assert_eq!(plan.objective, Objective::DispatchCost);
        assert_eq!(
            plan.instance.network().sources()[0].energy_cost_rate,
            Some(vec![0.22])
        );
        let mut import = request();
        import.objective = Objective::SourceImport;
        let plan = DispatchPlan::new(&model, &import).unwrap();
        assert_eq!(
            plan.instance.network().sources()[0].energy_cost_rate,
            Some(vec![1.0])
        );
        assert_eq!(model.network().sources(), network.sources());
        assert_eq!(model.network().generators(), network.generators());
    }
    let mut cost = request();
    cost.objective = Objective::DispatchCost;
    assert!(DispatchPlan::new(&instance(), &cost).is_err());
}

#[test]
fn identical_names_across_device_kinds_keep_separate_limits() {
    let mut net = feeder();
    let mut inverter = DistIbr::new(
        "roof",
        "inland",
        phase(),
        IbrTopology::SinglePhase,
        IbrPrimeMover::Pv,
        vec![800.0],
    );
    inverter.p_avail = Some(610.0);
    net.ibrs_mut().push(inverter);
    let instance = McAcOpfInstance::from_network(net).unwrap();
    let mut edits = request();
    let mut pv = edits.controls[0].clone();
    pv.target.kind = DeviceKind::Inverter;
    pv.active_w = [0.0, 590.0];
    edits.controls.push(pv);
    let plan = DispatchPlan::new(&instance, &edits).unwrap();
    assert_eq!(plan.channels[1].baseline_w, 610.0);
    assert_eq!(plan.instance.network().ibrs()[0].p_max, Some(vec![590.0]));
    assert_eq!(
        plan.instance.network().generators()[0].p_max,
        Some(vec![1100.0])
    );
    edits.controls[1].active_w = [0.0, 620.0];
    assert!(DispatchPlan::new(&instance, &edits).is_err());
}
