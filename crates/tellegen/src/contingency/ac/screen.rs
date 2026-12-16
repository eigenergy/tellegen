//! AC outage screening from one solved operating point.
//!
//! A scratch state is private to one worker. Every outage starts with the
//! same dispatch and control positions. Status and control settlement are
//! distinct so that a skipped or stalled solve never clears a monitor.

use powerio::{MonitoredSet, SubsystemSet};
use serde::{Deserialize, Serialize};

use crate::contingency::ac::chord::{BaseFactor, Chord};
use crate::contingency::ac::controls::{QLimit, NO_SHUNT, PINNED};
use crate::contingency::ac::model::{AcModel, Rating, C};
use crate::contingency::ac::newton::{self, AcState, AcWorkspace, Aux, PfOptions, PfStatus};
use crate::contingency::ac::solution::branch_flows;
use crate::contingency::ac::system::AcSystem;
use crate::contingency::bridges::components;
pub use crate::contingency::monitor::KvRange;
use crate::contingency::monitor::{BranchFilter, Monitored};
use crate::contingency::report::{InterfaceViolation, IslandPolicy, OutageStatus, ScreenSet};

/// Voltage bounds for physical buses, in per unit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[non_exhaustive]
pub enum VoltageBand {
    #[default]
    Emergency,
    Normal,
    Fixed {
        low: f64,
        high: f64,
    },

    Off,
}

/// Compare the worse rated terminal against the selected rating.
/// A three-winding leg has one rated terminal, at its physical bus.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Loading {
    /// Apparent power at each rated end.
    #[default]
    Power,

    /// Apparent power divided by the terminal voltage in per unit.
    Current,
}

/// Both minimum changes must be met to report a positive-rated overload.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct FlowChange {
    pub mva: f64,
    pub of_rating: f64,
}

/// Controls for one outage sweep. A resolved monitor supplies its own
/// bus bands and deviations in place of the general voltage settings.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct AcScreenOptions {
    /// Minimum loading multiple. A binding zero limit uses a physical
    /// tolerance of 1e-6 MW or MVA instead.
    pub threshold: f64,
    pub islands: IslandPolicy,
    pub pf: PfOptions,
    pub base_rating: Rating,
    pub rating: Rating,
    pub voltage: VoltageBand,
    pub max_voltage_change: Option<f64>,
    pub line_loading: Loading,
    pub transformer_loading: Loading,

    #[serde(
        alias = "monitor_kv",
        deserialize_with = "filter_or_kv_range",
        skip_serializing_if = "BranchFilter::is_empty"
    )]
    pub monitor: BranchFilter,
    pub min_flow_change: Option<FlowChange>,
    pub min_voltage_change: Option<f64>,

    /// Cases skipped by a DC loading estimate have no AC result.
    pub prefilter: Option<f64>,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub monitored: Option<Monitored>,
}

impl Default for AcScreenOptions {
    fn default() -> Self {
        AcScreenOptions {
            threshold: crate::contingency::report::DEFAULT_THRESHOLD,
            islands: IslandPolicy::Drop,
            pf: PfOptions::default(),
            base_rating: Rating::A,
            rating: Rating::B,
            voltage: VoltageBand::Emergency,
            max_voltage_change: None,
            line_loading: Loading::Power,
            transformer_loading: Loading::Power,
            monitor: BranchFilter::default(),
            min_flow_change: None,
            min_voltage_change: None,
            prefilter: None,
            monitored: None,
        }
    }
}

fn filter_or_kv_range<'de, D: serde::Deserializer<'de>>(
    reader: D,
) -> Result<BranchFilter, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Stated {
        Range(KvRange),
        Filter(BranchFilter),
    }
    Ok(match Option::<Stated>::deserialize(reader)? {
        None => BranchFilter::default(),
        Some(Stated::Range(range)) => BranchFilter::new(Some(range), None),
        Some(Stated::Filter(filter)) => filter,
    })
}

impl AcScreenOptions {
    /// Include physical, energized rows inside every requested filter.
    pub fn monitors_bus(&self, model: &AcModel, k: usize) -> bool {
        model.dc.live[k]
            && !model.is_star_bus(k)
            && self.monitor.keeps_bus(&model.dc, k)
            && self.monitored.as_ref().is_none_or(|m| m.bus(k))
    }
    /// Include finite limits in the post-outage rating set, including zero.
    pub fn monitors_branch(&self, model: &AcModel, e: usize) -> bool {
        let dc = &model.dc;
        if dc.sw[e] == 0.
            || !model.branches.rate[self.rating.index()][e].is_finite()
            || !dc.live[dc.br_from[e]]
            || !dc.live[dc.br_to[e]]
        {
            return false;
        }
        if self.monitored.as_ref().is_some_and(|m| !m.branch(e)) {
            return false;
        }
        self.monitor.keeps(&model.dc, e)
    }

    fn band(&self, model: &AcModel, k: usize) -> Option<(f64, f64)> {
        if let Some(m) = &self.monitored {
            return m.band(k);
        }
        let buses = &model.buses;
        match self.voltage {
            VoltageBand::Emergency => Some((buses.evlo[k], buses.evhi[k])),
            VoltageBand::Normal => Some((buses.vmin[k], buses.vmax[k])),
            VoltageBand::Fixed { low, high } => Some((low, high)),
            VoltageBand::Off => None,
        }
    }

    fn deviation(&self, k: usize) -> Option<(f64, Option<f64>)> {
        match &self.monitored {
            Some(m) => m.deviation(k),
            None => self.max_voltage_change.map(|dv| (dv, Some(dv))),
        }
    }

    pub(crate) fn measured(&self, model: &AcModel, e: usize, s: (C, C), v: (f64, f64)) -> f64 {
        let measure = if model.branches.transformer[e] {
            self.transformer_loading
        } else {
            self.line_loading
        };
        match measure {
            Loading::Power => model.rated_flow(e, apparent(s.0), apparent(s.1)),
            Loading::Current => model.rated_flow(e, apparent(s.0) / v.0, apparent(s.1) / v.1),
        }
    }
}

impl Monitored {
    /// Bind typed monitor and subsystem selectors in the study's dense order.
    pub fn resolve(
        model: &AcModel,
        mon: &MonitoredSet,
        sub: &SubsystemSet,
    ) -> crate::contingency::error::Result<Monitored> {
        Self::resolve_dc(&model.dc, mon, sub).map_err(crate::contingency::error::invalid)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VoltageIssue {
    Low,
    High,

    Change,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct VoltageViolation {
    pub outage: u32,
    pub bus: u32,
    pub vm: f64,
    pub limit: f64,
    pub issue: VoltageIssue,
}

/// One thermal violation. Real from-end power retains its sign, even
/// when the opposite end sets the loading or the limit is zero.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct AcViolation {
    pub outage: u32,
    pub line: u32,
    pub post_loading: Option<f64>,
    pub post_pu: f64,
    pub measured_pu: f64,
}

// JSON has no NaN. Restore missing diagnostics without inventing zeros.
fn diagnostics<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<f64>, D::Error> {
    Ok(Vec::<Option<f64>>::deserialize(d)?
        .into_iter()
        .map(|v| v.unwrap_or(f64::NAN))
        .collect())
}

/// Dense results for a contiguous sweep or list segment. A missing index
/// is u32::MAX. Missing voltage and mismatch diagnostics serialize as null.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(crate) struct AcChunk {
    pub start: usize,
    pub len: usize,
    pub total: usize,
    pub outage: Vec<u32>,
    pub status: Vec<OutageStatus>,
    pub iterations: Vec<u32>,

    #[serde(deserialize_with = "diagnostics")]
    pub mismatch: Vec<f64>,
    pub worst_line: Vec<u32>,
    pub worst_loading: Vec<f64>,

    #[serde(deserialize_with = "diagnostics")]
    pub vmin: Vec<f64>,
    pub vmin_bus: Vec<u32>,
    #[serde(deserialize_with = "diagnostics")]
    pub vmax: Vec<f64>,
    pub vmax_bus: Vec<u32>,
    pub island_buses: Vec<u32>,
    pub island_p: Vec<f64>,
    pub island_q: Vec<f64>,

    #[serde(default)]
    pub island_ids: Vec<Vec<u32>>,

    #[serde(default)]
    pub island_stars: Vec<u32>,

    #[serde(default)]
    pub(crate) unsettled: Vec<crate::contingency::ac::newton::Unsettled>,
    pub violations: Vec<AcViolation>,
    pub voltage_violations: Vec<VoltageViolation>,
    pub line_worst_loading: Vec<f64>,
    pub line_worst_outage: Vec<u32>,

    #[serde(default)]
    pub interface_worst_pu: Vec<f64>,
    #[serde(default)]
    pub interface_worst_outage: Vec<u32>,

    #[serde(default)]
    pub interface_violations: Vec<InterfaceViolation>,
}

impl AcChunk {
    pub fn empty(m: usize, total: usize) -> Self {
        AcChunk {
            total,
            line_worst_loading: vec![0.0; m],
            line_worst_outage: vec![u32::MAX; m],
            ..AcChunk::default()
        }
    }
    /// Concatenate adjacent ranges, keeping the earliest tie in the sweep.
    #[cfg(any(test, not(target_arch = "wasm32")))]
    pub fn concat(mut chunks: Vec<AcChunk>) -> AcChunk {
        chunks.sort_by_key(|c| c.start);
        let mut it = chunks.into_iter();
        let Some(mut out) = it.next() else {
            return AcChunk::default();
        };
        for c in it {
            out.merge(c);
        }
        out
    }
    /// Append the next contiguous range of the same study and monitor set.
    pub fn merge(&mut self, other: AcChunk) {
        debug_assert_eq!(
            self.start + self.len,
            other.start,
            "chunks must be contiguous"
        );
        self.len += other.len;
        self.total = self.total.max(other.total);
        self.outage.extend(other.outage);
        self.status.extend(other.status);
        self.iterations.extend(other.iterations);
        self.mismatch.extend(other.mismatch);
        self.worst_line.extend(other.worst_line);
        self.worst_loading.extend(other.worst_loading);
        self.vmin.extend(other.vmin);
        self.vmin_bus.extend(other.vmin_bus);
        self.vmax.extend(other.vmax);
        self.vmax_bus.extend(other.vmax_bus);
        self.island_buses.extend(other.island_buses);
        self.island_p.extend(other.island_p);
        self.island_q.extend(other.island_q);
        self.island_ids.extend(other.island_ids);
        self.island_stars.extend(other.island_stars);
        self.unsettled.extend(other.unsettled);
        self.violations.extend(other.violations);
        self.voltage_violations.extend(other.voltage_violations);
        if self.line_worst_loading.len() < other.line_worst_loading.len() {
            self.line_worst_loading
                .resize(other.line_worst_loading.len(), 0.0);
            self.line_worst_outage
                .resize(other.line_worst_outage.len(), u32::MAX);
        }
        for (l, &v) in other.line_worst_loading.iter().enumerate() {
            if other.line_worst_outage[l] != u32::MAX
                && (self.line_worst_outage[l] == u32::MAX || v > self.line_worst_loading[l])
            {
                self.line_worst_loading[l] = v;
                self.line_worst_outage[l] = other.line_worst_outage[l];
            }
        }
        self.interface_violations.extend(other.interface_violations);
        let n = other.interface_worst_pu.len();
        if self.interface_worst_pu.len() < n {
            self.interface_worst_pu.resize(n, 0.0);
            self.interface_worst_outage.resize(n, u32::MAX);
        }

        for (i, &v) in other.interface_worst_pu.iter().enumerate() {
            let outage = other.interface_worst_outage[i];
            if outage != u32::MAX
                && (self.interface_worst_outage[i] == u32::MAX
                    || v.abs() > self.interface_worst_pu[i].abs())
            {
                self.interface_worst_pu[i] = v;
                self.interface_worst_outage[i] = outage;
            }
        }
    }
    pub fn count(&self, status: OutageStatus) -> usize {
        self.status.iter().filter(|&&s| s == status).count()
    }

    pub(crate) fn count_unsettled(&self) -> usize {
        self.status
            .iter()
            .zip(&self.unsettled)
            .filter(|&(s, u)| {
                matches!(s, OutageStatus::Screened | OutageStatus::IslandDropped)
                    && *u != Default::default()
            })
            .count()
    }

    pub(crate) fn push_prefiltered(&mut self, outage: u32) {
        self.push(outage, OutageStatus::Prefiltered);
    }

    fn push(&mut self, outage: u32, status: OutageStatus) {
        self.outage.push(outage);
        self.status.push(status);
        self.iterations.push(0);
        self.mismatch.push(f64::NAN);
        self.worst_line.push(u32::MAX);
        self.worst_loading.push(0.0);
        self.vmin.push(f64::NAN);
        self.vmin_bus.push(u32::MAX);
        self.vmax.push(f64::NAN);
        self.vmax_bus.push(u32::MAX);
        self.island_buses.push(0);
        self.island_p.push(0.0);
        self.island_q.push(0.0);
        self.island_ids.push(Vec::new());
        self.island_stars.push(0);
        self.unsettled.push(Default::default());
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct AcCase<'a> {
    pub branches: &'a [u32],
    pub generators: &'a [u32],
    pub added: &'a [u32],
    pub shunt_rows: &'a [u32],
    pub bus_changes: &'a [(u32, f64, f64)],
    pub zip_changes: &'a [(u32, [f64; 2], [f64; 2])],
    pub quiet_buses: &'a [u32],
}

impl<'a> From<&'a crate::contingency::list::ResolvedCase> for AcCase<'a> {
    fn from(r: &'a crate::contingency::list::ResolvedCase) -> Self {
        AcCase {
            branches: &r.branches,
            generators: &r.generators,
            added: &r.added_generators,
            shunt_rows: &r.shunt_rows,
            bus_changes: &r.bus_changes,
            zip_changes: &r.zip_changes,
            quiet_buses: &r.quiet_buses,
        }
    }
}

pub(crate) fn stars_cut_off(model: &AcModel, dead: &[bool]) -> u32 {
    dead[model.n_source_buses..].iter().filter(|&&d| d).count() as u32
}

/// A missing rating or a binding zero has no finite loading multiple.
pub(crate) fn ratio(flow: f64, rate: f64) -> Option<f64> {
    if rate > 0.0 && rate.is_finite() {
        let loading = flow.abs() / rate;
        return loading.is_finite().then_some(loading);
    }
    None
}

fn exceeds(flow: f64, rate: f64, threshold: f64, base: f64) -> bool {
    if rate == 0.0 {
        flow.abs() * base > 1e-6
    } else {
        rate.is_finite() && flow.abs() >= threshold * rate
    }
}

/// Member direction specifies the measuring terminal. Losses make the
/// reverse reading different from the negated forward reading.
pub(crate) fn member_power(coefficient: f64, from: C, to: C) -> f64 {
    if coefficient < 0.0 {
        -coefficient * to.0
    } else {
        coefficient * from.0
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Island {
    pub buses: u32,
    pub p: f64,
    pub q: f64,
}

pub(crate) struct Kernel<'a> {
    pub model: &'a AcModel,
    pub sys: &'a AcSystem,
    pub set: &'a ScreenSet,
    pub base: &'a AcState,
    pub factor: Option<&'a BaseFactor>,
}

pub(crate) struct Scratch {
    pub work: AcWorkspace,
    pub state: AcState,
    chord: Chord,
    dead: Vec<bool>,
}

impl Scratch {
    pub fn new(kernel: &Kernel<'_>) -> Scratch {
        Scratch {
            work: AcWorkspace::new(kernel.sys),
            state: kernel.base.clone(),
            chord: Chord::new(kernel.sys),
            dead: vec![false; kernel.model.dc.n],
        }
    }
}

fn load_at(c: &[f64; 3], v: f64) -> f64 {
    c[0] + c[1] * v + c[2] * v * v
}

impl Kernel<'_> {
    pub fn apply(
        &self,
        case: &AcCase<'_>,
        policy: IslandPolicy,
        scratch: &mut Scratch,
    ) -> Result<Option<Island>, OutageStatus> {
        let model = self.model;
        let dc = &model.dc;
        let state = &mut scratch.state;
        state.clone_from(self.base);

        for flips in state.flips.iter_mut().filter(|f| **f != PINNED) {
            *flips = 0;
        }

        state.forget_device_records();

        for &e in case.branches {
            let e = e as usize;
            if !state.closed[e] {
                continue;
            }
            state.closed[e] = false;
            let y = model.branches.block(e, &state.tap, &state.shift);
            let slots = self.sys.ybus.branch[e];
            for (i, (slot, value)) in slots.iter().zip(y).enumerate() {
                let p = *slot as usize;
                if self.sys.ybus.alone(e, i) {
                    state.g[p] = 0.0;
                    state.b[p] = 0.0;
                } else {
                    state.g[p] -= value.0;
                    state.b[p] -= value.1;
                }
            }
        }

        for &j in case.generators {
            state.gen_on[j as usize] = false;
        }
        for &row in case.added {
            if let Some(j) = model.gens.at_row(row as usize) {
                state.gen_on[j] = true;
            }
        }
        let base_mva = if dc.network.is_normalized() {
            1.0
        } else {
            dc.base_mva
        };
        for &row in case.shunt_rows {
            let shunt = &dc.network.shunts()[row as usize];
            if !shunt.in_service {
                continue;
            }
            let Some(k) = dc.bus_ids.iter().position(|&id| id == shunt.bus.0) else {
                continue;
            };
            let (g, mut b) = (shunt.g / base_mva, shunt.b / base_mva);

            if let Some(d) = model.switched_shunts.iter().position(|s| s.row == row) {
                if !state.shunt_on[d] {
                    continue;
                }
                b = state.shunt_b[d];
                state.shunt_on[d] = false;
                state.shunt_b[d] = 0.0;
                if state.regulator[k] == d as u32 {
                    state.regulator[k] = NO_SHUNT;
                    state.hold[k] = None;
                    state.limit[k] = QLimit::Free;
                    state.aux[k] = Aux::Q;
                }
            }
            state.gs[k] -= g;
            state.bs[k] -= b;
            let d = self.sys.ybus.diag[k] as usize;
            state.g[d] -= g;
            state.b[d] -= b;
        }

        for &(k, dp, dq) in case.bus_changes {
            state.p_change[k as usize] += dp;
            state.q_change[k as usize] += dq;
        }
        for &(k, dp, dq) in case.zip_changes {
            let k = k as usize;
            for c in 0..2 {
                state.p_zip_change[k][c] += dp[c];
                state.q_zip_change[k][c] += dq[c];
            }
        }

        let dead = &mut scratch.dead;
        dead.fill(false);
        let mut any = false;
        match case.branches {
            [] => {}
            &[e] => {
                if self.set.bridge(e as usize) {
                    let child = self.set.tree.child[e as usize];
                    for (v, cut) in dead.iter_mut().enumerate() {
                        if self.set.tree.in_subtree(child, v as u32) {
                            *cut = true;
                            any = true;
                        }
                    }
                }
            }
            _ => {
                let labels = components(dc.n, &dc.br_from, &dc.br_to, &state.closed);
                let root = labels[dc.ref_bus];
                for (cut, &label) in dead.iter_mut().zip(&labels) {
                    if label != root {
                        *cut = true;
                        any = true;
                    }
                }
            }
        }
        let mut island = None;
        if any {
            let mut cut = Island::default();
            for (v, cut_off) in dead.iter_mut().enumerate() {
                if !*cut_off || matches!(self.base.aux[v], Aux::Dead { .. }) {
                    *cut_off = false;
                    continue;
                }

                if !model.is_star_bus(v) {
                    cut.buses += 1;
                }
                // Net demand at the pre-outage voltage, after all case edits.
                cut.p += load_at(&state.p_load(model, v), state.vm[v]) - state.p_change[v];
                cut.q += load_at(&state.q_load(model, v), state.vm[v]) - state.q_change[v];
                state.aux[v] = Aux::Dead {
                    va: state.va[v],
                    vm: state.vm[v],
                };
                state.hold[v] = None;
                state.limit[v] = QLimit::Free;
                state.regulator[v] = NO_SHUNT;
            }
            if cut.buses > 0 {
                if policy == IslandPolicy::Report {
                    return Err(OutageStatus::SplitsNetwork);
                }
                for (j, &bus) in model.gens.bus.iter().enumerate() {
                    if dead[bus] && state.gen_on[j] {
                        cut.p -= state.gen_p[j];
                        cut.q -= model.gens.qg[j];
                        state.gen_on[j] = false;
                    }
                }

                // Account for removed-area power above, then block the
                // surviving converter before rebuilding the injections.
                for j in dc.cut_terminals(|b| dead[b]) {
                    state.gen_on[j as usize] = false;
                }
                for v in 0..dc.n {
                    if let Some((r, _)) = state.hold[v] {
                        if dead[r as usize] {
                            let vs = state.vm[v];
                            state.hold[v] = Some((v as u32, vs));
                            if let Aux::Hold { .. } = state.aux[v] {
                                state.aux[v] = Aux::Hold { bus: v as u32, vs };
                            }
                        }
                    }
                }
                island = Some(cut);
            }
        }

        if island.is_some() || case.branches.iter().any(|&e| model.zero_z.line[e as usize]) {
            state.regroup(model);
        }
        state.refresh_injections(model);
        Ok(island)
    }

    // A continuation endpoint carries solved controls. Only reuse them
    // when they describe the same equipment. The resolved outage always
    // owns the dispatch, edits and topology, including parallel branches.
    fn resume(&self, state: &mut AcState, start: &AcState) {
        state.vm.clone_from(&start.vm);
        state.va.clone_from(&start.va);
        if state.gen_on != start.gen_on
            || state.shunt_on != start.shunt_on
            || state
                .aux
                .iter()
                .zip(&start.aux)
                .any(|(a, b)| matches!(a, Aux::Dead { .. }) != matches!(b, Aux::Dead { .. }))
        {
            return;
        }
        state.tap.clone_from(&start.tap);
        state.shift.clone_from(&start.shift);
        for (d, shunt) in self.model.switched_shunts.iter().enumerate() {
            if state.shunt_on[d] {
                state.bs[shunt.bus as usize] += start.shunt_b[d] - state.shunt_b[d];
                state.shunt_b[d] = start.shunt_b[d];
            }
        }
        state.aux.clone_from(&start.aux);
        state.limit.clone_from(&start.limit);
        state.hold.clone_from(&start.hold);
        state.regulator.clone_from(&start.regulator);
        state.assigned.clone_from(&start.assigned);
        state.lead.clone_from(&start.lead);
        state.flips.clone_from(&start.flips);
        for f in state.flips.iter_mut().filter(|f| **f != PINNED) {
            *f = 0;
        }
        state.regroup(self.model);
        state.refresh_injections(self.model);
        (state.g, state.b) = super::system::admittance(
            self.sys,
            self.model,
            &state.closed,
            &state.tap,
            &state.shift,
            &state.gs,
            &state.bs,
        );
    }
    pub fn screen(
        &self,
        position: u32,
        case: &AcCase<'_>,
        opts: &AcScreenOptions,
        scratch: &mut Scratch,
        out: &mut AcChunk,
    ) {
        self.screen_from(position, case, opts, scratch, out, None);
    }
    pub fn screen_from(
        &self,
        position: u32,
        case: &AcCase<'_>,
        opts: &AcScreenOptions,
        scratch: &mut Scratch,
        out: &mut AcChunk,
        start: Option<&AcState>,
    ) {
        let island = match self.apply(case, opts.islands, scratch) {
            Ok(island) => island,
            Err(status) => {
                out.push(position, status);
                return;
            }
        };
        let lost = island.is_some_and(|cut| self.set.loses_system(cut.buses));
        if let Some(start) = start.filter(|_| !lost) {
            self.resume(&mut scratch.state, start);
        }

        let cut_off: Vec<u32> = if island.is_some() {
            (0..self.model.dc.n)
                .filter(|&v| scratch.dead[v] && !self.model.is_star_bus(v))
                .map(|v| v as u32)
                .collect()
        } else {
            Vec::new()
        };
        let outcome = (!lost).then(|| {
            let chord = self.factor.filter(|_| start.is_none()).map(|factor| {
                scratch.chord.ready = false;
                scratch.chord.carry = false;
                (factor, &mut scratch.chord)
            });
            newton::solve_with(
                self.sys,
                self.model,
                &mut scratch.state,
                &mut scratch.work,
                &opts.pf,
                chord,
            )
        });
        let solved = outcome.as_ref().is_some_and(|o| {
            o.status == PfStatus::Converged
                && o.max_mismatch <= opts.pf.tolerance
                && scratch.state.aux.iter().enumerate().all(|(k, aux)| {
                    let v = scratch.state.vm[k];
                    matches!(aux, Aux::Dead { .. })
                        || (v.is_finite() && v > 0.0 && scratch.state.va[k].is_finite())
                })
        });
        let status = match (solved, island) {
            _ if lost => OutageStatus::SystemLoss,
            (true, None) => OutageStatus::Screened,
            (true, Some(_)) => OutageStatus::IslandDropped,
            _ => OutageStatus::NotConverged,
        };
        out.push(position, status);
        let i = out.outage.len() - 1;
        out.island_stars[i] = stars_cut_off(self.model, &scratch.dead);
        if let Some(outcome) = outcome {
            out.iterations[i] = outcome.iterations;
            out.mismatch[i] = outcome.max_mismatch;
            out.unsettled[i] = outcome.unsettled;
        }
        if let Some(cut) = island {
            out.island_buses[i] = cut.buses;
            out.island_p[i] = cut.p;
            out.island_q[i] = cut.q;
            out.island_ids[i] = cut_off;
        }
        if matches!(
            status,
            OutageStatus::NotConverged | OutageStatus::SystemLoss
        ) {
            return;
        }
        self.evaluate(position, i, opts, case.quiet_buses, &scratch.state, out);
    }

    fn evaluate(
        &self,
        position: u32,
        i: usize,
        opts: &AcScreenOptions,
        quiet: &[u32],
        state: &AcState,
        out: &mut AcChunk,
    ) {
        let model = self.model;
        let dc = &model.dc;
        let rate = &model.branches.rate[opts.rating.index()];
        let (s_from, s_to) = branch_flows(model, state);
        let alive = |k: usize| !matches!(state.aux[k], Aux::Dead { .. });
        let (mut worst, mut worst_line) = (0.0f64, u32::MAX);
        for e in 0..dc.m {
            let (f, t) = (dc.br_from[e], dc.br_to[e]);
            if !state.closed[e] || !opts.monitors_branch(model, e) || !alive(f) || !alive(t) {
                continue;
            }
            let flow = opts.measured(model, e, (s_from[e], s_to[e]), (state.vm[f], state.vm[t]));
            let loading = ratio(flow, rate[e]);
            if let Some(value) = loading {
                if worst_line == u32::MAX || value > worst {
                    worst = value;
                    worst_line = e as u32;
                }
                if out.line_worst_outage[e] == u32::MAX || value > out.line_worst_loading[e] {
                    out.line_worst_loading[e] = value;
                    out.line_worst_outage[e] = position;
                }
            }
            if exceeds(flow, rate[e], opts.threshold, dc.base_mva)
                && (rate[e] == 0.0 || self.moved(opts, e, flow))
            {
                out.violations.push(AcViolation {
                    outage: position,
                    line: e as u32,
                    post_loading: loading,
                    post_pu: s_from[e].0,
                    measured_pu: flow,
                });
            }
        }
        out.worst_line[i] = worst_line;
        out.worst_loading[i] = worst;
        self.interfaces(position, opts, state, (&s_from, &s_to), out);

        let (mut lo, mut lo_bus, mut hi, mut hi_bus) =
            (f64::INFINITY, u32::MAX, f64::NEG_INFINITY, u32::MAX);
        for k in 0..dc.n {
            if !alive(k)
                || model.is_star_bus(k)
                || !opts.monitors_bus(model, k)
                || quiet.contains(&(k as u32))
            {
                continue;
            }
            let v = state.vm[k];
            if v < lo {
                lo = v;
                lo_bus = k as u32;
            }
            if v > hi {
                hi = v;
                hi_bus = k as u32;
            }
            let band = opts.band(model, k);
            let moved = opts
                .min_voltage_change
                .is_none_or(|dv| (v - self.base.vm[k]).abs() >= dv);
            if let (Some((low, high)), true) = (band, moved) {
                if v < low {
                    out.voltage_violations.push(VoltageViolation {
                        outage: position,
                        bus: k as u32,
                        vm: v,
                        limit: low,
                        issue: VoltageIssue::Low,
                    });
                } else if v > high {
                    out.voltage_violations.push(VoltageViolation {
                        outage: position,
                        bus: k as u32,
                        vm: v,
                        limit: high,
                        issue: VoltageIssue::High,
                    });
                }
            }
            if let Some((down, up)) = opts.deviation(k) {
                let before = self.base.vm[k];
                if before - v > down || up.is_some_and(|up| v - before > up) {
                    out.voltage_violations.push(VoltageViolation {
                        outage: position,
                        bus: k as u32,
                        vm: v,
                        limit: before,
                        issue: VoltageIssue::Change,
                    });
                }
            }
        }
        if lo_bus != u32::MAX {
            out.vmin[i] = lo;
            out.vmin_bus[i] = lo_bus;
            out.vmax[i] = hi;
            out.vmax_bus[i] = hi_bus;
        }
    }

    fn interfaces(
        &self,
        position: u32,
        opts: &AcScreenOptions,
        state: &AcState,
        (s_from, s_to): (&[C], &[C]),
        out: &mut AcChunk,
    ) {
        let Some(monitored) = &opts.monitored else {
            return;
        };
        let n = monitored.interfaces.len();
        if n == 0 {
            return;
        }
        if out.interface_worst_pu.len() < n {
            out.interface_worst_pu.resize(n, 0.0);
            out.interface_worst_outage.resize(n, u32::MAX);
        }
        let dc = &self.model.dc;
        let alive = |k: usize| !matches!(state.aux[k], Aux::Dead { .. });
        for (i, interface) in monitored.interfaces.iter().enumerate() {
            let post: f64 = interface
                .members
                .iter()
                .filter(|&&(e, _)| {
                    let e = e as usize;
                    state.closed[e] && alive(dc.br_from[e]) && alive(dc.br_to[e])
                })
                .map(|&(e, coefficient)| {
                    member_power(coefficient, s_from[e as usize], s_to[e as usize])
                })
                .sum();
            if out.interface_worst_outage[i] == u32::MAX
                || post.abs() > out.interface_worst_pu[i].abs()
            {
                out.interface_worst_pu[i] = post;
                out.interface_worst_outage[i] = position;
            }
            let Some(rating) = interface.rating_mw else {
                continue;
            };
            let rating = rating / dc.base_mva;
            let loading = ratio(post, rating);
            if exceeds(post, rating, opts.threshold, dc.base_mva)
                && (rating == 0.0 || self.interface_moved(opts, &interface.members, post, rating))
            {
                out.interface_violations.push(InterfaceViolation {
                    outage: position,
                    interface: i as u32,
                    post_loading: loading,
                    post_pu: post,
                });
            }
        }
    }

    fn interface_moved(
        &self,
        opts: &AcScreenOptions,
        members: &[(u32, f64)],
        post: f64,
        rating: f64,
    ) -> bool {
        let Some(change) = opts.min_flow_change else {
            return true;
        };
        let pre = interface_flow(self.model, self.base, members);
        let delta = (post - pre).abs();
        delta >= change.of_rating * rating && delta * self.model.dc.base_mva >= change.mva
    }

    fn moved(&self, opts: &AcScreenOptions, e: usize, flow: f64) -> bool {
        let Some(change) = opts.min_flow_change else {
            return true;
        };
        let model = self.model;
        let base = self.base;
        let (f, t) = (model.dc.br_from[e], model.dc.br_to[e]);
        let s =
            crate::contingency::ac::controls::injection(model, base, e, base.tap[e], base.shift[e]);
        let rate = model.branches.rate[opts.rating.index()][e];
        let before = opts.measured(model, e, s, (base.vm[f], base.vm[t]));
        let delta = (flow - before).abs();
        delta >= change.of_rating * rate && delta * model.dc.base_mva >= change.mva
    }
}

pub(crate) fn interface_flow(model: &AcModel, state: &AcState, members: &[(u32, f64)]) -> f64 {
    members
        .iter()
        .filter(|&&(e, _)| {
            let e = e as usize;
            state.closed[e]
                && !matches!(state.aux[model.dc.br_from[e]], Aux::Dead { .. })
                && !matches!(state.aux[model.dc.br_to[e]], Aux::Dead { .. })
        })
        .map(|&(e, sign)| {
            let e = e as usize;
            let s = crate::contingency::ac::controls::injection(
                model,
                state,
                e,
                state.tap[e],
                state.shift[e],
            );
            member_power(sign, s.0, s.1)
        })
        .sum()
}

pub(crate) fn apparent(s: C) -> f64 {
    s.0.hypot(s.1)
}

#[cfg(test)]
mod tests;
