use powerio::{BalancedNetwork, MonitoredSet, SubsystemSet};
use serde::{Deserialize, Serialize};

use super::limits::{beyond_rows, LimitRow};
use super::QLimit;
use crate::contingency::ac::chord::BaseFactor;
use crate::contingency::ac::cpf::{self, CpfOptions, CpfTrace};
use crate::contingency::ac::model::AcModel;
use crate::contingency::ac::newton::{self, AcState, AcWorkspace, PfOptions, PfStatus};
use crate::contingency::ac::report::{AcListReport, AcResult, AcScreenReport};
use crate::contingency::ac::screen::{AcCase, AcChunk, AcScreenOptions, Kernel, Scratch};
use crate::contingency::ac::solution::{AcSolution, BusVoltageRow};
use crate::contingency::ac::system::AcSystem;
use crate::contingency::basis::{dispatch, Basis};
use crate::contingency::engine::{batches, dense_branch, BranchKey};
use crate::contingency::error::{invalid, Result};
use crate::{EngineError, ErrorCode};

fn unconverged(message: String) -> EngineError {
    EngineError::new(ErrorCode::NotConverged, message)
}
use crate::contingency::list::{
    expand_list, resolve_list, ContingencyCase, ContingencyList, ResolvedCase, ResolvedList,
};
use crate::contingency::monitor::Monitored;
use crate::contingency::report::{enumerate_ac, OutageStatus, ScreenSet};

pub struct AcScreener {
    model: AcModel,
    sys: AcSystem,
    set: ScreenSet,
    all_outages: Vec<u32>,
    basis: Basis,
    state: AcState,
    base: AcSolution,

    factor: Option<BaseFactor>,

    pub(crate) bring_up: Option<crate::contingency::ac::BringUp>,
}

impl std::fmt::Debug for AcScreener {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AcScreener")
            .field("buses", &self.model.dc.n)
            .field("branches", &self.model.dc.m)
            .field("contingencies", &self.set.list.len())
            .field("base", &self.base.status)
            .finish()
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[non_exhaustive]
pub struct AcFlowRow {
    pub branch: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uid: Option<String>,
    pub p_from_mw: f64,
    pub q_from_mvar: f64,
    pub p_to_mw: f64,
    pub q_to_mvar: f64,

    pub loading: Option<f64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[non_exhaustive]
pub struct AcContingencyDetail {
    #[serde(default = "crate::contingency::BusNumbering::missing")]
    pub bus_numbering: crate::contingency::BusNumbering,
    #[serde(flatten)]
    pub result: AcResult,

    pub flows: Vec<AcFlowRow>,
    pub voltages: Vec<BusVoltageRow>,

    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub at_limits: Vec<LimitRow>,

    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub beyond_limits: Vec<LimitRow>,

    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub moves: Vec<ControlMove>,
}

impl AcContingencyDetail {
    pub(crate) fn unsolved(
        bus_numbering: crate::contingency::BusNumbering,
        result: AcResult,
    ) -> Self {
        AcContingencyDetail {
            bus_numbering,
            result,
            flows: Vec::new(),
            voltages: Vec::new(),
            at_limits: Vec::new(),
            beyond_limits: Vec::new(),
            moves: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[non_exhaustive]
pub struct ControlMove {
    pub kind: String,

    pub bus: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to_bus: Option<usize>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub watched: Option<usize>,
    pub from: f64,
    pub to: f64,

    pub at_limit: bool,
}

pub(super) fn control_moves(model: &AcModel, base: &AcState, state: &AcState) -> Vec<ControlMove> {
    let bus = |k| model.dc.report_bus(k);
    let mva = model.dc.base_mva;
    let mut out = Vec::new();
    for (d, sh) in model.switched_shunts.iter().enumerate() {
        let (from, to) = (base.shunt_b[d], state.shunt_b[d]);
        if (to - from).abs() > 1e-9 {
            out.push(ControlMove {
                kind: "switched_shunt".into(),
                bus: bus(sh.bus as usize),
                to_bus: None,
                watched: Some(bus(sh.control_bus as usize)),
                from: from * mva,
                to: to * mva,
                at_limit: (to - sh.bmin).abs() < 1e-9 || (to - sh.bmax).abs() < 1e-9,
            });
        }
    }
    for tc in &model.tap_controls {
        let e = tc.branch as usize;
        let (f, t) = (model.dc.br_from[e], model.dc.br_to[e]);
        let (kind, watched, from, to) = match tc.target {
            crate::contingency::ac::TapTarget::Voltage { bus, .. } => (
                "tap",
                Some(model.dc.report_bus(bus as usize)),
                base.tap[e],
                state.tap[e],
            ),
            crate::contingency::ac::TapTarget::Flow { .. } => {
                ("phase_shifter", None, base.shift[e], state.shift[e])
            }
        };
        if (to - from).abs() > 1e-9 {
            let scale = if kind == "phase_shifter" {
                180.0 / std::f64::consts::PI
            } else {
                1.0
            };
            out.push(ControlMove {
                kind: kind.into(),
                bus: bus(f),
                to_bus: Some(bus(t)),
                watched,
                from: from * scale,
                to: to * scale,
                at_limit: (to - tc.min).abs() < 1e-9 || (to - tc.max).abs() < 1e-9,
            });
        }
    }
    out
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[non_exhaustive]
pub struct AcContinuation {
    pub trace: CpfTrace,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<AcContingencyDetail>,
}

pub(crate) fn limit_rows(model: &AcModel, state: &AcState) -> Vec<LimitRow> {
    (0..model.dc.n)
        .filter(|&k| {
            state.regulator[k] == super::controls::NO_SHUNT && state.limit[k] != QLimit::Free
        })
        .map(|k| LimitRow::new(model, state, k, state.limit[k], state.qg[k]))
        .collect()
}

impl AcScreener {
    pub fn new(model: AcModel, basis: Basis, pf: &PfOptions) -> Result<AcScreener> {
        pf.validate()?;
        model.dc.validate_ratings(&model.branches.rate)?;
        model.dc.validate_dc_links()?;
        let pg = dispatch(&model.dc, &basis)?;
        let sys = AcSystem::new(&model, &[])?;
        let mut state = AcState::initial(&model, &sys, &pg, pf);
        let mut work = AcWorkspace::new(&sys);
        let outcome = newton::solve(&sys, &model, &mut state, &mut work, pf);
        if outcome.status != PfStatus::Converged {
            return Err(unconverged(format!(
                "the AC base case does not solve: {:?} after {} iterations with {:.3e} MVA left",
                outcome.status,
                outcome.iterations,
                outcome.max_mismatch * model.dc.base_mva
            )));
        }
        let unsettled: Vec<_> = outcome
            .unsettled
            .caps()
            .into_iter()
            .filter(|c| c.is_cap())
            .collect();
        if !unsettled.is_empty() {
            let reason = match outcome.device_stop {
                Some(newton::DeviceStop::RetryLimit) => "device controls reached their retry limit",
                Some(newton::DeviceStop::Stalled) => "device controls stalled during backoff",
                None => "controls reached their round cap",
            };
            return Err(unconverged(format!(
                "the AC base case does not settle. The power flow converged after {} iterations, \
                 but {reason}. Use power_flow to inspect the unsettled controls {unsettled:?}",
                outcome.iterations
            )));
        }
        let base = AcSolution::from_state(&sys, &model, &state, outcome);
        let set = enumerate_ac(&model.dc);
        let factor = BaseFactor::new(&sys, &model, &state);
        Ok(AcScreener {
            model,
            sys,
            all_outages: set.list.clone(),
            set,
            basis,
            state,
            base,
            factor,
            bring_up: None,
        })
    }

    pub fn from_network(
        network: &BalancedNetwork,
        basis: Basis,
        pf: &PfOptions,
    ) -> Result<AcScreener> {
        let setup = crate::contingency::ac::AcSetup {
            pf: pf.clone(),
            ..Default::default()
        };
        AcScreener::prepared(network, basis, &setup)
    }

    pub fn bring_up(&self) -> Option<&crate::contingency::ac::BringUp> {
        self.bring_up.as_ref()
    }

    pub fn model(&self) -> &AcModel {
        &self.model
    }

    pub fn basis(&self) -> &Basis {
        &self.basis
    }

    pub fn base(&self) -> &AcSolution {
        &self.base
    }

    pub fn contingencies(&self) -> usize {
        self.set.list.len()
    }

    /// Replace the automatic outage selection. An empty filter restores every outage.
    pub fn restrict_outages(
        &mut self,
        filter: &crate::contingency::monitor::BranchFilter,
    ) -> Result<usize> {
        filter.validate().map_err(invalid)?;
        self.set.list.clone_from(&self.all_outages);
        self.set
            .list
            .retain(|&e| filter.keeps(&self.model.dc, e as usize));
        Ok(self.contingencies())
    }

    fn kernel(&self) -> Kernel<'_> {
        Kernel {
            model: &self.model,
            sys: &self.sys,
            set: &self.set,
            base: &self.state,
            factor: self.factor.as_ref(),
        }
    }

    fn validate(&self, opts: &AcScreenOptions) -> Result<()> {
        opts.pf.validate()?;
        opts.monitor.validate().map_err(invalid)?;
        if let Some(mon) = &opts.monitored {
            mon.validate(&self.model.dc).map_err(invalid)?;
        }
        if let super::VoltageBand::Fixed { low, high } = opts.voltage {
            crate::contingency::monitor::ordered(low, high, "fixed voltage").map_err(invalid)?;
        }
        for (what, value) in [
            ("loading threshold", Some(opts.threshold)),
            ("prefilter", opts.prefilter),
            ("maximum voltage change", opts.max_voltage_change),
            ("minimum voltage change", opts.min_voltage_change),
            ("minimum MVA change", opts.min_flow_change.map(|c| c.mva)),
            (
                "minimum rating change",
                opts.min_flow_change.map(|c| c.of_rating),
            ),
        ] {
            if value.is_some_and(|x| !x.is_finite() || x < 0.) {
                return Err(invalid(format!("{what} must be finite and nonnegative")));
            }
        }
        Ok(())
    }

    // A loading multiple cannot express a binding zero rating or an interface.
    // Keep those cases on the AC path. DC failures and islands also need a solve.
    fn prefilter_level(&self, opts: &AcScreenOptions) -> Option<f64> {
        let level = opts.prefilter?;
        if opts
            .monitored
            .as_ref()
            .is_some_and(|m| !m.interfaces.is_empty())
            || self.model.branches.rate[opts.rating.index()]
                .iter()
                .enumerate()
                .any(|(e, &rate)| rate == 0. && opts.monitors_branch(&self.model, e))
        {
            return None;
        }
        Some(level)
    }

    fn prefilter_sweep(&self, opts: &AcScreenOptions) -> Option<Vec<f64>> {
        let level = self.prefilter_level(opts)?;
        let screener = self.dc_screener()?;
        let dc_opts = crate::contingency::report::ScreenOptions {
            threshold: level,
            rating: opts.rating,
            ..Default::default()
        };
        let report = screener.screen_all(&dc_opts).ok()?;

        let mut dense = std::collections::HashMap::with_capacity(self.model.dc.m);
        for (e, &id) in self.model.dc.branch_ids.iter().enumerate() {
            dense.entry(id).or_insert(e);
        }
        let mut worst = vec![f64::INFINITY; self.model.dc.m];
        for row in &report.outages {
            if row.status != OutageStatus::Screened {
                continue;
            }
            if let (Some(&e), Some(w)) = (dense.get(&row.branch), row.worst_loading) {
                worst[e] = w;
            }
        }
        // Worst loadings rank only finite ratios. A DC violation whose
        // ratio overflows still requires an AC solve.
        for violation in &report.violations {
            if violation.post_loading.is_none() {
                let &e = dense.get(&violation.outage)?;
                worst[e] = f64::INFINITY;
            }
        }
        Some(worst)
    }

    fn prefilter_list(&self, list: &ContingencyList, opts: &AcScreenOptions) -> Option<Vec<f64>> {
        let level = self.prefilter_level(opts)?;
        let screener = self.dc_screener()?;
        let dc_opts = crate::contingency::report::ScreenOptions {
            threshold: level,
            rating: opts.rating,
            ..Default::default()
        };
        let report = screener.screen_list(list, &dc_opts).ok()?;
        let mut worst: Vec<_> = report
            .cases
            .iter()
            .map(|c| {
                c.worst_loading
                    .filter(|_| c.status == Some(OutageStatus::Screened))
                    .unwrap_or(f64::INFINITY)
            })
            .collect();
        for violation in &report.violations {
            if violation.post_loading.is_none() {
                *worst.get_mut(violation.case)? = f64::INFINITY;
            }
        }
        Some(worst)
    }

    fn dc_screener(&self) -> Option<crate::contingency::engine::Screener> {
        let mut dc = self.model.dc.clone();

        dc.rate.clone_from(&self.model.branches.rate);
        let mva = dc.base_mva;
        let dispatch: Vec<(usize, f64)> = dc
            .gen_ids
            .iter()
            .zip(&self.base.pg)
            .enumerate()
            .filter(|&(i, _)| !dc.gen_synthetic[i])
            .map(|(_, (&row, &pg))| (row, pg * mva))
            .collect();
        crate::contingency::engine::Screener::new(dc, Basis::Dispatch(dispatch)).ok()
    }

    fn sweep(
        &self,
        opts: &AcScreenOptions,
        start: usize,
        len: usize,
        scratch: &mut Scratch,
        dc_worst: Option<&[f64]>,
    ) -> AcChunk {
        let kernel = self.kernel();
        let total = self.set.list.len();
        let start = start.min(total);
        let end = start.saturating_add(len).min(total);
        let mut out = AcChunk::empty(self.model.dc.m, total);
        out.start = start;
        out.len = end - start;
        for &e in &self.set.list[start..end] {
            if let (Some(worst), Some(level)) = (dc_worst, opts.prefilter) {
                if worst[e as usize] < level {
                    out.push_prefiltered(e);
                    continue;
                }
            }
            let opened = self.set.opened(e);
            let case = AcCase {
                branches: &opened,
                ..AcCase::default()
            };
            kernel.screen(e, &case, opts, scratch, &mut out);
        }
        out
    }

    pub fn screen_range(
        &self,
        opts: &AcScreenOptions,
        start: usize,
        len: usize,
    ) -> Result<AcScreenReport> {
        self.validate(opts)?;
        let mut scratch = Scratch::new(&self.kernel());
        let dc_worst = self.prefilter_sweep(opts);
        let chunk = self.sweep(opts, start, len, &mut scratch, dc_worst.as_deref());
        Ok(AcScreenReport::from_chunk(
            &self.model,
            &self.base,
            &chunk,
            opts,
        ))
    }

    pub fn screen_all(&self, opts: &AcScreenOptions) -> Result<AcScreenReport> {
        self.screen_range(opts, 0, self.set.list.len())
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn screen_all_parallel(
        &self,
        opts: &AcScreenOptions,
        chunk: usize,
    ) -> Result<AcScreenReport> {
        use rayon::prelude::*;
        self.validate(opts)?;
        crate::contingency::engine::check_chunk(chunk)?;
        let chunk = chunk.max(
            self.contingencies()
                .div_ceil(8 * rayon::current_num_threads()),
        );
        let dc_worst = self.prefilter_sweep(opts);
        let starts: Vec<usize> = (0..self.set.list.len()).step_by(chunk).collect();
        let chunks: Vec<AcChunk> = starts
            .par_iter()
            .map_init(
                || Scratch::new(&self.kernel()),
                |scratch, &start| self.sweep(opts, start, chunk, scratch, dc_worst.as_deref()),
            )
            .collect();
        let out = AcChunk::concat(chunks);
        let out = if out.total == 0 {
            AcChunk::empty(self.model.dc.m, 0)
        } else {
            out
        };
        Ok(AcScreenReport::from_chunk(
            &self.model,
            &self.base,
            &out,
            opts,
        ))
    }

    fn resolve(&self, list: &ContingencyList) -> ResolvedList {
        resolve_list(list, &self.model.dc, &self.base.pg).for_ac()
    }

    fn resolve_for(&self, list: &ContingencyList, opts: &AcScreenOptions) -> ResolvedList {
        let mut resolved = self.resolve(list);
        if let Some(monitored) = &opts.monitored {
            monitored.quiet_cases(&mut resolved);
        }
        resolved
    }

    fn cases(
        &self,
        resolved: &[ResolvedCase],
        opts: &AcScreenOptions,
        start: usize,
        len: usize,
        scratch: &mut Scratch,
        dc_worst: Option<&[f64]>,
    ) -> AcChunk {
        let kernel = self.kernel();
        let total = resolved.len();
        let start = start.min(total);
        let end = start.saturating_add(len).min(total);
        let mut out = AcChunk::empty(self.model.dc.m, total);
        out.start = start;
        out.len = end - start;
        for (i, r) in resolved.iter().enumerate().take(end).skip(start) {
            if r.unresolved.is_some() {
                continue;
            }
            if let (Some(worst), Some(level)) = (dc_worst, opts.prefilter) {
                if worst[i] < level {
                    out.push_prefiltered(i as u32);
                    continue;
                }
            }
            kernel.screen(i as u32, &AcCase::from(r), opts, scratch, &mut out);
        }
        out
    }

    pub fn monitored(&self, mon: &MonitoredSet, sub: &SubsystemSet) -> Result<Monitored> {
        Monitored::resolve(&self.model, mon, sub)
    }

    pub fn tara_monitored(
        &self,
        mon: &str,
        sub: &SubsystemSet,
        exclusions: Option<&crate::contingency::tara::Exclusions>,
    ) -> Result<Monitored> {
        crate::contingency::tara::monitored(&self.model.dc, mon, sub, exclusions).map_err(invalid)
    }

    pub fn expand(&self, list: &ContingencyList) -> ContingencyList {
        expand_list(list, &self.model.dc)
    }

    pub fn screen_list(
        &self,
        list: &ContingencyList,
        opts: &AcScreenOptions,
    ) -> Result<AcListReport> {
        self.screen_list_range(list, opts, 0, usize::MAX)
    }

    /// Screen a slice of the expanded list, retaining absolute case indices.
    pub fn screen_list_range(
        &self,
        list: &ContingencyList,
        opts: &AcScreenOptions,
        start: usize,
        len: usize,
    ) -> Result<AcListReport> {
        self.validate(opts)?;
        let resolved = self.resolve_for(list, opts);
        let mut scratch = Scratch::new(&self.kernel());
        let dc_worst = self.prefilter_list(list, opts);
        let chunk = self.cases(
            &resolved.cases,
            opts,
            start,
            len,
            &mut scratch,
            dc_worst.as_deref(),
        );
        Ok(AcListReport::from_chunk(
            &self.model,
            &self.base,
            &chunk,
            &resolved,
            opts,
        ))
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn screen_list_parallel(
        &self,
        list: &ContingencyList,
        opts: &AcScreenOptions,
        chunk: usize,
    ) -> Result<AcListReport> {
        use rayon::prelude::*;
        self.validate(opts)?;
        let resolved = self.resolve_for(list, opts);
        crate::contingency::engine::check_chunk(chunk)?;
        let chunk = chunk.max(
            resolved
                .cases
                .len()
                .div_ceil(8 * rayon::current_num_threads()),
        );
        let dc_worst = self.prefilter_list(list, opts);
        let starts: Vec<usize> = (0..resolved.cases.len()).step_by(chunk).collect();
        let chunks: Vec<AcChunk> = starts
            .par_iter()
            .map_init(
                || Scratch::new(&self.kernel()),
                |scratch, &start| {
                    self.cases(
                        &resolved.cases,
                        opts,
                        start,
                        chunk,
                        scratch,
                        dc_worst.as_deref(),
                    )
                },
            )
            .collect();
        let out = if chunks.is_empty() {
            AcChunk::empty(self.model.dc.m, 0)
        } else {
            AcChunk::concat(chunks)
        };
        Ok(AcListReport::from_chunk(
            &self.model,
            &self.base,
            &out,
            &resolved,
            opts,
        ))
    }

    /// Visit (completed, total) before work and after each batch. Return false to cancel.
    pub fn screen_all_with(
        &self,
        opts: &AcScreenOptions,
        chunk: usize,
        progress: impl FnMut(usize, usize) -> bool,
    ) -> Result<AcScreenReport> {
        self.validate(opts)?;
        let mut scratch = Scratch::new(&self.kernel());
        let mut out = AcChunk::empty(self.model.dc.m, self.contingencies());
        let worst = std::cell::OnceCell::new();
        batches(self.contingencies(), chunk, progress, |start, len| {
            let dc = worst.get_or_init(|| self.prefilter_sweep(opts));
            out.merge(self.sweep(opts, start, len, &mut scratch, dc.as_deref()));
        })?;
        Ok(AcScreenReport::from_chunk(
            &self.model,
            &self.base,
            &out,
            opts,
        ))
    }

    /// Preserve the original list order and count unresolved positions in progress.
    pub fn screen_list_with(
        &self,
        list: &ContingencyList,
        opts: &AcScreenOptions,
        chunk: usize,
        progress: impl FnMut(usize, usize) -> bool,
    ) -> Result<AcListReport> {
        self.validate(opts)?;
        let resolved = self.resolve_for(list, opts);
        let mut scratch = Scratch::new(&self.kernel());
        let mut out = AcChunk::empty(self.model.dc.m, resolved.cases.len());
        let worst = std::cell::OnceCell::new();
        batches(resolved.cases.len(), chunk, progress, |start, len| {
            let dc = worst.get_or_init(|| self.prefilter_list(list, opts));
            out.merge(self.cases(
                &resolved.cases,
                opts,
                start,
                len,
                &mut scratch,
                dc.as_deref(),
            ));
        })?;
        Ok(AcListReport::from_chunk(
            &self.model,
            &self.base,
            &out,
            &resolved,
            opts,
        ))
    }

    fn detail(
        &self,
        case: &AcCase<'_>,
        position: u32,
        opts: &AcScreenOptions,
    ) -> AcContingencyDetail {
        self.detail_from(case, position, opts, None)
    }

    fn detail_from(
        &self,
        case: &AcCase<'_>,
        position: u32,
        opts: &AcScreenOptions,
        start: Option<&AcState>,
    ) -> AcContingencyDetail {
        let kernel = self.kernel();
        let mut scratch = Scratch::new(&kernel);
        let mut out = AcChunk::empty(self.model.dc.m, 1);
        out.len = 1;
        kernel.screen_from(position, case, opts, &mut scratch, &mut out, start);
        let result = crate::contingency::ac::report::chunk_result(&self.model, &out, 0);
        let solved = matches!(
            result.status,
            crate::contingency::report::OutageStatus::Screened
                | crate::contingency::report::OutageStatus::IslandDropped
        );
        let mut detail = AcContingencyDetail::unsolved(self.model.dc.bus_numbering(), result);
        if solved {
            let state = &scratch.state;
            (detail.flows, detail.voltages) = detail_rows(&self.model, state, opts);
            detail.at_limits = limit_rows(&self.model, state);
            detail.beyond_limits = beyond_rows(&self.model, &self.sys, state, opts.pf.tolerance);
            detail.moves = control_moves(&self.model, &self.state, state);
        }
        detail
    }

    pub fn outage_detail(
        &self,
        key: &BranchKey,
        opts: &AcScreenOptions,
    ) -> Result<AcContingencyDetail> {
        self.validate(opts)?;
        let e = dense_branch(&self.model.dc, key)? as u32;
        let opened = self.set.opened(e);
        let case = AcCase {
            branches: &opened,
            ..AcCase::default()
        };
        Ok(self.detail(&case, e, opts))
    }

    pub fn case_detail(
        &self,
        case: &ContingencyCase,
        opts: &AcScreenOptions,
    ) -> Result<AcContingencyDetail> {
        self.validate(opts)?;
        let resolved = self.resolve_one(case, opts)?;
        let ac = AcCase::from(&resolved);
        Ok(self.detail(&ac, 0, opts))
    }

    pub fn continuation(
        &self,
        case: &ContingencyCase,
        opts: &AcScreenOptions,
        cpf: &CpfOptions,
    ) -> Result<AcContinuation> {
        self.validate(opts)?;
        cpf.validate()?;
        if opts.pf.slack == crate::contingency::ac::Slack::Distributed {
            return Err(invalid(
                "CPF requires single slack; arclength does not carry distributed participation",
            ));
        }
        let resolved = self.resolve_one(case, opts)?;
        if !resolved
            .branches
            .iter()
            .any(|&e| self.state.closed[e as usize])
        {
            return Err(invalid(
                "continuation requires at least one active branch opening",
            ));
        }
        if resolved
            .branches
            .iter()
            .any(|&e| self.model.zero_z.line[e as usize])
        {
            return Err(invalid(
                "CPF cannot open a zero-impedance regulation group; use a direct contingency solve",
            ));
        }
        if !(resolved.generators.is_empty()
            && resolved.added_generators.is_empty()
            && resolved.shunt_rows.is_empty()
            && resolved.bus_changes.is_empty()
            && resolved.zip_changes.is_empty())
        {
            return Err(invalid(format!(
                "case '{}': a continuation takes branch outages only",
                case.name
            )));
        }
        let ac = AcCase::from(&resolved);
        let kernel = self.kernel();
        let mut scratch = Scratch::new(&kernel);
        if !matches!(
            kernel.apply(
                &ac,
                crate::contingency::report::IslandPolicy::Report,
                &mut scratch
            ),
            Ok(None)
        ) {
            return Err(invalid(format!(
                "case '{}' cuts buses off; a continuation follows one connected network",
                case.name
            )));
        }
        let outage = cpf::Outage::new(&self.model, &self.sys, &self.state, &resolved.branches);
        let (trace, end) = cpf::trace(&self.model, &self.sys, &self.state, &outage, &opts.pf, cpf);
        let detail = end.map(|state| self.detail_from(&ac, 0, opts, Some(&state)));
        Ok(AcContinuation { trace, detail })
    }

    fn resolve_one(&self, case: &ContingencyCase, opts: &AcScreenOptions) -> Result<ResolvedCase> {
        let list = ContingencyList::new(vec![case.clone()]);
        let resolved = self.resolve_for(&list, opts).cases.remove(0);
        match &resolved.unresolved {
            Some(reason) => Err(invalid(format!(
                "case '{}' is unresolved: {reason}",
                case.name
            ))),
            None => Ok(resolved),
        }
    }

    pub fn outage_brute_force(
        &self,
        key: &BranchKey,
        opts: &AcScreenOptions,
    ) -> Result<AcContingencyDetail> {
        self.validate(opts)?;
        let e = dense_branch(&self.model.dc, key)? as u32;
        let opened = self.set.opened(e);
        let case = AcCase {
            branches: &opened,
            ..AcCase::default()
        };
        crate::contingency::ac::oracle::brute_force(self, &case, opts)
    }

    pub fn case_brute_force(
        &self,
        case: &ContingencyCase,
        opts: &AcScreenOptions,
    ) -> Result<AcContingencyDetail> {
        self.validate(opts)?;
        let resolved = self.resolve_one(case, opts)?;
        let ac = AcCase::from(&resolved);
        crate::contingency::ac::oracle::brute_force(self, &ac, opts)
    }
}

pub(crate) fn detail_rows(
    model: &AcModel,
    state: &AcState,
    opts: &AcScreenOptions,
) -> (Vec<AcFlowRow>, Vec<BusVoltageRow>) {
    let dc = &model.dc;
    let mva = dc.base_mva;
    let rate = &model.branches.rate[opts.rating.index()];
    let alive = |k: usize| {
        !matches!(
            state.aux[k],
            crate::contingency::ac::newton::Aux::Dead { .. }
        )
    };
    let (s_from, s_to) = crate::contingency::ac::solution::branch_flows(model, state);
    let flows = (0..dc.m)
        .filter(|&e| state.closed[e] && alive(dc.br_from[e]) && alive(dc.br_to[e]))
        .map(|e| {
            let (f, t) = (dc.br_from[e], dc.br_to[e]);
            let worst = opts.measured(model, e, (s_from[e], s_to[e]), (state.vm[f], state.vm[t]));
            AcFlowRow {
                branch: dc.branch_ids[e],
                uid: dc.branch_uids[e].clone(),
                p_from_mw: s_from[e].0 * mva,
                q_from_mvar: s_from[e].1 * mva,
                p_to_mw: s_to[e].0 * mva,
                q_to_mvar: s_to[e].1 * mva,
                loading: (rate[e] > 0. && rate[e].is_finite())
                    .then(|| worst / rate[e])
                    .filter(|v| v.is_finite()),
            }
        })
        .collect();
    let voltages = (0..dc.n)
        .filter(|&k| alive(k))
        .map(|k| BusVoltageRow {
            bus: dc.report_bus(k),
            vm: state.vm[k],
            va_deg: state.va[k].to_degrees(),
        })
        .collect();
    (flows, voltages)
}

impl AcScreener {
    pub(crate) fn parts(&self) -> (&AcModel, &AcSystem, &ScreenSet, &AcState) {
        (&self.model, &self.sys, &self.set, &self.state)
    }
}
