use super::resolve::ResolvedList;
use super::{ContingencyKind, Note};
use crate::contingency::report::ScreenPoint;
use crate::contingency::report::{
    interface_rows, monitored_rows, ContingencyFlow, FactorKind, InterfaceRow,
    InterfaceViolationRow, LineRow, MonitoredRow, OutageStatus, ScreenChunk, ScreenOptions,
};
use crate::contingency::DcModel;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[non_exhaustive]
pub struct ContingencyCaseRow {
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
    pub status: Option<OutageStatus>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unresolved: Option<String>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worst_line: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worst_loading: Option<f64>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub island_buses: Option<usize>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub island_mw: Option<f64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[non_exhaustive]
pub struct ContingencyLineRow {
    pub branch: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uid: Option<String>,
    pub pre_mw: f64,
    pub rate_mw: f64,
    pub pre_loading: Option<f64>,
    pub worst_loading: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worst_case: Option<usize>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[non_exhaustive]
pub struct ContingencyViolationRow {
    pub case: usize,
    pub line: usize,
    pub post_loading: Option<f64>,
    pub post_mw: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[non_exhaustive]
pub struct ContingencyCaseDetail {
    pub name: String,
    pub kind: ContingencyKind,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<OutageStatus>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unresolved: Option<String>,

    pub flows: Vec<ContingencyFlow>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[non_exhaustive]
pub struct ContingencyListReport {
    #[serde(default = "crate::contingency::BusNumbering::missing")]
    pub bus_numbering: crate::contingency::BusNumbering,
    pub basis: String,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rating: Option<crate::contingency::monitor::Rating>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_flows: Option<crate::contingency::basis::BaseFlows>,
    pub threshold: f64,
    pub factor: FactorKind,
    /// Zero-based start and number of positions included, even when a case is unresolved.
    pub start: usize,
    pub len: usize,
    /// Number of positions in the complete expanded list.
    pub total: usize,
    pub screened: usize,
    pub splits_network: usize,
    pub near_singular: usize,
    pub island_dropped: usize,

    #[serde(default)]
    pub system_loss: usize,
    pub unresolved: usize,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dialect: Option<String>,

    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<Note>,
    pub cases: Vec<ContingencyCaseRow>,
    pub lines: Vec<ContingencyLineRow>,
    pub violations: Vec<ContingencyViolationRow>,

    #[serde(rename = "flow_table", default, skip_serializing_if = "Vec::is_empty")]
    pub monitored: Vec<MonitoredRow>,

    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unmonitored: Vec<String>,

    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub interfaces: Vec<ContingencyInterfaceRow>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub interface_violations: Vec<ContingencyInterfaceViolationRow>,
}

impl ContingencyListReport {
    pub(crate) fn from_chunk(
        chunk: &ScreenChunk,
        resolved: &ResolvedList,
        net: &DcModel,
        point: &ScreenPoint<'_>,
        options: &ScreenOptions,
        base: crate::contingency::basis::BaseFlows,
        factor: FactorKind,
    ) -> Self {
        let flow = point.flow;
        let limit = options.limit(net);
        let id = |e: u32| net.branch_ids[e as usize];
        let mut cases: Vec<ContingencyCaseRow> = resolved
            .heads
            .iter()
            .zip(&resolved.cases)
            .skip(chunk.start)
            .take(chunk.len)
            .map(|(head, r)| ContingencyCaseRow {
                name: head.name.clone(),
                kind: head.kind,
                elements: head.elements,
                branches: r.branches.iter().map(|&k| id(k)).collect(),
                generators: r
                    .generators
                    .iter()
                    .filter_map(|&j| net.gen_source_rows[j as usize].map(|row| row + 1))
                    .collect(),
                added_generators: r
                    .added_generator_sources
                    .iter()
                    .map(|&row| row + 1)
                    .collect(),
                buses: r
                    .shunt_buses
                    .iter()
                    .map(|&b| net.report_bus(b as usize))
                    .collect(),
                loads: r.load_sources.iter().map(|&row| row + 1).collect(),
                status: None,
                unresolved: r.unresolved.clone(),
                worst_line: None,
                worst_loading: None,
                island_buses: None,
                island_mw: None,
            })
            .collect();
        for i in 0..chunk.outage.len() {
            let row = &mut cases[chunk.outage[i] as usize - chunk.start];
            let solved = matches!(
                chunk.status[i],
                OutageStatus::Screened | OutageStatus::IslandDropped
            );
            let islanded = matches!(
                chunk.status[i],
                OutageStatus::IslandDropped | OutageStatus::SystemLoss
            );
            row.status = Some(chunk.status[i]);
            row.worst_line =
                (solved && chunk.worst_line[i] != u32::MAX).then(|| id(chunk.worst_line[i]));
            row.worst_loading =
                (solved && chunk.worst_line[i] != u32::MAX).then_some(chunk.worst_loading[i]);
            row.island_buses = islanded.then(|| chunk.island_buses[i] as usize);
            row.island_mw = islanded.then(|| chunk.island_pu[i] * net.base_mva);
        }
        let lines = point
            .monitored
            .iter()
            .map(|&l| {
                let e = l as usize;
                ContingencyLineRow {
                    branch: net.branch_ids[e],
                    uid: net.branch_uids[e].clone(),
                    pre_mw: flow[e] * net.base_mva,
                    rate_mw: limit[e] * net.base_mva,
                    pre_loading: crate::contingency::report::loading(flow[e], limit[e]),
                    worst_loading: (limit[e] > 0.0 && chunk.line_worst_outage[e] != u32::MAX)
                        .then_some(chunk.line_worst_loading[e]),
                    worst_case: (chunk.line_worst_outage[e] != u32::MAX)
                        .then_some(chunk.line_worst_outage[e] as usize),
                }
            })
            .collect();
        let violations = chunk
            .violations
            .iter()
            .map(|v| ContingencyViolationRow {
                case: v.outage as usize,
                line: id(v.line),
                post_loading: v.post_loading,
                post_mw: v.post_pu * net.base_mva,
            })
            .collect();
        let monitored = monitored_rows(chunk, net, point, limit, cases.len(), |i| {
            chunk.outage[i] as usize - chunk.start
        });
        let (interfaces, interface_violations) =
            interface_rows(chunk, net, point, options, |c| c as usize);
        let interfaces = interfaces.into_iter().map(Into::into).collect();
        let interface_violations = interface_violations.into_iter().map(Into::into).collect();
        ContingencyListReport {
            bus_numbering: net.bus_numbering(),
            basis: "dc".into(),
            rating: Some(options.rating),
            base_flows: Some(base),
            threshold: options.threshold,
            factor,
            start: chunk.start,
            len: chunk.len,
            total: resolved.cases.len(),
            screened: chunk.count(OutageStatus::Screened),
            splits_network: chunk.count(OutageStatus::SplitsNetwork),
            near_singular: chunk.count(OutageStatus::NearSingular),
            island_dropped: chunk.count(OutageStatus::IslandDropped),
            system_loss: chunk.count(OutageStatus::SystemLoss),
            unresolved: cases.iter().filter(|c| c.unresolved.is_some()).count(),
            dialect: resolved.dialect.clone(),
            notes: [
                resolved.notes.as_slice(),
                options
                    .monitored
                    .as_ref()
                    .map_or(&[][..], |m| m.notes.as_slice()),
            ]
            .concat(),
            cases,
            lines,
            violations,
            monitored,
            unmonitored: options
                .monitored
                .as_ref()
                .map(|m| m.unmonitored.clone())
                .unwrap_or_default(),
            interfaces,
            interface_violations,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[non_exhaustive]
pub struct ContingencyInterfaceRow {
    pub name: String,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rate_mw: Option<f64>,
    pub pre_mw: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pre_loading: Option<f64>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worst_mw: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worst_loading: Option<f64>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worst_case: Option<usize>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[non_exhaustive]
pub struct ContingencyInterfaceViolationRow {
    pub case: usize,
    pub interface: usize,
    pub post_loading: Option<f64>,
    pub post_mw: f64,
}

impl From<InterfaceRow> for ContingencyInterfaceRow {
    fn from(row: InterfaceRow) -> Self {
        ContingencyInterfaceRow {
            name: row.name,
            rate_mw: row.rate_mw,
            pre_mw: row.pre_mw,
            pre_loading: row.pre_loading,
            worst_mw: row.worst_mw,
            worst_loading: row.worst_loading,
            worst_case: row.worst_outage,
        }
    }
}

impl From<InterfaceViolationRow> for ContingencyInterfaceViolationRow {
    fn from(row: InterfaceViolationRow) -> Self {
        ContingencyInterfaceViolationRow {
            case: row.outage,
            interface: row.interface,
            post_loading: row.post_loading,
            post_mw: row.post_mw,
        }
    }
}

impl From<&ContingencyInterfaceRow> for InterfaceRow {
    fn from(row: &ContingencyInterfaceRow) -> Self {
        InterfaceRow {
            name: row.name.clone(),
            rate_mw: row.rate_mw,
            pre_mw: row.pre_mw,
            pre_loading: row.pre_loading,
            worst_mw: row.worst_mw,
            worst_loading: row.worst_loading,
            worst_outage: row.worst_case,
        }
    }
}

impl From<&ContingencyLineRow> for LineRow {
    fn from(row: &ContingencyLineRow) -> Self {
        LineRow {
            branch: row.branch,
            uid: row.uid.clone(),
            pre_mw: row.pre_mw,
            rate_mw: row.rate_mw,
            pre_loading: row.pre_loading,
            worst_loading: row.worst_loading,
            worst_outage: None,
        }
    }
}
