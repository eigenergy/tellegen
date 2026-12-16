//! AC studies retain the prepared DC network's equipment and bus order.

pub mod model;
pub use model::{
    AcBranches, AcBuses, AcGens, AcModel, BusRole, CaseControls, Rating, SwitchedShunt, TapControl,
    TapTarget,
};

mod chord;
pub mod closure;
pub mod controls;
pub mod cpf;
pub mod newton;
pub(crate) mod share;
pub mod solution;
mod stages;
pub(crate) mod system;

pub use closure::{Closure, HeldBus, CLOSURE_MVA};
pub use controls::{QLimit, QLimits, Switching};
pub use cpf::{CpfOptions, CpfPoint, CpfStop, CpfTrace, WeakBus};
pub use newton::{Adjust, ControlCap, Controls, PfOptions, PfStatus, Slack, Start, Step};
pub use stages::{staged_power_flow, StageReport};

pub use solution::{
    AcSolution, BranchFlowRow, BusVoltageRow, GenOutputRow, PowerFlowReport, SwitchedShuntRow,
};

#[cfg(test)]
mod tests;

use crate::contingency::basis::{dispatch, Basis};
use crate::contingency::error::Result;
use newton::{AcState, AcWorkspace};
use system::AcSystem;

/// Solve a single operating point. Inspect the status and any unsettled controls.
pub fn power_flow(model: &AcModel, basis: &Basis, opts: &PfOptions) -> Result<AcSolution> {
    opts.validate()?;
    let pg = dispatch(&model.dc, basis)?;
    let sys = AcSystem::new(model, &[])?;
    let mut state = AcState::initial(model, &sys, &pg, opts);
    let mut work = AcWorkspace::new(&sys);
    let outcome = newton::solve(&sys, model, &mut state, &mut work, opts);
    Ok(AcSolution::from_state(&sys, model, &state, outcome))
}

/// Network power minus the stored net injection at each bus, in per unit.
/// Use the case voltages even when they differ from active control setpoints.
pub fn stored_state_mismatch(model: &AcModel, basis: &Basis) -> Result<Vec<(f64, f64)>> {
    let pg = dispatch(&model.dc, basis)?;
    let sys = AcSystem::new(model, &[])?;
    let state = AcState::base(model, &sys, &pg, Start::Case);
    let (va, vm) = (&model.buses.va0, &model.buses.vm0);
    let mut s = vec![(0.0, 0.0); sys.n];
    newton::injections(&sys, &state, va, vm, &mut s);
    let mut injected: Vec<(f64, f64)> = vec![(0.0, 0.0); sys.n];
    for (j, &k) in model.dc.gen_bus.iter().enumerate() {
        injected[k].0 += pg[j];
        injected[k].1 += model.gens.qg[j];
    }
    Ok((0..sys.n)
        .map(|k| {
            let at = |c: &[f64; 3]| c[0] + c[1] * vm[k] + c[2] * vm[k] * vm[k];
            (
                s[k].0 - injected[k].0 + at(&model.buses.p_load[k]),
                s[k].1 - injected[k].1 + at(&model.buses.q_load[k]),
            )
        })
        .collect())
}

pub mod screen;
pub use screen::{
    AcScreenOptions, AcViolation, FlowChange, Loading, VoltageBand, VoltageIssue, VoltageViolation,
};

mod limits;
pub use limits::LimitRow;
pub mod base;
pub mod engine;
pub mod report;
pub use base::{AcBase, AcSetup, BaseFailure, BringUp, STAGE_TOLERANCE};
pub use engine::{AcContingencyDetail, AcContinuation, AcFlowRow, AcScreener};
pub use report::{
    AcBaseSummary, AcCaseRow, AcLineRow, AcListReport, AcOutageRow, AcResult, AcScreenReport,
    AcViolationRow, BaseVoltageRow, BranchIdentity, VoltageViolationRow,
};

mod oracle;
