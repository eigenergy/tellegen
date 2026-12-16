use super::*;
use crate::contingency::ac::{
    stored_state_mismatch,
    tests::{near, radial},
};

fn radial_model() -> AcModel {
    AcModel::from_network(&radial()).unwrap()
}

#[test]
fn threshold_is_an_apparent_power_and_closure_has_the_injection_sign() {
    let mut model = radial_model();
    let basis = Basis::Setpoints;
    let selective = model.closure(&basis, 46.).unwrap();
    assert_eq!(selective.held(), 1);
    assert_eq!(selective.buses[0].bus, 42);
    near(selective.buses[0].p, 0.45);
    near(selective.buses[0].q, 0.15);
    let full = model.closure(&basis, 0.).unwrap();
    near(full.mw(), 90.);
    near(full.mvar(), 15.);
    assert_eq!(model.hold(&full).unwrap(), 2);
    for (p, q) in stored_state_mismatch(&model, &basis).unwrap() {
        near(p, 0.);
        near(q, 0.);
    }
    assert!(model.hold(&full).is_err());
}

#[test]
fn a_closure_survives_serialization_and_a_change_of_per_unit_base() {
    let mut model = radial_model();
    let input = Closure {
        min_mva: 0.5,
        base_mva: 50.,
        buses: vec![HeldBus {
            bus: 42,
            p: 0.9,
            q: 0.3,
        }],
    };
    let text = serde_json::to_string(&input).unwrap();
    model.hold(&serde_json::from_str(&text).unwrap()).unwrap();
    let held = model.dc.preparation.closure.as_ref().unwrap();
    near(held.base_mva, 100.);
    near(held.mw(), 45.);
    near(held.mvar(), 15.);
    near(model.buses.p_load[1][0], 0.);
    near(model.buses.q_load[1][0], 0.);
}

#[test]
fn a_bad_last_row_cannot_leave_a_partially_applied_closure() {
    let mut model = radial_model();
    let basis = Basis::Setpoints;
    let before = stored_state_mismatch(&model, &basis).unwrap();
    let valid = model.closure(&basis, 0.).unwrap();
    for threshold in [f64::INFINITY, -1., f64::NAN] {
        assert!(model.closure(&basis, threshold).is_err());
    }
    for invalid in [0., -1., f64::NAN, f64::INFINITY] {
        let mut c = valid.clone();
        c.base_mva = invalid;
        assert!(model.hold(&c).is_err());
    }
    for row in [
        valid.buses[0],
        HeldBus {
            bus: 911,
            p: 0.,
            q: 0.,
        },
        HeldBus {
            bus: 42,
            p: 0.2,
            q: f64::INFINITY,
        },
    ] {
        let mut c = valid.clone();
        c.buses[1] = row;
        assert!(model.hold(&c).is_err());
        assert!(model.dc.preparation.closure.is_none());
        assert_eq!(stored_state_mismatch(&model, &basis).unwrap(), before);
    }
}
