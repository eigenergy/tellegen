//! Outage selection, electrical connectivity and result tables.

use crate::contingency::bridges::{bridge_tree, BridgeTree};
pub use crate::contingency::screener::FactorKind;

use serde::{Deserialize, Serialize};

use crate::contingency::basis::BaseFlows;
use crate::contingency::identity::{identities, BranchIdentity};
use crate::contingency::model::DcModel;
pub use crate::contingency::monitor::BranchFilter;
use crate::contingency::monitor::{Monitored, Rating};
/// Base powers and monitoring choices for one screening pass.
#[derive(Debug)]
pub(crate) struct ScreenPoint<'a> {
    /// Per-unit active flows in the full dense column order.
    pub flow: &'a [f64],

    /// Watched columns with finite ratings, including explicit zero limits.
    pub monitored: Vec<u32>,
    /// Inverse per-unit line limits indexed by dense column.
    pub inv_fmax: Vec<f64>,
    /// Zero ratings have no loading ratio. Test their absolute transfer.
    pub zero_limit: Vec<bool>,
    pub zero_interface: Vec<bool>,
    pub zero_tolerance_pu: f64,

    /// Requested table columns, including unrated ones.
    pub table: Vec<u32>,

    /// Signed interface members and inverse per-unit ratings.
    pub interfaces: Vec<(&'a [(u32, f64)], f64)>,
}

impl<'a> ScreenPoint<'a> {
    pub(crate) fn with_options(net: &DcModel, flow: &'a [f64], opts: &'a ScreenOptions) -> Self {
        let limit = opts.limit(net);
        let watched = opts.watched(net);
        let monitored = watched
            .iter()
            .copied()
            .filter(|&e| limit[e as usize].is_finite())
            .collect();
        let inv_fmax = limit
            .iter()
            .map(|&f| {
                if f > 0.0 && f.is_finite() {
                    1.0 / f
                } else {
                    0.0
                }
            })
            .collect();
        let interfaces = opts
            .monitored
            .as_ref()
            .map(|m| {
                m.interfaces
                    .iter()
                    .map(|i| {
                        let inv = i
                            .rating_mw
                            .filter(|r| *r > 0. && r.is_finite())
                            .map_or(0., |r| net.base_mva / r);
                        (i.members.as_slice(), inv)
                    })
                    .collect()
            })
            .unwrap_or_default();
        ScreenPoint {
            flow,
            monitored,
            inv_fmax,
            zero_limit: limit.iter().map(|&mw| mw == 0.).collect(),
            zero_tolerance_pu: 1e-6 / net.base_mva,
            zero_interface: opts
                .monitored
                .as_ref()
                .map(|m| {
                    m.interfaces
                        .iter()
                        .map(|i| i.rating_mw == Some(0.))
                        .collect()
                })
                .unwrap_or_default(),
            table: if opts.keeps_flow_table() {
                watched
            } else {
                Vec::new()
            },
            interfaces,
        }
    }
}

pub const DEFAULT_THRESHOLD: f64 = 1.0;

pub const DEFAULT_BLOCK: usize = 64;

pub const DEFAULT_CHUNK: usize = 256;

pub const MAX_FLOW_TABLE: usize = 20_000_000;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct ScreenOptions {
    pub threshold: f64,

    pub block: usize,

    pub islands: IslandPolicy,

    #[serde(deserialize_with = "rating_or_default")]
    pub rating: Rating,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub monitored: Option<Monitored>,

    #[serde(skip_serializing_if = "BranchFilter::is_empty")]
    pub monitor: BranchFilter,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub flow_table: Option<bool>,
}

impl Default for ScreenOptions {
    fn default() -> Self {
        ScreenOptions {
            threshold: DEFAULT_THRESHOLD,
            block: DEFAULT_BLOCK,
            islands: IslandPolicy::Drop,
            rating: Rating::A,
            monitored: None,
            monitor: BranchFilter::default(),
            flow_table: None,
        }
    }
}

impl ScreenOptions {
    pub fn keeps_flow_table(&self) -> bool {
        self.flow_table.unwrap_or(self.monitored.is_some())
    }

    pub(crate) fn limit<'m>(&self, net: &'m DcModel) -> &'m [f64] {
        &net.rate[self.rating.index()]
    }

    pub fn watches(&self, net: &DcModel, e: usize) -> bool {
        self.monitored.as_ref().is_none_or(|m| m.branch(e)) && self.monitor.keeps(net, e)
    }

    pub fn watched(&self, net: &DcModel) -> Vec<u32> {
        (0..net.m)
            .filter(|&e| net.sw[e] > 0.0 && self.watches(net, e))
            .map(|e| e as u32)
            .collect()
    }
}

fn rating_or_default<'de, D: serde::Deserializer<'de>>(reader: D) -> Result<Rating, D::Error> {
    Ok(Option::<Rating>::deserialize(reader)?.unwrap_or_default())
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum IslandPolicy {
    #[default]
    Drop,

    Report,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum OutageStatus {
    Screened,

    SplitsNetwork,

    NearSingular,

    IslandDropped,

    NotConverged,

    Prefiltered,

    SystemLoss,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Violation {
    pub outage: u32,
    pub line: u32,
    pub post_loading: Option<f64>,

    pub post_pu: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct InterfaceViolation {
    pub outage: u32,
    pub interface: u32,
    pub post_loading: Option<f64>,

    pub post_pu: f64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(crate) struct ScreenChunk {
    pub start: usize,
    pub len: usize,
    pub total: usize,
    pub outage: Vec<u32>,
    pub status: Vec<OutageStatus>,

    pub worst_line: Vec<u32>,
    pub worst_loading: Vec<f64>,

    #[serde(default)]
    pub island_buses: Vec<u32>,

    #[serde(default)]
    pub island_pu: Vec<f64>,
    pub violations: Vec<Violation>,
    pub line_worst_loading: Vec<f64>,

    pub line_worst_outage: Vec<u32>,

    #[serde(default)]
    pub table_width: usize,

    #[serde(default, deserialize_with = "deserialize_flows")]
    pub table: Vec<f64>,

    #[serde(default)]
    pub interface_worst_pu: Vec<f64>,
    #[serde(default)]
    pub interface_worst_outage: Vec<u32>,
    #[serde(default)]
    pub interface_violations: Vec<InterfaceViolation>,
}

fn deserialize_flows<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<f64>, D::Error> {
    struct Flows;
    impl<'de> serde::de::Visitor<'de> for Flows {
        type Value = Vec<f64>;

        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("an array of flows or nulls")
        }

        fn visit_seq<A: serde::de::SeqAccess<'de>>(
            self,
            mut seq: A,
        ) -> Result<Self::Value, A::Error> {
            let mut flows = Vec::new();
            while let Some(flow) = seq.next_element::<Option<f64>>()? {
                flows.push(flow.unwrap_or(f64::NAN));
            }
            Ok(flows)
        }
    }
    d.deserialize_seq(Flows)
}

impl ScreenChunk {
    pub fn empty(m: usize, total: usize) -> Self {
        ScreenChunk {
            start: 0,
            len: 0,
            total,
            outage: Vec::new(),
            status: Vec::new(),
            worst_line: Vec::new(),
            worst_loading: Vec::new(),
            island_buses: Vec::new(),
            island_pu: Vec::new(),
            violations: Vec::new(),
            line_worst_loading: vec![0.0; m],
            line_worst_outage: vec![u32::MAX; m],
            table_width: 0,
            table: Vec::new(),
            interface_worst_pu: Vec::new(),
            interface_worst_outage: Vec::new(),
            interface_violations: Vec::new(),
        }
    }

    #[cfg(any(test, not(target_arch = "wasm32")))]
    pub fn concat(mut chunks: Vec<ScreenChunk>) -> ScreenChunk {
        chunks.sort_by_key(|c| c.start);
        let table_len = chunks.iter().map(|c| c.table.len()).sum::<usize>();
        let mut it = chunks.into_iter();
        let Some(mut out) = it.next() else {
            return ScreenChunk::default();
        };
        out.table.reserve_exact(table_len - out.table.len());
        for c in it {
            out.merge(c);
        }
        out
    }

    pub fn merge(&mut self, other: ScreenChunk) {
        debug_assert_eq!(
            self.start + self.len,
            other.start,
            "chunks must be contiguous"
        );
        self.len += other.len;
        self.total = self.total.max(other.total);
        self.outage.extend(other.outage);
        self.status.extend(other.status);
        self.worst_line.extend(other.worst_line);
        self.worst_loading.extend(other.worst_loading);
        self.island_buses.extend(other.island_buses);
        self.island_pu.extend(other.island_pu);
        self.violations.extend(other.violations);
        self.table_width = self.table_width.max(other.table_width);
        self.table.extend(other.table);
        if self.line_worst_loading.len() < other.line_worst_loading.len() {
            self.line_worst_loading
                .resize(other.line_worst_loading.len(), 0.0);
            self.line_worst_outage
                .resize(other.line_worst_outage.len(), u32::MAX);
        }
        for (l, &v) in other.line_worst_loading.iter().enumerate() {
            if v > self.line_worst_loading[l] {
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
}

#[derive(Clone, Debug)]
pub(crate) struct ScreenSet {
    pub list: Vec<u32>,

    pub tree: BridgeTree,

    star_before: Vec<u32>,

    partner: Vec<u32>,

    live_buses: u32,
}

impl ScreenSet {
    #[inline(always)]
    pub(crate) fn bridge(&self, k: usize) -> bool {
        self.tree.bridge[k]
    }

    #[inline(always)]
    pub(crate) fn partner(&self, k: usize) -> Option<u32> {
        self.partner.get(k).copied().filter(|&p| p != u32::MAX)
    }

    pub(crate) fn opened(&self, k: u32) -> Vec<u32> {
        std::iter::once(k).chain(self.partner(k as usize)).collect()
    }

    pub(crate) fn loses_system(&self, cut: u32) -> bool {
        cut > self.live_buses.saturating_sub(cut)
    }

    pub(crate) fn source_buses_cut(&self, child: u32) -> u32 {
        let size = self.tree.subtree_size(child);
        if self.star_before.is_empty() {
            return size;
        }
        let (tin, tout) = (
            self.tree.tin[child as usize] as usize,
            self.tree.tout[child as usize] as usize,
        );
        size - (self.star_before[tout + 1] - self.star_before[tin])
    }
}

pub(crate) fn enumerate(net: &DcModel) -> ScreenSet {
    enumerate_mask(net, &crate::contingency::bridges::dc_closed(net))
}

#[cfg(test)]
pub(crate) fn enumerate_ac(net: &DcModel) -> ScreenSet {
    let mask: Vec<_> = net.sw.iter().map(|&sw| sw > 0.).collect();
    enumerate_mask(net, &mask)
}

fn enumerate_mask(net: &DcModel, mask: &[bool]) -> ScreenSet {
    // A purely resistive line is an AC connection and has no DC transfer.
    // Both methods enumerate the same physical branch and winding outages.
    let closed: Vec<bool> = net.sw.iter().map(|&s| s > 0.0).collect();
    let tree = bridge_tree(net.n, &net.br_from, &net.br_to, mask, net.ref_bus);
    let list = (0..net.m)
        .filter(|&e| closed[e])
        .map(|e| e as u32)
        .collect();
    let mut star_before = Vec::new();
    if net.n_source_buses < net.n {
        let mut star_at = vec![0u32; net.n];
        for v in net.n_source_buses..net.n {
            star_at[tree.tin[v] as usize] = 1;
        }
        star_before = std::iter::once(0)
            .chain(star_at.iter().scan(0u32, |acc, &s| {
                *acc += s;
                Some(*acc)
            }))
            .collect();
    }
    let mut partner = Vec::new();
    let source = net.source();
    for (row, windings) in net.transformer_3w_windings.iter().enumerate() {
        if !source.transformers_3w()[row].in_service {
            continue;
        }
        let closed_windings: Vec<u32> = windings
            .iter()
            .copied()
            .filter(|&e| closed[e as usize])
            .collect();
        if let [a, b] = closed_windings[..] {
            if partner.is_empty() {
                partner = vec![u32::MAX; net.m];
            }
            partner[a as usize] = b;
            partner[b as usize] = a;
        }
    }
    let live_buses = net.live[..net.n_source_buses]
        .iter()
        .filter(|&&live| live)
        .count() as u32;
    ScreenSet {
        list,
        tree,
        star_before,
        partner,
        live_buses,
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[non_exhaustive]
pub struct OutageRow {
    pub branch: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uid: Option<String>,
    pub status: OutageStatus,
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
pub struct LineRow {
    pub branch: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uid: Option<String>,
    pub pre_mw: f64,
    pub rate_mw: f64,
    pub pre_loading: Option<f64>,

    pub worst_loading: Option<f64>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worst_outage: Option<usize>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[non_exhaustive]
pub struct ViolationRow {
    pub outage: usize,
    pub line: usize,
    pub post_loading: Option<f64>,
    pub post_mw: f64,
}

#[derive(Clone, Debug, Deserialize)]
#[non_exhaustive]
pub struct MonitoredRow {
    pub branch: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uid: Option<String>,

    #[serde(flatten)]
    pub identity: BranchIdentity,
    pub from_kv: f64,
    pub to_kv: f64,

    pub rate_a_mw: Option<f64>,
    pub rate_b_mw: Option<f64>,
    pub rate_c_mw: Option<f64>,

    pub rate_mw: Option<f64>,

    pub pre_mw: f64,

    pub pre_loading: Option<f64>,

    pub post_mw: Vec<Option<f64>>,
}

impl MonitoredRow {
    pub fn post_loading(&self, column: usize) -> Option<f64> {
        let limit = self.rate_mw.filter(|&mw| mw > 0.)?;
        self.post_mw
            .get(column)
            .copied()
            .flatten()
            .map(|mw| mw.abs() / limit)
    }
}

impl Serialize for MonitoredRow {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;

        struct Loading<'a>(&'a MonitoredRow);
        impl Serialize for Loading<'_> {
            fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
                s.collect_seq((0..self.0.post_mw.len()).map(|c| self.0.post_loading(c)))
            }
        }
        let mut map = serializer.serialize_map(None)?;
        map.serialize_entry("branch", &self.branch)?;
        if let Some(uid) = &self.uid {
            map.serialize_entry("uid", uid)?;
        }
        map.serialize_entry("from_bus", &self.identity.from_bus)?;
        map.serialize_entry("to_bus", &self.identity.to_bus)?;
        map.serialize_entry("circuit", &self.identity.circuit)?;
        if let Some(buses) = &self.identity.three_winding_buses {
            map.serialize_entry("three_winding_buses", buses)?;
        }
        if let Some(circuit) = &self.identity.three_winding_circuit {
            map.serialize_entry("three_winding_circuit", circuit)?;
        }
        map.serialize_entry("from_kv", &self.from_kv)?;
        map.serialize_entry("to_kv", &self.to_kv)?;
        map.serialize_entry("rate_a_mw", &self.rate_a_mw)?;
        map.serialize_entry("rate_b_mw", &self.rate_b_mw)?;
        map.serialize_entry("rate_c_mw", &self.rate_c_mw)?;
        map.serialize_entry("rate_mw", &self.rate_mw)?;
        map.serialize_entry("pre_mw", &self.pre_mw)?;
        map.serialize_entry("pre_loading", &self.pre_loading)?;
        map.serialize_entry("post_mw", &self.post_mw)?;
        map.serialize_entry("post_loading", &Loading(self))?;
        map.end()
    }
}

pub(crate) fn monitored_rows(
    chunk: &ScreenChunk,
    net: &DcModel,
    point: &ScreenPoint<'_>,
    limit: &[f64],
    records: usize,
    column: impl Fn(usize) -> usize,
) -> Vec<MonitoredRow> {
    let width = chunk.table_width;
    if width == 0 || point.table.len() != width {
        return Vec::new();
    }
    let ids = identities(net);
    let mva = net.base_mva;
    point
        .table
        .iter()
        .enumerate()
        .map(|(j, &l)| {
            let e = l as usize;
            let mut post_mw = vec![None; records];
            for i in 0..chunk.outage.len() {
                let flow = chunk.table[i * width + j];
                if flow.is_nan() {
                    continue;
                }
                let c = column(i);
                post_mw[c] = Some(flow * mva);
            }
            let rate_a = net.rate[0][e];
            MonitoredRow {
                branch: net.branch_ids[e],
                uid: net.branch_uids[e].clone(),
                identity: ids[e].clone(),
                from_kv: net.bus_kv[net.br_from[e]],
                to_kv: net.bus_kv[net.br_to[e]],
                rate_a_mw: rate_a.is_finite().then_some(rate_a * mva),
                rate_b_mw: net.rate[1][e].is_finite().then_some(net.rate[1][e] * mva),
                rate_c_mw: net.rate[2][e].is_finite().then_some(net.rate[2][e] * mva),
                rate_mw: limit[e].is_finite().then_some(limit[e] * mva),
                pre_mw: point.flow[e] * mva,
                pre_loading: (rate_a > 0.0 && rate_a.is_finite())
                    .then(|| point.flow[e].abs() / rate_a),
                post_mw,
            }
        })
        .collect()
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[non_exhaustive]
pub struct InterfaceRow {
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
    pub worst_outage: Option<usize>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[non_exhaustive]
pub struct InterfaceViolationRow {
    pub outage: usize,

    pub interface: usize,
    pub post_loading: Option<f64>,
    pub post_mw: f64,
}

pub(crate) fn interface_rows(
    chunk: &ScreenChunk,
    net: &DcModel,
    point: &ScreenPoint<'_>,
    options: &ScreenOptions,
    outage: impl Fn(u32) -> usize,
) -> (Vec<InterfaceRow>, Vec<InterfaceViolationRow>) {
    let Some(monitored) = options.monitored.as_ref() else {
        return (Vec::new(), Vec::new());
    };
    let mva = net.base_mva;
    let rows = monitored
        .interfaces
        .iter()
        .enumerate()
        .map(|(i, interface)| {
            let pre: f64 = interface
                .members
                .iter()
                .map(|&(e, sign)| sign * point.flow[e as usize])
                .sum();
            let loading = |pu: f64| {
                interface
                    .rating_mw
                    .filter(|&r| r > 0.0)
                    .map(|r| (pu * mva).abs() / r)
            };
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

#[derive(Clone, Debug, Serialize, Deserialize)]
#[non_exhaustive]
pub struct ScreenReport {
    pub basis: String,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rating: Option<Rating>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_flows: Option<BaseFlows>,
    pub threshold: f64,
    pub factor: FactorKind,
    pub start: usize,
    pub len: usize,
    pub total: usize,
    pub screened: usize,
    pub splits_network: usize,
    pub near_singular: usize,
    pub island_dropped: usize,

    #[serde(default)]
    pub system_loss: usize,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<super::list::Note>,
    pub outages: Vec<OutageRow>,
    pub lines: Vec<LineRow>,
    pub violations: Vec<ViolationRow>,

    #[serde(rename = "flow_table", default, skip_serializing_if = "Vec::is_empty")]
    pub monitored: Vec<MonitoredRow>,

    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unmonitored: Vec<String>,

    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub interfaces: Vec<InterfaceRow>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub interface_violations: Vec<InterfaceViolationRow>,
}

impl ScreenReport {
    pub(crate) fn from_chunk(
        chunk: &ScreenChunk,
        net: &DcModel,
        point: &ScreenPoint<'_>,
        options: &ScreenOptions,
        base: BaseFlows,
        factor: FactorKind,
    ) -> Self {
        let id = |e: u32| net.branch_ids[e as usize];
        let uid = |e: u32| net.branch_uids[e as usize].clone();
        let flow = point.flow;
        let limit = options.limit(net);
        let outages = (0..chunk.outage.len())
            .map(|i| {
                let solved = matches!(
                    chunk.status[i],
                    OutageStatus::Screened | OutageStatus::IslandDropped
                );
                let islanded = matches!(
                    chunk.status[i],
                    OutageStatus::IslandDropped | OutageStatus::SystemLoss
                );
                OutageRow {
                    branch: id(chunk.outage[i]),
                    uid: uid(chunk.outage[i]),
                    status: chunk.status[i],
                    worst_line: (solved && chunk.worst_line[i] != u32::MAX)
                        .then(|| id(chunk.worst_line[i])),
                    worst_loading: (solved && chunk.worst_line[i] != u32::MAX)
                        .then_some(chunk.worst_loading[i]),
                    island_buses: islanded.then(|| chunk.island_buses[i] as usize),
                    island_mw: islanded.then(|| chunk.island_pu[i] * net.base_mva),
                }
            })
            .collect();
        let lines = point
            .monitored
            .iter()
            .map(|&l| {
                let e = l as usize;
                LineRow {
                    branch: net.branch_ids[e],
                    uid: net.branch_uids[e].clone(),
                    pre_mw: flow[e] * net.base_mva,
                    rate_mw: limit[e] * net.base_mva,
                    pre_loading: (limit[e] > 0.0).then(|| flow[e].abs() / limit[e]),
                    worst_loading: (limit[e] > 0.0 && chunk.line_worst_outage[e] != u32::MAX)
                        .then_some(chunk.line_worst_loading[e]),
                    worst_outage: (chunk.line_worst_outage[e] != u32::MAX)
                        .then(|| id(chunk.line_worst_outage[e])),
                }
            })
            .collect();
        let violations = chunk
            .violations
            .iter()
            .map(|v| ViolationRow {
                outage: id(v.outage),
                line: id(v.line),
                post_loading: v.post_loading,
                post_mw: v.post_pu * net.base_mva,
            })
            .collect();
        let monitored = monitored_rows(chunk, net, point, limit, chunk.outage.len(), |i| i);
        let (interfaces, interface_violations) = interface_rows(chunk, net, point, options, id);
        ScreenReport {
            basis: "dc".into(),
            rating: Some(options.rating),
            base_flows: Some(base),
            threshold: options.threshold,
            factor,
            start: chunk.start,
            len: chunk.len,
            total: chunk.total,
            screened: chunk.count(OutageStatus::Screened),
            splits_network: chunk.count(OutageStatus::SplitsNetwork),
            near_singular: chunk.count(OutageStatus::NearSingular),
            island_dropped: chunk.count(OutageStatus::IslandDropped),
            system_loss: chunk.count(OutageStatus::SystemLoss),
            notes: options
                .monitored
                .as_ref()
                .map(|m| m.notes.clone())
                .unwrap_or_default(),
            outages,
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
pub struct ContingencyFlow {
    pub branch: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uid: Option<String>,
    pub pre_mw: f64,
    pub post_mw: f64,
    pub post_loading: Option<f64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[non_exhaustive]
pub struct ContingencyDetail {
    pub branch: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uid: Option<String>,
    pub status: OutageStatus,

    pub flows: Vec<ContingencyFlow>,
}

#[cfg(test)]
mod tests;
