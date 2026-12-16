use super::controls::{requirement, QLimit, NO_SHUNT};
use super::model::AcModel;
use super::newton::{self, AcState};
use super::system::AcSystem;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[non_exhaustive]
pub struct LimitRow {
    pub bus: usize,
    pub limit: crate::contingency::ac::QLimit,
    pub q_mvar: f64,
    pub q_min_mvar: f64,
    pub q_max_mvar: f64,
}

impl LimitRow {
    pub(super) fn new(
        model: &AcModel,
        state: &AcState,
        k: usize,
        limit: QLimit,
        q: f64,
    ) -> LimitRow {
        let base = model.dc.base_mva;
        LimitRow {
            bus: model.dc.report_bus(k),
            limit,
            q_mvar: q * base,
            q_min_mvar: state.q_min[k] * base,
            q_max_mvar: state.q_max[k] * base,
        }
    }
}

pub(crate) fn beyond_rows(
    model: &AcModel,
    sys: &AcSystem,
    state: &AcState,
    tol: f64,
) -> Vec<LimitRow> {
    let mut s = vec![(0.0, 0.0); sys.n];
    newton::injections(sys, state, &state.va, &state.vm, &mut s);
    (0..model.dc.n)
        .filter(|&k| {
            state.hold[k].is_some()
                && state.limit[k] == QLimit::Free
                && state.regulator[k] == NO_SHUNT
        })
        .filter_map(|k| {
            let q = requirement(model, state, &s, k);
            let limit = if q > state.q_max[k] + tol {
                QLimit::Max
            } else if q < state.q_min[k] - tol {
                QLimit::Min
            } else {
                return None;
            };
            Some(LimitRow::new(model, state, k, limit, q))
        })
        .collect()
}
