use super::*;
use powerio::{BalancedNetwork, Branch, Bus, BusId, BusType, Generator, Hvdc, Load};
use powerio_prob::DcPfInstance;
use serde_json::json;

fn case() -> BalancedNetwork {
    let buses = vec![
        Bus::new(BusId(7), BusType::Ref, 115.),
        Bus::new(BusId(8), BusType::Pq, 115.),
    ];
    let line = Branch::new(BusId(7), BusId(8), 0.01, 0.1);
    let mut net = BalancedNetwork::in_memory("schedule", 75., buses, vec![line]);
    net.buses_mut()[1].vm = 0.97;
    net.buses_mut()[1].va = -3.75;
    let mut reference = Generator::new(BusId(7));
    reference.pg = 30.;
    let mut off = Generator::new(BusId(8));
    off.in_service = false;
    let mut local = Generator::new(BusId(8));
    local.pg = 15.;
    net.generators_mut().extend([reference, off, local]);
    net.loads_mut().push(Load::new(BusId(8), 45., 6.));
    net
}

fn near(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-11 * b.abs().max(1.), "{a} != {b}");
}

#[test]
fn a_partial_dispatch_names_prepared_rows_in_megawatts() {
    let raw = case();
    for net in [&raw, &raw.to_normalized().unwrap()] {
        let model = DcModel::from_network(net).unwrap();
        // Normalization removes the offline machine.
        let local = if net.is_normalized() { 2 } else { 3 };
        assert_eq!(model.gen_ids, [1, local]);
        let before = operating_point(&model, &Basis::Setpoints).unwrap();
        assert_eq!(before.pg, model.gen_pg);
        near(before.flow[0], 0.4);
        assert!(before.stated.is_none());
        let point = operating_point(&model, &Basis::Dispatch(vec![(local, 7.5)])).unwrap();
        near(point.pg[0], 0.4);
        near(point.pg[1], 0.1);
        near(point.flow[0], 0.5);
        assert_eq!(point.psh, [0., 0.]);
        near(point.injection[0], 0.4);
        near(point.injection[1], -0.5);
        assert_eq!(model.gen_pg, before.pg);
        let shed = committed_injection(&model, &point.pg, &[0., 0.1]).unwrap();
        near(shed[1], -0.4);
    }
}

#[test]
fn unknown_offline_duplicate_and_nonfinite_rows_fail() {
    let model = DcModel::from_network(&case()).unwrap();
    for row in [0, 2, 4] {
        let e = dispatch(&model, &Basis::Dispatch(vec![(row, 10.)])).unwrap_err();
        assert_eq!(e.code, ErrorCode::UnknownElement);
    }
    for rows in [
        vec![(3, 5.), (3, 7.)],
        vec![(1, f64::NAN)],
        vec![(3, f64::INFINITY)],
    ] {
        assert_eq!(
            dispatch(&model, &Basis::Dispatch(rows)).unwrap_err().code,
            ErrorCode::InvalidInput
        );
    }
    assert!(committed_injection(&model, &[1.], &[0., 0.]).is_err());
    assert!(committed_injection(&model, &model.gen_pg, &[0.]).is_err());
    assert!(committed_injection(&model, &model.gen_pg, &[0., f64::NAN]).is_err());
}

#[test]
fn native_and_projected_converters_inject_once_and_cannot_be_redispatched() {
    let mut net = case();
    let mut line = Hvdc::new(BusId(7), BusId(8));
    line.pf = 12.;
    line.pt = 11.;
    net.hvdc_mut().push(line);
    for source in [&net, &net.to_normalized().unwrap()] {
        let projected = DcModel::from_network(source).unwrap();
        let native =
            DcModel::from_instance(&DcPfInstance::from_network(source.clone()).unwrap()).unwrap();
        for dc in [&projected, &native] {
            let p = operating_point(dc, &Basis::Setpoints).unwrap();
            near(p.injection[0], 18. / 75.);
            near(p.injection[1], -19. / 75.);
            near(p.flow[0], 19. / 75.);
        }
        assert_eq!(projected.k, native.k + 2);
        for (j, &row) in projected.gen_ids.iter().enumerate() {
            if projected.gen_synthetic[j] {
                let e = dispatch(&projected, &Basis::Dispatch(vec![(row, 7.)])).unwrap_err();
                assert!(e.message.contains("projected terminal"));
            }
        }
    }
}

#[test]
fn all_flow_and_loss_combinations_match_the_terminal_balance() {
    let model = DcModel::from_network(&case()).unwrap();
    let stated = stated_flows(&model).unwrap();
    let (pf, pt) = (stated.from[0], stated.to[0]);
    let half = 0.5 * (pf + pt);
    assert!(half > 0.);
    for (flows, losses, p) in [
        (FlowBase::Dc, Losses::None, 0.4),
        (FlowBase::Dc, Losses::Stated, 0.4 + half),
        (FlowBase::StatedAc, Losses::None, pf - half),
        (FlowBase::StatedAc, Losses::Stated, pf),
    ] {
        let options = BaseFlows::new(flows, losses);
        let result = operating_point_with(&model, &Basis::Setpoints, options).unwrap();
        near(result.flow[0], p);
        let take = if flows == FlowBase::Dc && losses == Losses::Stated {
            half
        } else {
            0.
        };
        near(result.injection[0], 0.4 - take);
        near(result.injection[1], -0.4 - take);
        if options == BaseFlows::default() {
            assert!(result.stated.is_none());
        } else {
            assert_eq!(result.stated, Some(stated.check.clone()));
            let error =
                operating_point_with(&model, &Basis::Dispatch(vec![(3, 1.)]), options).unwrap_err();
            assert!(error.message.contains("original setpoints"));
        }
    }
}

#[test]
fn stated_flows_do_not_invoke_a_dc_solve() {
    let mut net = case();
    net.branches_mut()[0].x = 0.;
    let model = DcModel::from_network(&net).unwrap();
    assert!(operating_point(&model, &Basis::Setpoints).is_err());
    let point = operating_point_using(
        &model,
        &Basis::Setpoints,
        BaseFlows::new(FlowBase::StatedAc, Losses::None),
        |_| panic!("unexpected DC solve"),
    )
    .unwrap();
    assert!(point.stated.is_some());
    assert!(point.flow[0].is_finite());
}

#[test]
fn the_schedule_and_loss_choices_round_trip() {
    let dispatch = Basis::Dispatch(vec![(3, 13.)]);
    let value = serde_json::to_value(&dispatch).unwrap();
    assert_eq!(value, json!({"kind":"dispatch","dispatch":[[3,13.0]]}));
    assert_eq!(serde_json::from_value::<Basis>(value).unwrap(), dispatch);
    assert_eq!(
        serde_json::to_value(Basis::default()).unwrap(),
        json!({"kind":"setpoints"})
    );
    assert!(serde_json::from_value::<Basis>(json!({"kind":"dispatch"})).is_err());
    assert_eq!(
        serde_json::from_value::<BaseFlows>(json!({})).unwrap(),
        BaseFlows::default()
    );
    let opt: BaseFlows =
        serde_json::from_value(json!({"flows":"stated-ac","losses":"stated"})).unwrap();
    assert_eq!(opt, BaseFlows::new(FlowBase::StatedAc, Losses::Stated));
    assert_eq!(
        serde_json::to_value(opt).unwrap(),
        json!({"flows":"stated_ac","losses":"stated"})
    );
}
