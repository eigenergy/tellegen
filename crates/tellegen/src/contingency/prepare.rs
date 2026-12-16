//! Keep equipment identities in the input network while PowerIO merges buses,
//! selects an island and assigns a balancing reference on a working copy.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use powerio::{BalancedNetwork, BusId, BusType};
use powerio_tx::{BusMerge, BusMergeRule, IslandReferencePolicy, ZeroImpedanceRule};
use serde::{Deserialize, Serialize};

use super::equipment::ShuntRepair;
use super::error::{invalid, unsupported, Result};
use super::{devices, equipment, impedance};

/// Closed switches and the branch ties to contract before selecting an island.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[non_exhaustive]
pub enum MergeRule {
    /// Represent closed switches individually and retain all branches.
    #[default]
    None,
    /// Contract closed switches and exact zero-impedance ties.
    Exact,
    /// Use the network's zero-impedance threshold, or exact ties if absent.
    Psse,
    /// Apply the zero-resistance line rule at this threshold in per unit.
    PsseThreshold { threshold: f64 },
}

impl MergeRule {
    fn rule(self, net: &BalancedNetwork) -> Result<Option<BusMergeRule>> {
        let rule = match self {
            Self::None => return Ok(None),
            Self::Exact => BusMergeRule::exact(),
            Self::Psse => match net
                .solver()
                .as_ref()
                .and_then(|s| s.zero_impedance_threshold)
            {
                Some(_) => BusMergeRule::psse(net).map_err(invalid)?,
                None => BusMergeRule::exact(),
            },
            Self::PsseThreshold { threshold } => {
                if !threshold.is_finite() || threshold < 0. {
                    return Err(invalid("the tie threshold must be finite and nonnegative"));
                }
                BusMergeRule::new(true, Some(ZeroImpedanceRule::PsseThreshold(threshold)))
            }
        };
        Ok(Some(
            rule.with_charging(powerio_tx::MergedCharging::FoldToShunt),
        ))
    }
}

/// Select one energized AC island. HVDC transfers do not join AC islands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[non_exhaustive]
pub enum IslandChoice {
    /// Retain all rows and energize the largest island with a stated reference.
    /// The first stated reference in source order breaks a size tie.
    #[default]
    Reference,
    /// Require one energized island and one stated reference.
    Whole,
    /// Keep only the largest island and let PowerIO choose a supplied reference.
    Largest,
    /// Select by original bus id, even if the bus merged into a survivor.
    Containing { bus: usize },
}

/// Scheduled transfers at the AC terminals.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Hvdc {
    #[default]
    Inject,
    Ignore,
}

/// Preparation options for a study copy of a balanced network.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct Prepare {
    pub merge: MergeRule,
    pub island: IslandChoice,
    pub hvdc: Hvdc,
    /// Apply correction tables at the stored tap and phase settings.
    pub impedance_correction: bool,
    /// Estimate missing reactive outputs of projected voltage regulators
    /// from the stored bus mismatch, within their reactive limits.
    pub stated_outputs: bool,
    /// Repair inverted bands on active voltage-regulating shunts.
    pub repair_switched_shunts: bool,
}

impl Default for Prepare {
    fn default() -> Self {
        Self::new(MergeRule::None, IslandChoice::Reference, Hvdc::Inject)
    }
}

impl Prepare {
    pub fn new(merge: MergeRule, island: IslandChoice, hvdc: Hvdc) -> Self {
        Self {
            merge,
            island,
            hvdc,
            impedance_correction: true,
            stated_outputs: false,
            repair_switched_shunts: false,
        }
    }

    /// Use the stated tie threshold, retain the largest island, estimate
    /// device outputs and repair inverted voltage bands.
    pub fn planning() -> Self {
        Self {
            merge: MergeRule::Psse,
            island: IslandChoice::Largest,
            stated_outputs: true,
            repair_switched_shunts: true,
            ..Self::default()
        }
    }
}

/// Bus ids used by study results. Equipment statements always use the source.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum BusNumbering {
    #[default]
    Source,
    Survivor,
    /// A saved report did not record the bus numbering convention.
    Unknown,
}

impl BusNumbering {
    pub(crate) fn missing() -> Self {
        Self::Unknown
    }
}

/// Aggregate changes in execution order. Powers are in MW and MVAr for
/// both physical and normalized inputs.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct PrepareReport {
    #[serde(default = "BusNumbering::missing")]
    pub bus_numbering: BusNumbering,
    /// Zero when correction is disabled.
    pub impedance_corrected: usize,
    pub repaired_shunts: Vec<ShuntRepair>,
    /// Projected devices and bridge reactive demand before island selection.
    pub svcs: usize,
    pub lcc_lines: usize,
    pub lcc_mvar: f64,
    pub merge_rule: Option<String>,
    pub merged_groups: usize,
    pub merged_buses: usize,
    pub merged_branches: usize,
    pub shorted_branches: usize,
    pub merged_switches: usize,
    /// Fixed shunts created by the merge, before island selection.
    pub charging_shunts: usize,
    pub charging_mvar: f64,
    /// Energized island sizes in PowerIO order, largest first.
    pub islands: Vec<usize>,
    /// Zero-based index into `islands`.
    pub island: usize,
    pub stated_references: usize,
    pub reference_bus: usize,
    /// Total rows, including isolated buses retained in the copy.
    pub buses: usize,
    /// Energized buses excluded from the study. Power totals also count
    /// active loads and physical generators on initially isolated buses.
    pub trimmed_buses: usize,
    pub trimmed_load_mw: f64,
    pub trimmed_generation_mw: f64,
    pub hvdc_inside: usize,
    pub hvdc_boundary: usize,
    /// Net injection into this island, positive for an import.
    pub hvdc_boundary_mw: f64,
    pub switch_branches: usize,
    pub partial_transformers: usize,
    pub series_midpoints: usize,
    pub winding2_referred: usize,
    pub zero_impedance_lines: usize,
    pub stated_devices: usize,
    /// Sum of absolute estimated reactive outputs.
    pub stated_mvar: f64,
    /// Stored-state balancing injections applied in the AC study.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub closure: Option<super::ac::Closure>,
    pub notes: Vec<String>,
}

/// A source row's position in the study or the reason it cannot be operated.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Placed {
    Row(usize),
    Gone(String),
}

const OUTSIDE: &str = "outside_island: outside the selected AC island";

/// Bind source equipment before following these maps. Only changed tables
/// need a row map. The source network shares immutable tables with the caller.
#[derive(Clone, Debug)]
pub struct Origin {
    pub(crate) source: BalancedNetwork,
    rows: HashMap<&'static str, Vec<Placed>>,
    survivors: BTreeMap<BusId, BusId>,
    charging_shunts: Vec<usize>,
}

fn table_len(net: &BalancedNetwork, component: &str) -> usize {
    match component {
        "bus" => net.buses().len(),
        "branch" => net.branches().len(),
        "switch" => net.switches().len(),
        "generator" => net.generators().len(),
        "load" => net.loads().len(),
        "shunt" => net.shunts().len(),
        "transformer_3w" => net.transformers_3w().len(),
        "storage" => net.storage().len(),
        "hvdc" => net.hvdc().len(),
        "static_var_compensator" => net.static_var_compensators().len(),
        _ => 0,
    }
}

pub(crate) fn original(net: &BalancedNetwork, component: &str, row: usize) -> Placed {
    if row < table_len(net, component) {
        Placed::Row(row)
    } else {
        Placed::Gone(format!("{component} row {row} is absent from the source"))
    }
}

impl Origin {
    fn new(source: &BalancedNetwork) -> Self {
        Self {
            source: source.clone(),
            rows: HashMap::new(),
            survivors: BTreeMap::new(),
            charging_shunts: Vec::new(),
        }
    }

    /// Follow a zero-based source row using the component name from PowerIO.
    pub fn place(&self, component: &str, row: usize) -> Placed {
        self.rows
            .get(component)
            .and_then(|rows| rows.get(row))
            .cloned()
            .unwrap_or_else(|| original(&self.source, component, row))
    }

    /// The surviving id of an original bus, before island selection.
    pub fn carrier(&self, id: usize) -> usize {
        self.survivors.get(&BusId(id)).map_or(id, |b| b.0)
    }

    /// Zero-based prepared rows of the retained line charging shunts.
    pub fn charging_shunts(&self) -> &[usize] {
        &self.charging_shunts
    }

    // A row dropped by an earlier operation keeps its original reason.
    fn remap(&mut self, component: &'static str, mut next: impl FnMut(usize) -> Placed) {
        let rows = self.rows.entry(component).or_insert_with(|| {
            (0..table_len(&self.source, component))
                .map(Placed::Row)
                .collect()
        });
        for p in rows {
            if let Placed::Row(i) = p {
                *p = next(*i);
            }
        }
    }

    fn merge(&mut self, m: &BusMerge) {
        self.survivors.clone_from(&m.merged_buses);
        self.charging_shunts.clone_from(&m.charging_shunts);
        for (name, rows) in [("branch", &m.branch_rows), ("switch", &m.switch_rows)] {
            self.remap(name, |i| match rows[i] {
                Some(row) => Placed::Row(row),
                None => Placed::Gone(format!("merged: {name} row {i} was contracted or shorted")),
            });
        }
        let buses: HashMap<_, _> = m
            .network
            .buses()
            .iter()
            .enumerate()
            .map(|(row, b)| (b.id, row))
            .collect();
        self.remap("bus", |i| {
            let id = m.source.buses()[i].id;
            match buses.get(&id) {
                Some(&row) => Placed::Row(row),
                None => Placed::Gone(format!(
                    "merged: bus {id} merged into bus {}",
                    m.survivor(id)
                )),
            }
        });
    }

    // In a row-preserving preparation, an outage on a different island
    // must still report that it could not operate there.
    fn exclude(&mut self, net: &BalancedNetwork, outside: &BTreeSet<BusId>) {
        let keep = |id: BusId| !outside.contains(&id);
        let placed = |i: usize, present: bool| {
            if present {
                Placed::Row(i)
            } else {
                Placed::Gone(OUTSIDE.into())
            }
        };
        self.remap("bus", |i| placed(i, keep(net.buses()[i].id)));
        self.remap("branch", |i| {
            let b = &net.branches()[i];
            placed(i, keep(b.from) && keep(b.to))
        });
        self.remap("switch", |i| {
            let s = &net.switches()[i];
            placed(i, keep(s.from) && keep(s.to))
        });
        self.remap("transformer_3w", |i| {
            let t = &net.transformers_3w()[i];
            placed(
                i,
                t.windings
                    .iter()
                    .zip(t.winding_in_service())
                    .any(|(w, live)| (live || !t.in_service) && keep(w.bus)),
            )
        });
        self.remap("generator", |i| placed(i, keep(net.generators()[i].bus)));
        self.remap("load", |i| placed(i, keep(net.loads()[i].bus)));
        self.remap("shunt", |i| placed(i, keep(net.shunts()[i].bus)));
        self.remap("storage", |i| placed(i, keep(net.storage()[i].bus)));
        self.remap("static_var_compensator", |i| {
            placed(i, keep(net.static_var_compensators()[i].bus))
        });
        self.remap("hvdc", |i| {
            let h = &net.hvdc()[i];
            placed(i, keep(h.from) && keep(h.to))
        });
        self.charging_shunts.retain(|&i| keep(net.shunts()[i].bus));
    }

    fn cut(&mut self, out: &powerio_tx::BusSubset) {
        for (name, rows) in [
            ("bus", &out.bus_rows),
            ("branch", &out.branch_rows),
            ("switch", &out.switch_rows),
            ("transformer_3w", &out.transformer_3w_rows),
            ("generator", &out.generator_rows),
            ("load", &out.load_rows),
            ("shunt", &out.shunt_rows),
            ("storage", &out.storage_rows),
            ("static_var_compensator", &out.static_var_compensator_rows),
            ("hvdc", &out.hvdc_rows),
        ] {
            self.remap(name, |i| match rows[i] {
                Some(row) => Placed::Row(row),
                None => Placed::Gone(OUTSIDE.into()),
            });
        }
        self.charging_shunts = self
            .charging_shunts
            .iter()
            .filter_map(|&i| out.shunt_rows[i])
            .collect();
    }
}

/// The study network and its immutable source. Read-only access prevents
/// later edits from invalidating row maps or bypassing the export guard.
#[derive(Clone, Debug)]
pub struct Prepared {
    pub(crate) network: BalancedNetwork,
    pub(crate) origin: Option<Origin>,
    pub(crate) report: PrepareReport,
    pub(crate) switch_rows: Vec<Option<usize>>,
    terminals: HashMap<usize, [Option<usize>; 2]>,
}

impl Prepared {
    /// The original network for equipment resolution.
    pub fn source(&self) -> &BalancedNetwork {
        self.origin.as_ref().map_or(&self.network, |o| &o.source)
    }

    /// The prepared physical rows, before any three-winding star expansion.
    pub fn network(&self) -> &BalancedNetwork {
        &self.network
    }

    pub fn report(&self) -> &PrepareReport {
        &self.report
    }

    /// The source maps exist only if preparation changed the network.
    pub fn origin(&self) -> Option<&Origin> {
        self.origin.as_ref()
    }

    /// Look up a named equipment table and its zero-based source row.
    pub fn place(&self, component: &str, row: usize) -> Placed {
        self.origin.as_ref().map_or_else(
            || original(&self.network, component, row),
            |o| o.place(component, row),
        )
    }

    /// Branch representing a source switch, when individually operable.
    pub fn switch_branch(&self, row: usize) -> Option<usize> {
        let Placed::Row(i) = self.place("switch", row) else {
            return None;
        };
        self.switch_rows.get(i).copied().flatten()
    }

    /// Active projected generator rows in source HVDC terminal order.
    pub fn hvdc_terminals(&self, row: usize) -> [Option<usize>; 2] {
        self.terminals.get(&row).copied().unwrap_or([None; 2])
    }

    /// Return the input only if no conversion, cut or other rewrite occurred.
    /// For transformed studies, write the retained original PowerIO module.
    pub fn for_export(&self) -> Result<&BalancedNetwork> {
        if self.origin.is_some() {
            return Err(unsupported(
                "export the original PowerIO module after a study rewrite",
            ));
        }
        Ok(&self.network)
    }
}

fn scale(net: &BalancedNetwork) -> f64 {
    net.base_mva() / net.per_unit_base()
}

fn merge(
    net: &mut BalancedNetwork,
    rule: MergeRule,
    origin: &mut Origin,
    report: &mut PrepareReport,
) -> Result<()> {
    let Some(rule) = rule.rule(net)? else {
        return Ok(());
    };
    let m = net.merge_buses(&rule).map_err(invalid)?;
    report.notes.extend(
        m.diagnostics
            .iter()
            .map(|d| format!("{} {}", d.code(), d.message())),
    );
    if m.is_identity() {
        return Ok(());
    }
    // PowerIO remaps attached equipment in place. Its equivalent shunts
    // follow the original shunts. Only branch and switch rows can disappear.
    if m.network.generators().len() != net.generators().len()
        || m.network.loads().len() != net.loads().len()
        || m.network.transformers_3w().len() != net.transformers_3w().len()
        || m.network.hvdc().len() != net.hvdc().len()
        || m.network.storage().len() != net.storage().len()
        || m.network.static_var_compensators().len() != net.static_var_compensators().len()
        || !m
            .charging_shunts
            .iter()
            .copied()
            .eq(net.shunts().len()..m.network.shunts().len())
        || m.network.shunts().len() < net.shunts().len()
    {
        return Err(invalid(
            "the bus merge changed an attached equipment table without a row map",
        ));
    }
    report.merge_rule = Some(rule.to_string());
    report.merged_groups = m.groups.len();
    report.merged_buses = m.merged_buses.len();
    if report.merged_buses > 0 {
        report.bus_numbering = BusNumbering::Survivor;
    }
    report.shorted_branches = m
        .removed_branches
        .iter()
        .filter(|b| b.reason == powerio_tx::RemovalReason::Shorted)
        .count();
    report.merged_branches = m.removed_branches.len() - report.shorted_branches;
    report.merged_switches = m.removed_switches.len();
    report.charging_shunts = m.charging_shunts.len();
    report.charging_mvar = m
        .charging_shunts
        .iter()
        .map(|&i| m.network.shunts()[i].b * scale(net))
        .sum();
    origin.merge(&m);
    *net = m.network;
    Ok(())
}

fn select(
    net: &BalancedNetwork,
    choice: IslandChoice,
    origin: &Origin,
    report: &mut PrepareReport,
) -> Result<BTreeSet<BusId>> {
    let p = net.calc_islands();
    report.islands = p.islands.iter().map(|i| i.buses.len()).collect();
    let index = match choice {
        IslandChoice::Whole if p.islands.len() != 1 => {
            return Err(invalid(
                "whole-network preparation requires one energized AC island",
            ))
        }
        IslandChoice::Whole | IslandChoice::Largest => (!p.islands.is_empty()).then_some(0),
        IslandChoice::Containing { bus } => p.island_of(BusId(origin.carrier(bus))),
        IslandChoice::Reference => origin
            .source
            .buses()
            .iter()
            .filter(|b| b.kind == BusType::Ref)
            .filter_map(|b| p.island_of(BusId(origin.carrier(b.id.0))))
            .enumerate()
            .max_by_key(|(order, i)| (p.islands[*i].buses.len(), std::cmp::Reverse(*order)))
            .map(|(_, i)| i),
    }
    .ok_or_else(|| {
        invalid(match choice {
            IslandChoice::Containing { bus } => format!("bus {bus} is in no energized island"),
            IslandChoice::Reference => "no energized bus is a stated reference".into(),
            _ => "the network has no energized bus".into(),
        })
    })?;
    let island = &p.islands[index];
    report.island = index;
    report.stated_references = island.references.len();
    Ok(island.buses.iter().copied().collect())
}

fn account_removed(net: &BalancedNetwork, removed: &BTreeSet<BusId>, report: &mut PrepareReport) {
    report.trimmed_buses += net
        .buses()
        .iter()
        .filter(|b| b.kind != BusType::Isolated && removed.contains(&b.id))
        .count();
    report.trimmed_load_mw += scale(net)
        * net
            .loads()
            .iter()
            .filter(|l| l.in_service && removed.contains(&l.bus))
            .map(|l| l.p)
            .sum::<f64>();
    report.trimmed_generation_mw += scale(net)
        * net
            .generators()
            .iter()
            .filter(|g| g.in_service && removed.contains(&g.bus) && !devices::is_synthetic(g))
            .map(|g| g.pg)
            .sum::<f64>();
}

fn assign_reference(
    net: &mut BalancedNetwork,
    stated: bool,
    report: &mut PrepareReport,
) -> Result<()> {
    if !stated {
        // A scheduled terminal cannot serve as the balancing machine.
        let projected: Vec<_> = net
            .generators()
            .iter()
            .enumerate()
            .filter(|(_, g)| g.in_service && devices::is_synthetic(g))
            .map(|(i, _)| i)
            .collect();
        for &i in &projected {
            net.generators_mut()[i].in_service = false;
        }
        let assigned = net.assign_island_references(IslandReferencePolicy::PerIsland);
        if !assigned.de_energized_islands.is_empty() {
            return Err(invalid(
                "the selected island has no in-service generator to hold its reference",
            ));
        }
        let mut regulating = BTreeSet::new();
        for i in projected {
            let g = &mut net.generators_mut()[i];
            g.in_service = true;
            if g.voltage_regulation_on {
                regulating.insert(g.bus);
            }
        }
        report.notes.extend(
            assigned
                .diagnostics
                .iter()
                .map(|d| format!("{} {}", d.code(), d.message())),
        );
        // Demoting a reference without a balancing generator leaves it PQ.
        // Restore voltage regulation when a compensator or converter returns.
        if !regulating.is_empty() {
            for bus in net.buses_mut() {
                if bus.kind == BusType::Pq && regulating.contains(&bus.id) {
                    bus.kind = BusType::Pv;
                    report.notes.push(format!(
                        "Restored voltage control at bus {} after reference assignment",
                        bus.id
                    ));
                }
            }
        }
    }
    let mut refs = net.buses().iter().filter(|b| b.kind == BusType::Ref);
    let reference = refs
        .next()
        .ok_or_else(|| invalid("the selected island has no reference bus"))?
        .id;
    if refs.next().is_some() {
        return Err(invalid(
            "the selected island requires exactly one reference bus",
        ));
    }
    if !net
        .generators()
        .iter()
        .any(|g| g.in_service && g.bus == reference && !devices::is_synthetic(g))
    {
        return Err(invalid(format!(
            "reference bus {reference} has no balancing generator"
        )));
    }
    report.reference_bus = reference.0;
    Ok(())
}

fn stated_outputs(
    net: &mut BalancedNetwork,
    estimate: bool,
    report: &mut PrepareReport,
) -> Result<()> {
    // Validate the numerical equivalent even when the study does not request
    // a mismatch. Physical positions and correction tables stay in net.
    let analysis = equipment::analysis_network(net)?;
    let regulating = |g: &powerio::Generator| {
        g.in_service && g.voltage_regulation_on && devices::is_synthetic(g)
    };
    if !estimate || !net.generators().iter().any(regulating) {
        return Ok(());
    }
    let mismatch = powerio_matrix::calc_stated_state_mismatch(&analysis, &Default::default())
        .map_err(invalid)?;
    // Positive mismatch is additional injection required at the bus. Share
    // it in source order, respecting each regulator's remaining capability.
    let base = scale(net);
    let mut residual: BTreeMap<_, _> = mismatch.buses.iter().map(|b| (b.bus, b.q_mvar)).collect();
    let mut regulated = BTreeSet::new();
    for g in net.generators_mut().iter_mut().filter(|g| regulating(g)) {
        let q = residual
            .get_mut(&g.bus)
            .ok_or_else(|| invalid(format!("missing voltage regulator bus {}", g.bus)))?;
        if !q.is_finite() || g.qmin.is_nan() || g.qmax.is_nan() || g.qmin > g.qmax {
            return Err(invalid(format!(
                "unusable reactive balance at bus {}",
                g.bus
            )));
        }
        let next = (g.qg + *q / base).clamp(g.qmin, g.qmax);
        *q -= (next - g.qg) * base;
        g.qg = next;
        report.stated_devices += 1;
        report.stated_mvar += next.abs() * base;
        regulated.insert(g.bus);
    }
    for id in regulated {
        let q = residual[&id];
        if q.abs() > 1e-8 {
            report.notes.push(format!(
                "Regulators at bus {id} reached their limits with {q} MVAr of mismatch remaining"
            ));
        }
    }
    Ok(())
}

/// Prepare one AC island from a PowerIO network. Resolve statements on
/// [`Prepared::source`] and follow [`Prepared::place`] into the study rows.
/// Keep the originating PowerIO module for its diagnostics and for export.
pub fn prepare(source: &BalancedNetwork, options: &Prepare) -> Result<Prepared> {
    source
        .require_no_ac_dc_equivalent()
        .map_err(|e| unsupported(e.to_string()))?;
    source.check_base_mva().map_err(invalid)?;
    source.validate().map_err(invalid)?;
    if source.generators().iter().any(devices::is_synthetic) {
        return Err(invalid(
            "prepare from the original network before projecting devices",
        ));
    }
    equipment::check_switch_ids(source)?;
    // A shorted transformer may contribute an equivalent shunt to the merge.
    // Correct its impedance first, before computing that equivalent.
    let (corrected, impedance_corrected) =
        impedance::prepare(source, options.impedance_correction)?;
    let mut net = corrected.into_owned();
    let mut origin = Origin::new(source);
    let mut report = PrepareReport {
        impedance_corrected,
        ..Default::default()
    };
    if options.repair_switched_shunts {
        report.repaired_shunts = equipment::repair_switched_shunts(&mut net);
    }
    let mut built = devices::ProjectionReport::default();
    if net.hvdc().iter().any(|h| h.in_service)
        || net.static_var_compensators().iter().any(|s| s.in_service)
    {
        built = devices::build(&mut net, options.hvdc == Hvdc::Inject).map_err(invalid)?;
        report.svcs = built.svcs;
        report.lcc_lines = built.lcc_lines;
        report.lcc_mvar = built.lcc_mvar;
        for row in &built.inactive_hvdc {
            let code = powerio_tx::diagnostics::codes::BUILD_HVDC_TERMINAL_INACTIVE.code;
            report.notes.push(format!(
                "{code} HVDC line row {row} injects nothing because an AC terminal was already inactive"
            ));
        }
        if built.ignored > 0 {
            report.notes.push(format!(
                "Omitted {} scheduled HVDC transfer(s) by request",
                built.ignored
            ));
        }
    }

    // De-energization leaves switch state intact in PowerIO. Open ties to
    // initially isolated buses before any contraction can join them.
    let isolated: BTreeSet<_> = net
        .buses()
        .iter()
        .filter(|b| b.kind == BusType::Isolated)
        .map(|b| b.id)
        .collect();
    if !isolated.is_empty() {
        account_removed(&net, &isolated, &mut report);
        net.de_energize_buses(&isolated);
        for s in net.switches_mut() {
            if isolated.contains(&s.from) || isolated.contains(&s.to) {
                s.closed = false;
            }
        }
    }
    merge(&mut net, options.merge, &mut origin, &mut report)?;
    let keep = select(&net, options.island, &origin, &mut report)?;
    let removed: BTreeSet<_> = net
        .buses()
        .iter()
        .map(|b| b.id)
        .filter(|b| !keep.contains(b))
        .collect();
    let mut terminals = HashMap::new();
    for (row, ends) in built.lines {
        let active = ends.map(|i| {
            let g = &net.generators()[i];
            (g.in_service && keep.contains(&g.bus)).then_some(i)
        });
        match active {
            [Some(_), Some(_)] => report.hvdc_inside += 1,
            [Some(i), None] | [None, Some(i)] => {
                report.hvdc_boundary += 1;
                report.hvdc_boundary_mw += net.generators()[i].pg * scale(&net);
            }
            _ => {}
        }
        terminals.insert(row, active);
    }
    let stated = matches!(
        options.island,
        IslandChoice::Reference | IslandChoice::Whole
    );
    let cut = !stated && !removed.is_empty();
    if !removed.is_empty() {
        account_removed(&net, &removed, &mut report);
        equipment::localize_controls(&mut net, &keep, &mut report.notes);
        let outside: BTreeSet<_> = removed.difference(&isolated).copied().collect();
        if !outside.is_empty() {
            origin.exclude(&net, &outside);
        }
        net.de_energize_buses(&removed);
        if cut {
            let subset = net.subset_buses(&keep);
            origin.cut(&subset);
            for row in terminals.values_mut().flatten() {
                *row = row.and_then(|i| subset.generator_rows[i]);
            }
            net = subset.network;
        }
    }

    assign_reference(&mut net, stated, &mut report)?;
    equipment::held_controls(&mut net, &mut report.notes);
    let switch_rows = equipment::switch_branches(&mut net, &mut report.notes)?;
    report.switch_branches = switch_rows.iter().flatten().count();
    report.buses = net.buses().len();
    for t in net.transformers_3w().iter().filter(|t| t.in_service) {
        if t.winding_in_service().into_iter().filter(|&v| v).count() == 2 {
            report.partial_transformers += 1;
            report.series_midpoints += usize::from(equipment::midpoint_pair(t).is_some());
        }
    }
    let threshold = equipment::threshold(&net);
    for b in net.branches() {
        report.winding2_referred += usize::from(equipment::referral_factor(b).is_some());
        report.zero_impedance_lines += usize::from(equipment::zero_line(b, threshold));
    }
    stated_outputs(&mut net, options.stated_outputs, &mut report)?;
    net.validate().map_err(invalid)?;
    let changed = cut
        || report.merge_rule.is_some()
        || net.buses() != source.buses()
        || net.generators() != source.generators()
        || net.loads() != source.loads()
        || net.shunts() != source.shunts()
        || net.switches() != source.switches()
        || net.branches() != source.branches()
        || net.transformers_3w() != source.transformers_3w()
        || net.hvdc() != source.hvdc()
        || net.storage() != source.storage()
        || net.static_var_compensators() != source.static_var_compensators();
    Ok(Prepared {
        network: net,
        origin: changed.then_some(origin),
        report,
        switch_rows,
        terminals,
    })
}

#[cfg(test)]
mod tests;
