//! Choose a generator schedule and the active powers to use before an outage.

use serde::{Deserialize, Serialize};

use super::assembly::dc_pf;
use super::error::{invalid, Result};
use super::stated::{stated_flows, StatedCheck};
use super::DcModel;
use crate::{EngineError, ErrorCode};

/// Scheduled generation for a study. Unspecified generators retain
/// their setpoints. The reference balances any remaining mismatch.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    content = "dispatch",
    rename_all = "snake_case",
    deny_unknown_fields
)]
#[non_exhaustive]
pub enum Basis {
    /// Use the generation in the case.
    #[default]
    Setpoints,
    /// Unique pairs of one-based prepared generator row and output in MW.
    Dispatch(Vec<(usize, f64)>),
}

/// How to obtain the initial active power on each branch.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum FlowBase {
    /// Solve a DC power flow at the selected schedule.
    #[default]
    Dc,
    /// Evaluate the physical terminal powers at the stored bus voltages.
    #[serde(alias = "stated-ac")]
    StatedAc,
}

/// Active losses to carry into the initial flow.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Losses {
    /// Use lossless flows, taking the midpoint for stated AC powers.
    #[default]
    None,
    /// Use the stored voltage profile to estimate AC losses.
    Stated,
}

/// Default to a lossless DC solve. Only the original setpoints may
/// accompany stated powers or losses.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct BaseFlows {
    pub flows: FlowBase,
    pub losses: Losses,
}

impl BaseFlows {
    pub fn new(flows: FlowBase, losses: Losses) -> Self {
        Self { flows, losses }
    }
}

/// Scheduled powers and the resulting initial flows, all in per unit.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct OperatingPoint {
    /// Generator schedules in dense online order, before slack balancing.
    pub pg: Vec<f64>,
    /// Load shed at each bus. Starts at zero.
    pub psh: Vec<f64>,
    /// Scheduled net bus injections including any AC loss withdrawals
    /// requested for a DC solve. Shunts and phase terms are applied later.
    pub injection: Vec<f64>,
    /// Active powers in dense branch order.
    pub flow: Vec<f64>,
    /// Reconstruction checks whenever stored voltages contributed powers.
    pub stated: Option<StatedCheck>,
}

/// Combine a dense generator schedule and bus load shedding with fixed
/// demand and DC link injections. All inputs and results are in per unit.
pub fn committed_injection(model: &DcModel, pg: &[f64], psh: &[f64]) -> Result<Vec<f64>> {
    if pg.len() != model.k
        || model.gen_bus.len() != model.k
        || psh.len() != model.n
        || model.demand.len() != model.n
        || model.hvdc.len() != model.n
    {
        return Err(invalid(format!(
            "expected {} generator schedules and {} bus entries",
            model.k, model.n
        )));
    }
    let mut injection: Vec<f64> = (0..model.n)
        .map(|i| psh[i] - model.demand[i] + model.hvdc[i])
        .collect();
    for (&bus, &p) in model.gen_bus.iter().zip(pg) {
        let entry = injection
            .get_mut(bus)
            .ok_or_else(|| invalid(format!("unknown generator bus index {bus}")))?;
        *entry += p;
    }
    if injection.iter().any(|v| !v.is_finite()) {
        return Err(invalid("net bus injections must be finite"));
    }
    Ok(injection)
}

/// Apply a partial schedule to a copy. The row numbers come from
/// [`DcModel::gen_ids`]. Out-of-service machines and projected terminals
/// cannot receive a schedule. This step does not optimize dispatch.
pub fn dispatch(model: &DcModel, basis: &Basis) -> Result<Vec<f64>> {
    if model.gen_pg.len() != model.k
        || model.gen_ids.len() != model.k
        || model.gen_synthetic.len() != model.k
        || !model.base_mva.is_finite()
        || model.base_mva <= 0.
    {
        return Err(invalid("invalid generator columns or power base"));
    }
    let mut pg = model.gen_pg.clone();
    if let Basis::Dispatch(dispatch) = basis {
        let mut seen = vec![false; model.k];
        for &(row, mw) in dispatch {
            // PowerIO enumerates online rows in prepared table order.
            let j = model.gen_ids.binary_search(&row).map_err(|_| {
                EngineError::new(
                    ErrorCode::UnknownElement,
                    format!("generator row {row} is absent or out of service"),
                )
            })?;
            if model.gen_synthetic[j] {
                return Err(invalid(format!(
                    "generator row {row} represents a projected terminal. Change its device schedule"
                )));
            }
            if seen[j] {
                return Err(invalid(format!(
                    "duplicate dispatch for generator row {row}"
                )));
            }
            seen[j] = true;
            pg[j] = mw / model.base_mva;
        }
    }
    if pg.iter().any(|p| !p.is_finite()) {
        return Err(invalid("generator schedules must be finite in per unit"));
    }
    Ok(pg)
}

/// Solve the lossless DC base at a schedule.
pub fn operating_point(model: &DcModel, basis: &Basis) -> Result<OperatingPoint> {
    operating_point_with(model, basis, BaseFlows::default())
}

/// Select DC or stated powers and the treatment of losses.
pub fn operating_point_with(
    model: &DcModel,
    basis: &Basis,
    base: BaseFlows,
) -> Result<OperatingPoint> {
    operating_point_using(model, basis, base, |injection| {
        dc_pf(model, injection).map(|solution| solution.f)
    })
}

pub(crate) fn operating_point_using(
    model: &DcModel,
    basis: &Basis,
    base: BaseFlows,
    dc_flows: impl FnOnce(&[f64]) -> Result<Vec<f64>>,
) -> Result<OperatingPoint> {
    if base != BaseFlows::default() && !matches!(basis, Basis::Setpoints) {
        return Err(invalid("stated AC flows and losses require the original setpoints. Use a lossless DC solve for a different dispatch"));
    }
    let pg = dispatch(model, basis)?;
    let psh = vec![0.; model.n];
    let mut injection = committed_injection(model, &pg, &psh)?;
    let (flow, stated) = match (base.flows, base.losses) {
        (FlowBase::Dc, Losses::None) => (dc_flows(&injection)?, None),
        (FlowBase::Dc, Losses::Stated) => {
            let read = stated_flows(model)?;
            for (p, loss) in injection.iter_mut().zip(read.loss_withdrawal(model)) {
                *p -= loss;
            }
            (dc_flows(&injection)?, Some(read.check))
        }
        (FlowBase::StatedAc, losses) => {
            let read = stated_flows(model)?;
            let flow = match losses {
                Losses::None => read.midpoint(),
                Losses::Stated => read.from,
            };
            (flow, Some(read.check))
        }
    };
    Ok(OperatingPoint {
        pg,
        psh,
        injection,
        flow,
        stated,
    })
}

#[cfg(test)]
mod tests;
