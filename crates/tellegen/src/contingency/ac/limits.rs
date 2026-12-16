use super::controls::{requirement, QLimit, NO_SHUNT};
use super::model::AcModel;
use super::newton::{self, AcState};
use super::system::AcSystem;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[non_exhaustive]
#[serde(try_from = "WireLimit")]
pub struct LimitRow {
    pub bus: usize,
    pub limit: crate::contingency::ac::QLimit,
    pub q_mvar: f64,
    /// Negative infinity (JSON null) only for an unbounded lower side.
    pub q_min_mvar: f64,
    /// Positive infinity (JSON null) only for an unbounded upper side.
    pub q_max_mvar: f64,
}

// Keep both keys required. JSON encodes an infinite bound as null,
// whereas binary formats can carry the original IEEE value.
#[derive(Deserialize)]
struct WireLimit {
    bus: usize,
    limit: QLimit,
    q_mvar: f64,
    #[serde(deserialize_with = "read_bound")]
    q_min_mvar: Option<f64>,
    #[serde(deserialize_with = "read_bound")]
    q_max_mvar: Option<f64>,
}

fn read_bound<'de, D: serde::Deserializer<'de>>(input: D) -> Result<Option<f64>, D::Error> {
    if input.is_human_readable() {
        Option::<f64>::deserialize(input)
    } else {
        f64::deserialize(input).map(Some)
    }
}

impl TryFrom<WireLimit> for LimitRow {
    type Error = &'static str;

    fn try_from(row: WireLimit) -> Result<Self, Self::Error> {
        let q_min_mvar = row.q_min_mvar.unwrap_or(f64::NEG_INFINITY);
        let q_max_mvar = row.q_max_mvar.unwrap_or(f64::INFINITY);
        let active = match row.limit {
            QLimit::Min => q_min_mvar,
            QLimit::Max => q_max_mvar,
            QLimit::Free => return Err("a reactive limit row requires min or max"),
        };
        if !row.q_mvar.is_finite()
            || !active.is_finite()
            || q_min_mvar.is_nan()
            || q_max_mvar.is_nan()
            || q_min_mvar > q_max_mvar
        {
            return Err("expected finite MVAr output and an active bound in an ordered pair");
        }
        Ok(Self {
            bus: row.bus,
            limit: row.limit,
            q_mvar: row.q_mvar,
            q_min_mvar,
            q_max_mvar,
        })
    }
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
