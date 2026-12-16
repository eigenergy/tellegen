use super::*;
use crate::contingency::ac::tests::{near, radial};
use powerio::network::{ShuntBlock, SwitchedShuntControl, SwitchedShuntMode};
use powerio::{BusId, Shunt};

#[test]
fn a_stage_compares_with_the_original_state_and_keeps_accepted_settings() {
    let mut net = radial();
    let mut shunt = Shunt::new(BusId(42), 0., 0.);
    shunt.control = Some(SwitchedShuntControl::new(
        SwitchedShuntMode::Continuous,
        1.,
        1.,
        vec![ShuntBlock::new(6, 5.)],
    ));
    net.shunts_mut().push(shunt);
    let mut model = AcModel::from_network(&net).unwrap();
    model.case_controls.switched_shunts = Some(true);
    let stages = staged_power_flow(&mut model, &Basis::Setpoints, 1e-11).unwrap();
    assert_eq!(stages.len(), 3);
    assert!(stages.iter().all(StageReport::came_up));
    assert!(stages[0].max_dv > 0.03);
    near(stages[0].rms_dv, stages[0].max_dv / 2_f64.sqrt());
    near(stages[1].max_dv, 0.);
    near(stages[2].max_dv, 0.);
    near(stages[2].max_dtheta_deg, 0.09_f64.asin().to_degrees());
    near(model.buses.vm0[1], 1.);
    assert!(model.switched_shunts[0].b0 > 0.15);
}

#[test]
fn an_unset_case_flag_leaves_a_bank_locked() {
    let mut net = radial();
    let mut shunt = Shunt::new(BusId(42), 0., 0.);
    shunt.control = Some(SwitchedShuntControl::new(
        SwitchedShuntMode::Discrete,
        1.01,
        0.99,
        vec![ShuntBlock::new(6, 5.)],
    ));
    net.shunts_mut().push(shunt);
    let mut model = AcModel::from_network(&net).unwrap();
    assert_eq!(model.case_controls.switched_shunts, None);
    let reports = staged_power_flow(&mut model, &Basis::Setpoints, 1e-10).unwrap();
    assert_eq!(reports.len(), 3);
    near(model.switched_shunts[0].b0, 0.);
    near(reports[0].max_dv, reports[2].max_dv);
    assert_eq!(reports[2].iterations, 0);
}

#[test]
fn an_unsolved_first_stage_stops_without_promoting_its_last_iterate() {
    let mut net = radial();
    net.loads_mut().clear();
    net.loads_mut()
        .push(powerio::Load::new(BusId(42), 0., -15.));
    net.generators_mut()[0].pg = 0.;
    net.buses_mut()[1].vm = 0.02;
    let mut model = AcModel::from_network(&net).unwrap();
    let original = model.buses.vm0.clone();
    assert!(staged_power_flow(&mut model, &Basis::Setpoints, 0.).is_err());
    let reports = staged_power_flow(&mut model, &Basis::Setpoints, 1e-8).unwrap();
    assert_eq!(reports.len(), 1);
    assert_eq!(reports[0].status, PfStatus::Diverged);
    assert!(!reports[0].came_up());
    assert_eq!(model.buses.vm0, original);
}
