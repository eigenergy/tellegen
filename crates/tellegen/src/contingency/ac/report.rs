//! AC reports map dense study rows back to branch identities and bus numbers.
//!
//! A sweep names outages by one-based branch row. A named list uses the
//! zero-based list position so that unresolved entries keep their place.

use serde::{Deserialize, Serialize};

use crate::contingency::ac::model::{AcModel, Rating};
use crate::contingency::ac::newton::PfStatus;
use crate::contingency::ac::screen::{
    apparent, member_power, ratio, AcChunk, AcScreenOptions, Loading, VoltageIssue,
};
use crate::contingency::ac::solution::AcSolution;
use crate::contingency::ac::QLimit;
use crate::contingency::identity::identities;
pub use crate::contingency::identity::BranchIdentity;
use crate::contingency::list::{
    ContingencyInterfaceRow, ContingencyInterfaceViolationRow, ContingencyKind, Note, ResolvedList,
};
use crate::contingency::model::DcModel;
use crate::contingency::report::{InterfaceRow, InterfaceViolationRow, OutageStatus};

/// Base losses are the sum of the two complex injections on each branch.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[non_exhaustive]
pub struct AcBaseSummary {
    pub status: PfStatus,
    pub iterations: u32,
    pub max_mismatch_mva: f64,
    pub losses_mw: f64,
    pub losses_mvar: f64,
    pub limited_buses: usize,
    #[serde(default)]
    pub controls_settled: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unsettled: Vec<super::ControlCap>,
}

impl AcBaseSummary {
    pub(crate) fn new(model: &AcModel, base: &AcSolution) -> Self {
        let mva = model.dc.base_mva;
        let (mut p, mut q) = (0.0, 0.0);
        for e in 0..model.dc.m {
            p += base.s_from[e].0 + base.s_to[e].0;
            q += base.s_from[e].1 + base.s_to[e].1;
        }
        AcBaseSummary {
            status: base.status,
            iterations: base.iterations,
            max_mismatch_mva: base.max_mismatch * mva,
            losses_mw: p * mva,
            losses_mvar: q * mva,
            limited_buses: base.q_limit.iter().filter(|l| **l != QLimit::Free).count(),
            controls_settled: base.status == PfStatus::Converged && base.unsettled.is_empty(),
            unsettled: base.unsettled.clone(),
        }
    }
}

/// One physical branch outage and its AC disposition.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[non_exhaustive]
pub struct AcOutageRow {
    pub branch: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uid: Option<String>,
    #[serde(flatten)]
    pub result: AcResult,
}

/// One AC attempt or an explicit disposition for a skipped case.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[non_exhaustive]
pub struct AcResult {
    pub status: OutageStatus,
    pub iterations: u32,
    /// Last finite AC residual. A DC prefilter or network split has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_mismatch_mva: Option<f64>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worst_line: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worst_loading: Option<f64>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vmin: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vmin_bus: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vmax: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vmax_bus: Option<usize>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub island_buses: Option<usize>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub island_mw: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub island_mvar: Option<f64>,

    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub island_bus_ids: Vec<usize>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    /// Newly disconnected transformer stars, excluded from the physical bus count.
    pub island_star_buses: Option<usize>,

    /// True only after a converged AC solve with every control loop settled.
    #[serde(default)]
    pub controls_settled: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unsettled: Vec<crate::contingency::ac::ControlCap>,
}

/// One monitored line with independent base and contingency rating sets.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[non_exhaustive]
pub struct AcLineRow {
    pub branch: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uid: Option<String>,

    #[serde(flatten)]
    pub identity: BranchIdentity,

    /// Actual apparent power at the more heavily loaded rated terminal.
    pub pre_mva: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_rate_mva: Option<f64>,
    pub rate_mva: f64,

    /// Rating multiples are absent for a zero or missing denominator.
    pub pre_loading: Option<f64>,
    pub worst_loading: Option<f64>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worst_outage: Option<usize>,
}

/// One thermal violation with both real flow and the measured quantity.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[non_exhaustive]
pub struct AcViolationRow {
    pub outage: usize,
    pub line: usize,
    #[serde(flatten)]
    pub identity: BranchIdentity,
    pub post_loading: Option<f64>,
    /// Signed real power entering the branch at its from end.
    pub post_mw: f64,
    /// Value compared with the rating. Current uses MVA at nominal voltage.
    pub measured_mva: f64,
    pub loading_kind: Loading,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
}

/// One out-of-band or excess-change observation after an outage.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[non_exhaustive]
pub struct VoltageViolationRow {
    pub outage: usize,
    pub bus: usize,
    pub vm: f64,
    pub limit: f64,
    pub issue: VoltageIssue,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
}

/// A base-voltage violation requested by a resolved monitor.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[non_exhaustive]
pub struct BaseVoltageRow {
    pub bus: usize,
    pub vm: f64,
    pub limit: f64,
    pub issue: VoltageIssue,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
}

/// A contiguous range of single-branch outages in study order.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[non_exhaustive]
pub struct AcScreenReport {
    #[serde(default = "crate::contingency::BusNumbering::missing")]
    pub bus_numbering: crate::contingency::BusNumbering,
    pub basis: String,
    pub threshold: f64,
    pub base_rating: Rating,
    pub rating: Rating,
    pub monitored: usize,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unmonitored: Vec<String>,
    pub start: usize,
    pub len: usize,
    pub total: usize,
    pub screened: usize,
    pub island_dropped: usize,
    pub splits_network: usize,

    #[serde(default)]
    pub system_loss: usize,
    pub not_converged: usize,
    pub prefiltered: usize,

    #[serde(default)]
    pub unsettled: usize,
    pub base: AcBaseSummary,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dead_bus_ids: Vec<usize>,
    pub outages: Vec<AcOutageRow>,
    pub lines: Vec<AcLineRow>,
    pub violations: Vec<AcViolationRow>,
    pub voltage_violations: Vec<VoltageViolationRow>,

    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub base_voltage_violations: Vec<BaseVoltageRow>,

    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub interfaces: Vec<InterfaceRow>,

    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub interface_violations: Vec<InterfaceViolationRow>,

    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<Note>,
}

/// An entry in a named contingency list. Unresolved cases have no result.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[non_exhaustive]
pub struct AcCaseRow {
    pub name: String,
    pub kind: ContingencyKind,
    pub elements: usize,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub branches: Vec<usize>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub generators: Vec<usize>,

    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub added_generators: Vec<usize>,

    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub buses: Vec<usize>,

    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub loads: Vec<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unresolved: Option<String>,

    #[serde(default, skip_serializing_if = "Option::is_none", flatten)]
    pub result: Option<AcResult>,
}

/// Named cases, including unsolved cases in their original order.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[non_exhaustive]
pub struct AcListReport {
    #[serde(default = "crate::contingency::BusNumbering::missing")]
    pub bus_numbering: crate::contingency::BusNumbering,
    pub basis: String,
    pub threshold: f64,
    pub base_rating: Rating,
    pub rating: Rating,
    pub monitored: usize,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unmonitored: Vec<String>,
    /// Zero-based start and number of positions included, even when a case is unresolved.
    pub start: usize,
    pub len: usize,
    /// Number of positions in the complete expanded list.
    pub total: usize,
    pub screened: usize,
    pub island_dropped: usize,
    pub splits_network: usize,

    #[serde(default)]
    pub system_loss: usize,
    pub not_converged: usize,
    pub prefiltered: usize,

    #[serde(default)]
    pub unsettled: usize,
    pub unresolved: usize,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dialect: Option<String>,

    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<Note>,
    pub base: AcBaseSummary,

    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dead_bus_ids: Vec<usize>,
    pub cases: Vec<AcCaseRow>,
    pub lines: Vec<AcLineRow>,
    pub violations: Vec<AcViolationRow>,
    pub voltage_violations: Vec<VoltageViolationRow>,

    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub base_voltage_violations: Vec<BaseVoltageRow>,

    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub interfaces: Vec<ContingencyInterfaceRow>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub interface_violations: Vec<ContingencyInterfaceViolationRow>,
}

/// Count active limits in the selected set, before monitor filters.
pub fn monitored(model: &DcModel, rating: Rating) -> usize {
    model.rate[rating.index()]
        .iter()
        .enumerate()
        .filter(|&(e, r)| {
            r.is_finite()
                && model.sw[e] > 0.
                && model.live[model.br_from[e]]
                && model.live[model.br_to[e]]
        })
        .count()
}

/// Explain reduced coverage relative to the base rating set.
pub fn unrated_warning(model: &DcModel, rating: Rating) -> Option<String> {
    let rated = monitored(model, rating);
    let rated_a = monitored(model, Rating::A);
    (rated < rated_a).then(|| {
        format!(
            "Rating {rating:?} covers {rated} branches and rating A covers {rated_a}. A missing rating leaves a branch unmonitored."
        )
    })
}

pub(crate) fn chunk_result(model: &AcModel, chunk: &AcChunk, i: usize) -> AcResult {
    let dc = &model.dc;
    let mva = dc.base_mva;
    let status = chunk.status[i];
    let solved = matches!(status, OutageStatus::Screened | OutageStatus::IslandDropped);
    let islanded = chunk.island_buses[i] > 0;
    let ranked = solved && chunk.worst_line[i] != u32::MAX;
    let residual = chunk.mismatch[i] * mva;
    let controls = chunk.unsettled.get(i);
    let bus = |k: u32| (k != u32::MAX).then(|| dc.report_bus(k as usize));
    AcResult {
        status,
        iterations: chunk.iterations[i],
        max_mismatch_mva: residual.is_finite().then_some(residual),
        worst_line: ranked.then(|| dc.branch_ids[chunk.worst_line[i] as usize]),
        worst_loading: ranked.then_some(chunk.worst_loading[i]),
        vmin: (solved && chunk.vmin_bus[i] != u32::MAX).then_some(chunk.vmin[i]),
        vmin_bus: if solved { bus(chunk.vmin_bus[i]) } else { None },
        vmax: (solved && chunk.vmax_bus[i] != u32::MAX).then_some(chunk.vmax[i]),
        vmax_bus: if solved { bus(chunk.vmax_bus[i]) } else { None },
        island_buses: islanded.then_some(chunk.island_buses[i] as usize),
        island_mw: islanded.then_some(chunk.island_p[i] * mva),
        island_mvar: islanded.then_some(chunk.island_q[i] * mva),
        island_bus_ids: chunk
            .island_ids
            .get(i)
            .map(|ids| ids.iter().map(|&k| dc.report_bus(k as usize)).collect())
            .unwrap_or_default(),
        island_star_buses: chunk
            .island_stars
            .get(i)
            .filter(|&&n| n > 0)
            .map(|&n| n as usize),
        controls_settled: solved && controls.is_some_and(|u| *u == Default::default()),
        unsettled: controls.map(|u| u.caps()).unwrap_or_default(),
    }
}

fn lines(
    model: &AcModel,
    base: &AcSolution,
    chunk: &AcChunk,
    opts: &AcScreenOptions,
    outage: impl Fn(u32) -> usize,
) -> Vec<AcLineRow> {
    let dc = &model.dc;
    let mva = dc.base_mva;
    let rate = &model.branches.rate[opts.rating.index()];
    let base_rate = &model.branches.rate[opts.base_rating.index()];
    let ids = identities(&model.dc);
    (0..dc.m)
        .filter(|&e| opts.monitors_branch(model, e))
        .map(|e| {
            let pre = model.rated_flow(e, apparent(base.s_from[e]), apparent(base.s_to[e]));
            let (f, t) = (dc.br_from[e], dc.br_to[e]);
            let measured = opts.measured(
                model,
                e,
                (base.s_from[e], base.s_to[e]),
                (base.vm[f], base.vm[t]),
            );
            AcLineRow {
                branch: dc.branch_ids[e],
                uid: dc.branch_uids[e].clone(),
                identity: ids[e].clone(),
                pre_mva: pre * mva,
                base_rate_mva: base_rate[e].is_finite().then_some(base_rate[e] * mva),
                rate_mva: rate[e] * mva,
                pre_loading: ratio(measured, base_rate[e]),
                worst_loading: (chunk.line_worst_outage[e] != u32::MAX)
                    .then_some(chunk.line_worst_loading[e]),
                worst_outage: (chunk.line_worst_outage[e] != u32::MAX)
                    .then(|| outage(chunk.line_worst_outage[e])),
            }
        })
        .collect()
}

fn violations(
    model: &AcModel,
    chunk: &AcChunk,
    opts: &AcScreenOptions,
    outage: impl Fn(u32) -> usize,
) -> (Vec<AcViolationRow>, Vec<VoltageViolationRow>) {
    let dc = &model.dc;
    let ids = identities(&model.dc);
    let monitored = opts.monitored.as_ref();
    let thermal = chunk
        .violations
        .iter()
        .map(|v| AcViolationRow {
            outage: outage(v.outage),
            line: dc.branch_ids[v.line as usize],
            identity: ids[v.line as usize].clone(),
            post_loading: v.post_loading,
            post_mw: v.post_pu * dc.base_mva,
            measured_mva: v.measured_pu * dc.base_mva,
            loading_kind: if model.branches.transformer[v.line as usize] {
                opts.transformer_loading
            } else {
                opts.line_loading
            },
            comment: monitored
                .and_then(|m| m.branch_comment(v.line as usize))
                .map(str::to_string),
        })
        .collect();
    let voltage = chunk
        .voltage_violations
        .iter()
        .map(|v| VoltageViolationRow {
            outage: outage(v.outage),
            bus: dc.report_bus(v.bus as usize),
            vm: v.vm,
            limit: v.limit,
            issue: v.issue,
            comment: monitored
                .and_then(|m| m.bus_comment(v.bus as usize))
                .map(str::to_string),
        })
        .collect();
    (thermal, voltage)
}

fn interface_rows(
    model: &AcModel,
    base: &AcSolution,
    chunk: &AcChunk,
    opts: &AcScreenOptions,
    outage: impl Fn(u32) -> usize,
) -> (Vec<InterfaceRow>, Vec<InterfaceViolationRow>) {
    let Some(monitored) = &opts.monitored else {
        return (Vec::new(), Vec::new());
    };
    let mva = model.dc.base_mva;
    let rows = monitored
        .interfaces
        .iter()
        .enumerate()
        .map(|(i, interface)| {
            let pre: f64 = interface
                .members
                .iter()
                .map(|&(e, sign)| {
                    let e = e as usize;
                    let dc = &model.dc;
                    if dc.sw[e] > 0. && dc.live[dc.br_from[e]] && dc.live[dc.br_to[e]] {
                        member_power(sign, base.s_from[e], base.s_to[e])
                    } else {
                        0.
                    }
                })
                .sum();
            let loading = |pu: f64| interface.rating_mw.and_then(|r| ratio(pu * mva, r));
            let worst = chunk
                .interface_worst_outage
                .get(i)
                .filter(|&&o| o != u32::MAX)
                .map(|&o| (chunk.interface_worst_pu[i], o));
            InterfaceRow {
                name: interface.name.clone(),
                rate_mw: interface.rating_mw,
                pre_mw: pre * mva,
                pre_loading: loading(pre),
                worst_mw: worst.map(|(pu, _)| pu * mva),
                worst_loading: worst.and_then(|(pu, _)| loading(pu)),
                worst_outage: worst.map(|(_, o)| outage(o)),
            }
        })
        .collect();
    let violations = chunk
        .interface_violations
        .iter()
        .map(|v| InterfaceViolationRow {
            outage: outage(v.outage),
            interface: v.interface as usize,
            post_loading: v.post_loading,
            post_mw: v.post_pu * mva,
        })
        .collect();
    (rows, violations)
}

fn base_voltages(
    model: &AcModel,
    base: &AcSolution,
    opts: &AcScreenOptions,
) -> Vec<BaseVoltageRow> {
    let Some(monitored) = &opts.monitored else {
        return Vec::new();
    };
    let dc = &model.dc;
    (0..dc.n)
        .filter(|&k| {
            !model.is_star_bus(k)
                && model.buses.role[k] != crate::contingency::ac::BusRole::Isolated
                && opts.monitor.keeps_bus(dc, k)
        })
        .filter_map(|k| {
            let (low, high) = monitored.base_band(k)?;
            let vm = base.vm[k];
            let (limit, issue) = if vm < low {
                (low, VoltageIssue::Low)
            } else if vm > high {
                (high, VoltageIssue::High)
            } else {
                return None;
            };
            Some(BaseVoltageRow {
                bus: dc.report_bus(k),
                vm,
                limit,
                issue,
                comment: monitored.bus_comment(k).map(str::to_string),
            })
        })
        .collect()
}

fn dead_bus_ids(model: &AcModel) -> Vec<usize> {
    (0..model.n_source_buses)
        .filter(|&k| !model.dc.live[k])
        .map(|k| model.dc.report_bus(k))
        .collect()
}

impl AcScreenReport {
    pub(crate) fn from_chunk(
        model: &AcModel,
        base: &AcSolution,
        chunk: &AcChunk,
        opts: &AcScreenOptions,
    ) -> Self {
        let dc = &model.dc;
        let id = |e: u32| dc.branch_ids[e as usize];
        let outages = (0..chunk.outage.len())
            .map(|i| AcOutageRow {
                branch: id(chunk.outage[i]),
                uid: dc.branch_uids[chunk.outage[i] as usize].clone(),
                result: chunk_result(model, chunk, i),
            })
            .collect();
        let (violations, voltage_violations) = violations(model, chunk, opts, id);
        let (interfaces, interface_violations) = interface_rows(model, base, chunk, opts, id);
        AcScreenReport {
            bus_numbering: dc.bus_numbering(),
            basis: "ac".into(),
            threshold: opts.threshold,
            base_rating: opts.base_rating,
            rating: opts.rating,
            unmonitored: opts
                .monitored
                .as_ref()
                .map(|m| m.unmonitored.clone())
                .unwrap_or_default(),
            monitored: (0..model.dc.m)
                .filter(|&e| opts.monitors_branch(model, e))
                .count(),
            start: chunk.start,
            len: chunk.len,
            total: chunk.total,
            screened: chunk.count(OutageStatus::Screened),
            island_dropped: chunk.count(OutageStatus::IslandDropped),
            splits_network: chunk.count(OutageStatus::SplitsNetwork),
            system_loss: chunk.count(OutageStatus::SystemLoss),
            not_converged: chunk.count(OutageStatus::NotConverged),
            prefiltered: chunk.count(OutageStatus::Prefiltered),
            unsettled: chunk.count_unsettled(),
            base: AcBaseSummary::new(model, base),
            dead_bus_ids: dead_bus_ids(model),
            outages,
            lines: lines(model, base, chunk, opts, id),
            violations,
            voltage_violations,
            base_voltage_violations: base_voltages(model, base, opts),
            interfaces,
            interface_violations,
            notes: opts
                .monitored
                .as_ref()
                .map(|m| m.notes.clone())
                .unwrap_or_default(),
        }
    }
}

impl AcListReport {
    pub(crate) fn from_chunk(
        model: &AcModel,
        base: &AcSolution,
        chunk: &AcChunk,
        resolved: &ResolvedList,
        opts: &AcScreenOptions,
    ) -> Self {
        let dc = &model.dc;
        let mut cases: Vec<AcCaseRow> = resolved
            .heads
            .iter()
            .zip(&resolved.cases)
            .skip(chunk.start)
            .take(chunk.len)
            .map(|(head, r)| AcCaseRow {
                name: head.name.clone(),
                kind: head.kind,
                elements: head.elements,
                branches: r
                    .branches
                    .iter()
                    .map(|&k| dc.branch_ids[k as usize])
                    .collect(),
                generators: r
                    .generators
                    .iter()
                    .filter_map(|&j| dc.gen_source_rows[j as usize].map(|row| row + 1))
                    .collect(),
                added_generators: r
                    .added_generator_sources
                    .iter()
                    .map(|&row| row + 1)
                    .collect(),
                buses: r
                    .shunt_buses
                    .iter()
                    .map(|&b| dc.report_bus(b as usize))
                    .collect(),
                loads: r.load_sources.iter().map(|&row| row + 1).collect(),
                unresolved: r.unresolved.clone(),
                result: None,
            })
            .collect();
        for i in 0..chunk.outage.len() {
            cases[chunk.outage[i] as usize - chunk.start].result =
                Some(chunk_result(model, chunk, i));
        }
        let index = |c: u32| c as usize;
        let (violations, voltage_violations) = violations(model, chunk, opts, index);
        let mut notes = resolved.notes.clone();
        if let Some(monitored) = &opts.monitored {
            notes.extend(monitored.notes.iter().cloned());
        }
        let (interfaces, interface_violations) = interface_rows(model, base, chunk, opts, index);
        AcListReport {
            bus_numbering: dc.bus_numbering(),
            basis: "ac".into(),
            threshold: opts.threshold,
            base_rating: opts.base_rating,
            rating: opts.rating,
            unmonitored: opts
                .monitored
                .as_ref()
                .map(|m| m.unmonitored.clone())
                .unwrap_or_default(),
            monitored: (0..model.dc.m)
                .filter(|&e| opts.monitors_branch(model, e))
                .count(),
            start: chunk.start,
            len: chunk.len,
            total: resolved.cases.len(),
            screened: chunk.count(OutageStatus::Screened),
            island_dropped: chunk.count(OutageStatus::IslandDropped),
            splits_network: chunk.count(OutageStatus::SplitsNetwork),
            system_loss: chunk.count(OutageStatus::SystemLoss),
            not_converged: chunk.count(OutageStatus::NotConverged),
            prefiltered: chunk.count(OutageStatus::Prefiltered),
            unsettled: chunk.count_unsettled(),
            unresolved: cases.iter().filter(|c| c.unresolved.is_some()).count(),
            dialect: resolved.dialect.clone(),
            notes,
            base: AcBaseSummary::new(model, base),
            dead_bus_ids: dead_bus_ids(model),
            cases,
            lines: lines(model, base, chunk, opts, index),
            violations,
            voltage_violations,
            base_voltage_violations: base_voltages(model, base, opts),
            interfaces: interfaces.into_iter().map(Into::into).collect(),
            interface_violations: interface_violations.into_iter().map(Into::into).collect(),
        }
    }
}

#[cfg(test)]
mod tests;
