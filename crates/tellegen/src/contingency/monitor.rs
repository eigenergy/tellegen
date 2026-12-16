//! Thermal, voltage and signed-interface selections on the prepared network.

use std::collections::HashMap;

use powerio::{MonitorStatement, MonitoredSet, SubsystemSet};
use serde::{Deserialize, Serialize};

use crate::contingency::binding::{Bound, FileElement};
use crate::contingency::list::{Note, ResolvedList};
use crate::contingency::model::DcModel;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Rating {
    #[default]
    #[serde(alias = "A")]
    A,
    #[serde(alias = "B")]
    B,
    #[serde(alias = "C")]
    C,
}

impl Rating {
    pub(crate) fn index(self) -> usize {
        match self {
            Rating::A => 0,
            Rating::B => 1,
            Rating::C => 2,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KvRange {
    pub low: f64,
    pub high: f64,
}

impl KvRange {
    pub fn contains(&self, kv: f64) -> bool {
        self.low <= kv && kv <= self.high
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
#[non_exhaustive]
pub struct BranchFilter {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kv: Option<KvRange>,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub areas: Option<Vec<usize>>,
}

impl BranchFilter {
    pub(crate) fn validate(&self) -> Result<(), String> {
        if let Some(KvRange { low, high }) = self.kv {
            ordered(low, high, "monitor kV")?;
        }
        Ok(())
    }

    pub fn new(kv: Option<KvRange>, areas: Option<Vec<usize>>) -> Self {
        BranchFilter { kv, areas }
    }

    pub fn is_empty(&self) -> bool {
        self.kv.is_none() && self.areas.is_none()
    }

    pub fn keeps(&self, net: &DcModel, e: usize) -> bool {
        if e >= net.m {
            return false;
        }
        let ends = [net.br_from[e], net.br_to[e]];
        let in_kv = |k: usize| {
            self.kv
                .is_none_or(|range| net.is_star_bus(k) || range.contains(net.bus_kv[k]))
        };
        let in_areas = |k: usize| {
            !net.is_star_bus(k)
                && self
                    .areas
                    .as_ref()
                    .is_some_and(|areas| areas.contains(&net.bus_area[k]))
        };
        ends.iter().all(|&k| in_kv(k))
            && (self.areas.is_none() || ends.iter().any(|&k| in_areas(k)))
    }

    pub fn keeps_bus(&self, net: &DcModel, k: usize) -> bool {
        if k >= net.n {
            return false;
        }
        self.kv.is_none_or(|range| range.contains(net.bus_kv[k]))
            && self
                .areas
                .as_ref()
                .is_none_or(|areas| areas.contains(&net.bus_area[k]))
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct MonitoredInterface {
    pub name: String,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rating_mw: Option<f64>,

    /// Dense branch and direction, +1 from the stored end or -1 from the opposite end.
    pub members: Vec<(u32, f64)>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Monitored {
    /// Resolved files are tied to the ordered buses and equipment of their study.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) topology: Option<String>,
    pub branches: Vec<bool>,

    pub bands: Vec<Option<(f64, f64)>>,

    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub base_bands: Vec<Option<(f64, f64)>>,

    pub deviations: Vec<Option<(f64, Option<f64>)>>,

    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub branch_comments: Vec<Option<String>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bus_comments: Vec<Option<String>>,

    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub case_buses: Vec<(String, u32)>,

    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub interfaces: Vec<MonitoredInterface>,

    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<Note>,

    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unmonitored: Vec<String>,
}

pub(crate) fn ordered(low: f64, high: f64, what: &str) -> Result<(), String> {
    if low.is_finite() && high.is_finite() && low >= 0. && low <= high {
        Ok(())
    } else {
        Err(format!(
            "{what} requires finite nonnegative bounds in increasing order"
        ))
    }
}

// Check the individual statement before selecting buses. Intersecting two
// ranges can hide invalid endpoints, as can resolving an empty scope.
fn check_limits(statement: &MonitorStatement) -> Result<(), String> {
    use powerio::MonitorScope;
    let scope = match statement {
        MonitorStatement::BranchesInSubsystemKvRange { kv_range, .. }
        | MonitorStatement::TiesFromSubsystemKvRange { kv_range, .. } => {
            return ordered(kv_range.0, kv_range.1, "monitor kV");
        }
        MonitorStatement::VoltageRange { scope, vmin, vmax } => {
            ordered(*vmin, *vmax, "monitored voltage")?;
            scope
        }
        MonitorStatement::VoltageRangeWithPre {
            scope,
            vmin,
            vmax,
            pre_min,
            pre_max,
        } => {
            ordered(*vmin, *vmax, "monitored voltage")?;
            ordered(*pre_min, *pre_max, "base voltage")?;
            scope
        }
        MonitorStatement::VoltageDeviation { scope, down, up } => {
            if !down.is_finite() || *down < 0. || up.is_some_and(|x| !x.is_finite() || x < 0.) {
                return Err("voltage changes must be finite and nonnegative".into());
            }
            scope
        }
        _ => return Ok(()),
    };
    if let MonitorScope::Kv { kv } | MonitorScope::SubsystemKv { kv, .. } = scope {
        if !kv.is_finite() || *kv < 0. {
            return Err("monitor kV must be finite and nonnegative".into());
        }
    }
    Ok(())
}

// Include source identities and orientation. Equal vector lengths alone cannot
// detect a changed branch order or a different retained island.
fn topology(dc: &DcModel) -> String {
    use sha2::{Digest, Sha256};
    let mut hash = Sha256::new();
    for column in [
        &dc.bus_ids,
        &dc.branch_ids,
        &dc.br_from,
        &dc.br_to,
        &dc.bus_area,
    ] {
        hash.update((column.len() as u64).to_le_bytes());
        for &id in column {
            hash.update((id as u64).to_le_bytes());
        }
    }
    for kv in &dc.bus_kv {
        hash.update(kv.to_le_bytes());
    }
    for text in dc
        .bus_uids
        .iter()
        .chain(&dc.branch_uids)
        .map(|s| s.as_deref().unwrap_or(""))
        .chain(dc.branch_identities.iter().map(String::as_str))
    {
        hash.update((text.len() as u64).to_le_bytes());
        hash.update(text.as_bytes());
    }
    for id in &dc.branch_source_rows {
        hash.update(id.map_or(u64::MAX, |r| r as u64).to_le_bytes());
    }
    crate::content_id::format_sha256(&hash.finalize())
}

impl Monitored {
    pub(crate) fn bound(mut self, dc: &DcModel) -> Result<Self, String> {
        self.validate(dc)?;
        self.topology = Some(topology(dc));
        Ok(self)
    }

    pub(crate) fn validate(&self, dc: &DcModel) -> Result<(), String> {
        for (name, len, want) in [
            ("branch selection", self.branches.len(), dc.m),
            ("branch comments", self.branch_comments.len(), dc.m),
            ("voltage bands", self.bands.len(), dc.n),
            ("base bands", self.base_bands.len(), dc.n),
            ("voltage deviations", self.deviations.len(), dc.n),
            ("bus comments", self.bus_comments.len(), dc.n),
        ] {
            if len != 0 && len != want {
                return Err(format!("{name} holds {len} rows for {want} elements"));
            }
        }
        if self
            .topology
            .as_ref()
            .is_some_and(|key| key != &topology(dc))
        {
            return Err(
                "the monitor was resolved against a different network or equipment order".into(),
            );
        }
        if self
            .case_buses
            .iter()
            .any(|(case, k)| case.trim().is_empty() || *k as usize >= dc.n)
        {
            return Err("an exclusion names an empty case or an unknown bus".into());
        }
        for &(low, high) in self.bands.iter().chain(&self.base_bands).flatten() {
            ordered(low, high, "monitored voltage")?;
        }
        for &(down, up) in self.deviations.iter().flatten() {
            if !down.is_finite() || down < 0. || up.is_some_and(|x| !x.is_finite() || x < 0.) {
                return Err("voltage changes must be finite and nonnegative".into());
            }
        }
        for interface in &self.interfaces {
            if interface.name.trim().is_empty() || interface.members.is_empty() {
                return Err("an interface needs a name and at least one active member".into());
            }
            if interface
                .rating_mw
                .is_some_and(|r| !r.is_finite() || r < 0.)
            {
                return Err(format!(
                    "interface '{}' needs a finite nonnegative MW rating",
                    interface.name
                ));
            }
            if interface
                .members
                .iter()
                .any(|&(e, sign)| e as usize >= dc.m || sign.abs() != 1.)
            {
                return Err(format!(
                    "interface '{}' has an unknown branch or invalid direction",
                    interface.name
                ));
            }
        }
        Ok(())
    }

    /// Resolve the file against the original equipment, then place the
    /// selected terminals in prepared network order. Keep omitted rows in
    /// the report and reject an interface that lost a required member.
    pub fn resolve_dc(
        dc: &DcModel,
        mon: &MonitoredSet,
        sub: &SubsystemSet,
    ) -> Result<Monitored, String> {
        let mut refused: Vec<String> = mon
            .retained
            .iter()
            .map(|r| format!("line {}: {} is outside the grammar", r.line, r.text))
            .collect();
        for (row, statement) in mon.statements.iter().enumerate() {
            check_limits(statement).map_err(|e| format!("monitor statement {}: {e}", row + 1))?;
            match statement {
                MonitorStatement::Interface { retained, .. }
                | MonitorStatement::Branches { retained, .. } => refused.extend(
                    retained
                        .iter()
                        .map(|r| format!("line {}: {} is outside the grammar", r.line, r.text)),
                ),
                _ => {}
            }
        }

        let binding = dc.binding();
        let parsed = binding.parsed();
        // PowerIO's monitor scopes operate on branch rows. On a network with
        // switches, give that resolver the same physical rows as the study.
        // Resolve explicit circuit IDs on the source first: a projected
        // switch may receive another ID beside a parallel line.
        let mut projected = HashMap::new();
        let resolution = if parsed.switches().iter().any(|switch| switch.closed) {
            let view = super::equipment::project_switches(parsed).map_err(|e| e.to_string())?;
            let index = powerio::PsseEquipmentIndex::new(&view.network);
            for (source, row) in view.switch_rows.iter().enumerate() {
                if let Some(row) = row {
                    projected.insert(*row, source);
                }
            }
            let mut mapped = mon.clone();
            for statement in &mut mapped.statements {
                let (MonitorStatement::Interface { branches, .. }
                | MonitorStatement::Branches { branches, .. }) = statement
                else {
                    continue;
                };
                for branch in branches {
                    let item = binding.pair(branch.from, branch.to, &branch.circuit)?;
                    let row = match item {
                        FileElement::Branch(row) => row,
                        FileElement::Switch(row) => view.switch_rows[row]
                            .ok_or_else(|| format!("{} is not in service", binding.name(item)))?,
                        FileElement::Transformer3w(_) => {
                            return Err("an interface member needs a terminal pair".into())
                        }
                    };
                    branch.circuit = index.circuit_ids()[row].clone();
                }
            }
            mapped.resolve_with(&index, sub)
        } else {
            mon.resolve_with(&binding.index, sub)
        };
        let element = |row: usize| {
            projected
                .get(&row)
                .copied()
                .map_or(FileElement::Branch(row), FileElement::Switch)
        };
        refused.extend(
            resolution
                .diagnostics()
                .iter()
                .map(|d| d.message().to_string()),
        );
        if !refused.is_empty() {
            return Err(format!(
                "the monitored element file cannot be applied: {}",
                refused.join("; ")
            ));
        }

        let mut interfaces = Vec::new();
        for interface in &resolution.interfaces {
            let mut members = Vec::new();
            for member in &interface.members {
                let item = element(member.row);
                match binding.place(item) {
                    Bound::Branches(rows) => {
                        let sign = if member.reversed { -1. } else { 1. };
                        members.extend(rows.into_iter().map(|e| (e as u32, sign)));
                    }
                    Bound::Gone(reason) => refused.push(format!(
                        "interface '{}': {}: {reason}",
                        interface.name,
                        binding.name(item)
                    )),
                }
            }
            interfaces.push(MonitoredInterface {
                name: interface.name.clone(),
                rating_mw: interface.rating_mw,
                members,
            });
        }
        if !refused.is_empty() {
            return Err(format!(
                "the monitored element file cannot be applied: {}",
                refused.join("; ")
            ));
        }

        let mut unmonitored = Vec::new();
        let mut branches = vec![false; dc.m];
        let branches_and_ties = resolution
            .branch_rows
            .iter()
            .chain(&resolution.tie_rows)
            .map(|&row| element(row));
        let transformers = resolution
            .transformer_3w_rows
            .iter()
            .copied()
            .map(FileElement::Transformer3w);
        for item in branches_and_ties.chain(transformers) {
            match binding.place(item) {
                Bound::Branches(cols) => {
                    for e in cols {
                        branches[e] = true;
                    }
                }
                Bound::Gone(reason) => {
                    unmonitored.push(format!("{}: {reason}", binding.name(item)))
                }
            }
        }

        let dense_bus = |row: usize| match binding.bus(parsed.buses()[row].id.0) {
            Ok(crate::contingency::binding::BusBound::Dense(k)) => Some(k),
            _ => None,
        };

        let two = resolution.voltage_ranges.iter().map(|scope| (scope, None));
        let four = resolution
            .voltage_ranges_with_pre
            .iter()
            .map(|(scope, pre)| (scope, Some(*pre)));
        let mut bands = Bands::new(dc.n, "");
        let mut base_bands = Bands::new(dc.n, "base case ");
        for (i, (scope, pre)) in two.chain(four).enumerate() {
            let at = i + 1;
            let buses: Vec<usize> = scope
                .bus_rows
                .iter()
                .filter_map(|&row| dense_bus(row))
                .collect();
            let band = (scope.low, scope.high.unwrap_or(f64::MAX));
            bands.narrow(&buses, band, at, &dc.bus_ids)?;
            if let Some(pre) = pre {
                base_bands.narrow(&buses, pre, at, &dc.bus_ids)?;
            }
        }
        let bands = bands.bands;

        let base_bands = if base_bands.bands.iter().any(Option::is_some) {
            base_bands.bands
        } else {
            Vec::new()
        };
        let mut deviations: Vec<Option<(f64, Option<f64>)>> = vec![None; dc.n];
        for scope in &resolution.voltage_deviations {
            for k in scope.bus_rows.iter().filter_map(|&row| dense_bus(row)) {
                deviations[k] = Some(match deviations[k] {
                    None => (scope.low, scope.high),
                    Some((down, up)) => (
                        down.min(scope.low),
                        match (up, scope.high) {
                            (Some(a), Some(b)) => Some(a.min(b)),
                            (a, b) => a.or(b),
                        },
                    ),
                });
            }
        }
        Monitored {
            branches,
            bands,
            base_bands,
            deviations,
            interfaces,
            unmonitored,
            ..Monitored::default()
        }
        .bound(dc)
    }

    pub fn branch(&self, e: usize) -> bool {
        self.branches.get(e).copied().unwrap_or(false)
    }

    pub fn bus(&self, k: usize) -> bool {
        self.band(k).is_some() || self.deviation(k).is_some()
    }

    pub fn band(&self, k: usize) -> Option<(f64, f64)> {
        self.bands.get(k).copied().flatten()
    }

    pub fn base_band(&self, k: usize) -> Option<(f64, f64)> {
        self.base_bands.get(k).copied().flatten()
    }

    pub fn branch_comment(&self, e: usize) -> Option<&str> {
        self.branch_comments.get(e).and_then(|c| c.as_deref())
    }

    pub fn bus_comment(&self, k: usize) -> Option<&str> {
        self.bus_comments.get(k).and_then(|c| c.as_deref())
    }

    pub fn deviation(&self, k: usize) -> Option<(f64, Option<f64>)> {
        self.deviations.get(k).copied().flatten()
    }
    pub(crate) fn quiet_cases(&self, resolved: &mut ResolvedList) {
        if self.case_buses.is_empty() {
            return;
        }
        let mut by_name: HashMap<&str, Vec<usize>> = HashMap::new();
        for (i, head) in resolved.heads.iter().enumerate() {
            by_name.entry(head.name.as_str()).or_default().push(i);
        }
        let mut missing: Vec<&str> = Vec::new();
        for (name, k) in &self.case_buses {
            match by_name.get(name.as_str()) {
                Some(cases) => {
                    for &i in cases {
                        let quiet = &mut resolved.cases[i].quiet_buses;
                        if !quiet.contains(k) {
                            quiet.push(*k);
                        }
                    }
                }
                None if !missing.contains(&name.as_str()) => missing.push(name),
                None => {}
            }
        }
        for name in missing {
            resolved.notes.push(Note::new(
                "TARA.EXC.CASE_UNKNOWN",
                format!("an exclusion names case '{name}', which the list does not hold"),
            ));
        }
    }
}

pub fn parse_mon(text: &str) -> Result<(MonitoredSet, Vec<Note>), String> {
    super::list::check_size(text)?;
    let parsed = MonitoredSet::parse(text).map_err(|e| e.to_string())?;
    let notes = parsed.diagnostics.iter().map(Note::from).collect();
    Ok((parsed.set, notes))
}

struct Bands {
    bands: Vec<Option<(f64, f64)>>,
    set_by: Vec<(usize, usize)>,

    what: &'static str,
}

impl Bands {
    fn new(n: usize, what: &'static str) -> Bands {
        Bands {
            bands: vec![None; n],
            set_by: vec![(0, 0); n],
            what,
        }
    }

    fn narrow(
        &mut self,
        buses: &[usize],
        (low, high): (f64, f64),
        at: usize,
        bus_ids: &[usize],
    ) -> Result<(), String> {
        for &k in buses {
            let Some((lo, hi)) = self.bands[k] else {
                self.bands[k] = Some((low, high));
                self.set_by[k] = (at, at);
                continue;
            };
            let (by_lo, by_hi) = self.set_by[k];
            if low > hi || high < lo {
                let other = if low > hi { by_hi } else { by_lo };
                return Err(format!(
                    "the monitored element file cannot be applied: voltage range statements {other} and {at} leave bus {} no {}band",
                    bus_ids[k], self.what
                ));
            }
            self.bands[k] = Some((lo.max(low), hi.min(high)));
            self.set_by[k] = (
                if low > lo { at } else { by_lo },
                if high < hi { at } else { by_hi },
            );
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
