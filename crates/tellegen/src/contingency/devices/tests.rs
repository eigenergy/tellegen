use super::*;
use powerio::{Branch, Bus, Hvdc, PioModule};
use serde_json::json;
fn near(a: f64, b: f64) {
    assert!(
        (a - b).abs() <= 2e-12 * b.abs().max(1.0),
        "got {a:.15e}, expected {b:.15e}"
    );
}
fn line(f: usize, t: usize, x: f64) -> Branch {
    let mut b = Branch::new(BusId(f), BusId(t), 0.0, x);
    b.rate_a = 100.0;
    b.rate_b = 110.0;
    b.rate_c = 120.0;
    b
}
fn grid(n: usize, lines: Vec<Branch>) -> BalancedNetwork {
    let buses = (1..=n)
        .map(|i| {
            Bus::new(
                BusId(i),
                if i == 1 { BusType::Ref } else { BusType::Pq },
                115.0,
            )
        })
        .collect();
    let mut net = BalancedNetwork::in_memory("circuit", 100.0, buses, lines);
    let mut g = Generator::new(BusId(1));
    g.pg = 40.;
    g.pmin = 0.;
    g.pmax = 500.;
    g.qmin = -500.;
    g.qmax = 500.;
    net.generators_mut().push(g);
    net
}
fn module(case: serde_json::Value) -> PioModule<powerio::PioValue> {
    powerio::parse(
        powerio::Source::from_memory("network.json", serde_json::to_vec(&case).unwrap()).unwrap(),
    )
    .unwrap()
}
fn base_doc() -> serde_json::Value {
    json!({"network":{
        "caseid":{"fields":["rev","sbase","basfrq"],"data":[35,100,60]},
        "bus":{"fields":["ibus","name","baskv","ide","vm","va"],"data":[[1,"A",115,3,1,0],[2,"B",115,1,1,0],[3,"C",230,1,1,0]]},
        "generator":{"fields":["ibus","machid","pg","qg","qt","qb","vs","ireg","mbase","stat","pt","pb"],"data":[[1,"1",50,0,100,-100,1,0,100,1,500,0]]},
        "acline":{"fields":["ibus","jbus","ckt","rpu","xpu","stat"],"data":[[1,2,"A",0.01,0.09,1],[2,3,"B",0.01,0.11,1]]}
    }})
}
#[test]
fn converters_follow_the_dc_balance_and_the_regulated_voltage_base() {
    for pf in [0.8_f64, -0.8] {
        let mut doc = base_doc();
        doc["network"]["vscdc"] = json!({
            "fields":["name","mdc","rdc","ibus1","type1","mode1","dcset1","acset1","aloss1","ibus2","type2","mode2","dcset2","acset2","aloss2","smax2","maxq2","minq2","vsreg2","rmpct2"],
            "data":[["link",1,2,1,2,2,-40,pf,100,2,1,1,220,1.02,120,45,90,-90,3,62.5]]});

        let m = crate::ir::balanced_module(module(doc)).unwrap();
        let source = m.value();
        let projection = project(source, true).unwrap();
        assert_eq!(source.generators().len(), 1);
        assert!(source.hvdc()[0].in_service);

        let gens = projection.network.generators();
        assert_eq!(gens.len(), 3);
        let (a, b) = (&gens[1], &gens[2]);
        near(a.pg, -40.0);
        near(a.qg, 30.0 * pf.signum());
        assert!(!a.voltage_regulation_on && b.voltage_regulation_on);
        let current = (b.pg + 0.120) / 220.;
        let residual = 40.0 - 0.1 - 0.120 - b.pg - 2.0 * current * current;
        assert!(residual.abs() < 1e-8 + 1e-11 * 40.);
        near(b.qmax, (45.0 * 45.0 - b.pg * b.pg).sqrt());
        near(b.qmin, -b.qmax);
        assert_eq!(b.regulated_bus, Some(BusId(3)));
        near(b.vg, 1.02);

        near(shares(&projection.network)[b.uid.as_deref().unwrap()], 62.5);
        assert_eq!(projection.report.lines, vec![(0, [1, 2])]);
        assert_eq!(
            gens.iter().map(link).collect::<Vec<_>>(),
            vec![None, Some(0), Some(0)]
        );
        assert!(project(&projection.network, true).is_err());
        let mut invalid = source.clone();
        invalid.hvdc_mut()[0].qmint = f64::NAN;
        assert!(project(&invalid, true).is_err());
        let omitted = project(source, false).unwrap();
        assert_eq!(omitted.report.ignored, 1);
        assert!(!omitted.network.hvdc()[0].in_service);
        assert_eq!(omitted.network.generators().len(), 1);
    }
}
#[test]
fn lcc_zero_overlap_has_analytic_reactive_demand_and_no_double_injection() {
    let mut net = grid(2, vec![line(1, 2, 0.2)]);
    let mut dc = Hvdc::new(BusId(1), BusId(2));
    dc.pf = 36.0;
    dc.pt = 36.;
    let e = 150.0;
    let voltage = 0.8 * 3.0 * std::f64::consts::SQRT_2 * e / std::f64::consts::PI;
    dc.extras.insert("psse_dc_vschd".into(), json!(voltage));
    for key in ["psse_dc_rectifier_tail", "psse_dc_inverter_tail"] {
        dc.extras
            .insert(key.into(), json!([1, 50, 0, 0, 0, e, 1, 1]));
    }
    net.hvdc_mut().push(dc);
    for normalized in [false, true] {
        let net = if normalized {
            net.to_normalized().unwrap()
        } else {
            net.clone()
        };

        let p = project(&net, true).unwrap();
        let base = if normalized { 1. } else { 100. };
        assert_eq!(p.report.lcc_lines, 1);
        near(p.report.lcc_mvar, 54.);
        near(p.network.generators()[1].pg / base, -0.36);
        near(p.network.generators()[2].pg / base, 0.36);
        for g in &p.network.generators()[1..] {
            near(g.qg / base, -0.27);
        }
        assert!(p.network.hvdc().iter().all(|d| !d.in_service));
        assert!(net.hvdc()[0].in_service);
    }
    net.hvdc_mut()[0]
        .extras
        .insert("psse_dc_vschd".into(), json!(500.));

    assert!(project(&net, true)
        .unwrap_err()
        .contains("no operating point"));
    assert!(net.hvdc()[0].in_service);
}

#[test]
fn a_shunt_compensator_retains_the_remote_bus_and_participation() {
    let mut doc = base_doc();
    doc["network"]["facts"] = json!({"fields":["name","ibus","jbus","mode","vset","shmx","fcreg","rmpct"],"data":[["A",2,0,1,1.015,36.0,3,27.0]]});

    let m = crate::ir::balanced_module(module(doc)).unwrap();
    let projected = project(m.value(), true).unwrap();
    let g = &projected.network.generators()[1];
    assert!(is_synthetic(g));
    assert_eq!(projected.report.svcs, 1);
    assert_eq!(g.regulated_bus, Some(BusId(3)));
    near(g.vg, 1.015);
    near(g.qmin, -36.);
    near(g.qmax, 36.);
    near(shares(&projected.network)[g.uid.as_deref().unwrap()], 27.);
    assert!(m.value().static_var_compensators()[0].in_service);
    assert!(!projected.network.static_var_compensators()[0].in_service);
}

#[test]
fn scheduled_injections_must_be_finite() {
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let mut net = grid(2, vec![line(1, 2, 0.1)]);
        let mut link = Hvdc::new(BusId(1), BusId(2));
        link.pf = bad;
        link.pt = 10.;
        net.hvdc_mut().push(link);
        assert!(project(&net, true).is_err());
    }
}

#[test]
fn voltage_regulation_keeps_active_terminal_power_in_both_unit_systems() {
    let mut net = grid(2, vec![line(1, 2, 0.1)]);
    let mut svc = StaticVarCompensator::new(BusId(2), -0.01, 0.01);
    svc.regulating = true;
    svc.voltage_setpoint_kv = 115.;
    svc.p = 1.75;
    net.static_var_compensators_mut().push(svc);
    for source in [&net, &net.to_normalized().unwrap()] {
        let projection = project(source, true).unwrap();
        let generator = &projection.network.generators()[1];
        assert!(generator.voltage_regulation_on);
        near(generator.pg / source.per_unit_base(), -0.0175);
        assert_eq!(
            (generator.pmin, generator.pmax),
            (generator.pg, generator.pg)
        );
    }
}

#[test]
fn missing_endpoints_fail_while_existing_isolated_terminals_are_omitted() {
    let mut net = grid(2, vec![]);
    net.buses_mut()[1].kind = BusType::Isolated;
    let mut link = Hvdc::new(BusId(1), BusId(2));
    link.pf = 12.;
    link.pt = 11.;
    net.hvdc_mut().push(link);
    let projected = project(&net, true).unwrap();
    assert_eq!(projected.report.inactive_hvdc, [0]);
    assert_eq!(projected.network.generators().len(), 1);
    net.hvdc_mut()[0].to = BusId(7);
    assert!(project(&net, true).is_err());
}

#[test]
fn a_power_factor_must_be_possible_at_the_terminal_active_power() {
    for pf in [-1.4_f64, -1., 0., 1., 1.4] {
        let mut doc = base_doc();
        doc["network"]["vscdc"] = json!({
            "fields":["name","mdc","rdc","ibus1","type1","mode1","dcset1","acset1","ibus2","type2","mode2","dcset2","acset2"],
            "data":[["Line",1,0,1,2,2,-40,pf,2,1,1,220,1.02]]
        });
        let imported = crate::ir::balanced_module(module(doc)).unwrap();
        let physical = imported.value();
        for source in [physical, &physical.to_normalized().unwrap()] {
            if pf.abs() == 1.0 {
                let prepared = project(source, true).unwrap();
                near(prepared.network.generators()[1].qg, 0.);
            } else {
                let err = project(source, true).unwrap_err();
                assert!(
                    err.contains("Line") && err.contains("bus 1") && err.contains("power factor"),
                    "{err}"
                );
            }
            assert!(source.hvdc()[0].in_service);
            assert!(project(source, false).is_ok());
        }
    }
}
