//! Physical limits for a copy of one feeder. Keep the declarations with the
//! result even if the target writer can only represent a subset of them.
use std::collections::{BTreeMap, BTreeSet};

use powerio::{Diagnostic, MulticonductorNetwork};
use powerio_dist::{DistBus, DistTargetFormat};
use serde::{Deserialize, Serialize};

use super::{invalid, prune, warning, EngineError, ErrorCode, ExportOptions};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[cfg_attr(feature = "schema", schemars(rename = "DistExportVoltageLimits"))]
#[non_exhaustive]
pub struct VoltageLimits {
    /// Volts per phase, in bus phase order. Requires a neutral terminal.
    #[cfg_attr(feature = "schema", schemars(with = "Option<Vec<Option<f64>>>"))]
    pub vpn_min: Option<Vec<f64>>,
    #[cfg_attr(feature = "schema", schemars(with = "Option<Vec<Option<f64>>>"))]
    pub vpn_max: Option<Vec<f64>>,
    /// Volts per unordered phase pair, in BMOPF order.
    #[cfg_attr(feature = "schema", schemars(with = "Option<Vec<Option<f64>>>"))]
    pub vpp_min: Option<Vec<f64>>,
    #[cfg_attr(feature = "schema", schemars(with = "Option<Vec<Option<f64>>>"))]
    pub vpp_max: Option<Vec<f64>>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[cfg_attr(feature = "schema", schemars(rename = "DistExportLineLimits"))]
#[non_exhaustive]
pub struct LineLimits {
    /// Amperes per conductor, in line terminal order.
    #[cfg_attr(feature = "schema", schemars(with = "Option<Vec<Option<f64>>>"))]
    pub i_max: Option<Vec<f64>>,
    /// Volt-amperes per conductor.
    #[cfg_attr(feature = "schema", schemars(with = "Option<Vec<Option<f64>>>"))]
    pub s_max: Option<Vec<f64>>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[cfg_attr(feature = "schema", schemars(rename = "DistExportPlanningLimits"))]
#[non_exhaustive]
pub struct PlanningLimits {
    /// Only supplied fields are replaced. Use exact bus identifiers.
    pub buses: BTreeMap<String, VoltageLimits>,
    /// Only supplied fields are replaced. Use exact line names.
    pub lines: BTreeMap<String, LineLimits>,
    /// Sizing factor already used to select transformer nameplates. Recording
    /// this number never rescales winding bases or impedance percentages.
    pub transformer_rating_factor: Option<f64>,
}

#[derive(Clone, Debug, Default, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[cfg_attr(feature = "schema", schemars(rename = "DistExportProvenance"))]
#[non_exhaustive]
pub struct Provenance {
    pub name: Option<String>,
    /// Numeric terminals written as PMD MATHEMATICAL voltage pairs.
    pub pmd_pair_buses: Vec<String>,
    /// Effective declarations before conversion. A nonfinite native limit
    /// becomes null in JSON and never means a zero rating.
    pub planning: PlanningLimits,
    /// Code-level defaults, kept separate from explicit line declarations.
    pub linecodes: BTreeMap<String, LineLimits>,
    /// Winding bases in source order, volt-amperes. None means unknown.
    pub winding_s_rating_va: BTreeMap<String, Vec<Option<f64>>>,
    /// Bus and terminal names omitted from this copy.
    pub pruned_grounded: BTreeMap<String, BTreeSet<String>>,
}

fn replace(
    field: &mut Option<Vec<f64>>,
    values: &Option<Vec<f64>>,
    n: usize,
    id: &str,
    key: &str,
) -> Result<(), EngineError> {
    let Some(v) = values else { return Ok(()) };
    if n == 0 || v.len() != n || v.iter().any(|x| !x.is_finite() || *x < 0.) {
        return Err(invalid(format!(
            "{id}.{key} needs {n} finite nonnegative values and a compatible terminal map"
        )));
    }
    field.clone_from(values);
    Ok(())
}

fn ordered(min: &Option<Vec<f64>>, max: &Option<Vec<f64>>) -> bool {
    match (min, max) {
        (Some(lo), Some(hi)) => lo.len() == hi.len() && lo.iter().zip(hi).all(|(a, b)| a <= b),
        _ => true,
    }
}

impl VoltageLimits {
    fn apply(&self, b: &mut DistBus, roles: Option<&serde_json::Value>) -> Result<(), EngineError> {
        if *self == Self::default() {
            return Err(invalid(format!(
                "no voltage limits supplied for bus {}",
                b.id
            )));
        }
        let n = b.phase_indices(roles).len();
        if (self.vpn_min.is_some() || self.vpn_max.is_some()) && b.neutral_indices(roles).is_empty()
        {
            return Err(invalid(format!(
                "bus {} needs a neutral for phase-to-neutral limits",
                b.id
            )));
        }
        let pairs = n
            .checked_mul(n.saturating_sub(1))
            .ok_or_else(|| invalid("too many phase pairs"))?
            / 2;
        replace(&mut b.vpn_min, &self.vpn_min, n, &b.id, "vpn_min")?;
        replace(&mut b.vpn_max, &self.vpn_max, n, &b.id, "vpn_max")?;
        replace(&mut b.vpp_min, &self.vpp_min, pairs, &b.id, "vpp_min")?;
        replace(&mut b.vpp_max, &self.vpp_max, pairs, &b.id, "vpp_max")?;
        if !ordered(&b.vpn_min, &b.vpn_max) || !ordered(&b.vpp_min, &b.vpp_max) {
            return Err(invalid(format!(
                "inconsistent voltage interval on bus {}",
                b.id
            )));
        }
        Ok(())
    }
}

fn unknown(kind: &str, key: &str) -> EngineError {
    EngineError::new(
        ErrorCode::UnknownElement,
        format!("unknown {kind} {key:?} in planning limits"),
    )
}

impl PlanningLimits {
    fn apply(&self, net: &mut MulticonductorNetwork) -> Result<(), EngineError> {
        if let Some(factor) = self.transformer_rating_factor {
            if !factor.is_finite() || factor <= 0. || net.transformers().is_empty() {
                return Err(invalid(
                    "transformer_rating_factor needs a finite positive value and a transformer",
                ));
            }
        }
        if !self.buses.is_empty() {
            let roles = net.terminal_conventions().cloned();
            let mut missing: BTreeSet<_> = self.buses.keys().collect();
            for b in net.buses_mut() {
                if let Some(limits) = self.buses.get(&b.id) {
                    if !missing.remove(&b.id) {
                        return Err(invalid(format!("ambiguous bus {:?}", b.id)));
                    }
                    limits.apply(b, roles.as_ref())?;
                }
            }
            if let Some(id) = missing.first() {
                return Err(unknown("bus", id));
            }
        }
        if !self.lines.is_empty() {
            let mut missing: BTreeSet<_> = self.lines.keys().collect();
            for l in net.lines_mut() {
                if let Some(limits) = self.lines.get(&l.name) {
                    if !missing.remove(&l.name) {
                        return Err(invalid(format!("ambiguous line {:?}", l.name)));
                    }
                    let n = l.terminal_map_from.len();
                    if n != l.terminal_map_to.len() || *limits == LineLimits::default() {
                        return Err(invalid(format!(
                            "line {} needs matching terminal maps and at least one rating",
                            l.name
                        )));
                    }
                    replace(&mut l.i_max, &limits.i_max, n, &l.name, "i_max")?;
                    replace(&mut l.s_max, &limits.s_max, n, &l.name, "s_max")?;
                }
            }
            if let Some(id) = missing.first() {
                return Err(unknown("line", id));
            }
        }
        Ok(())
    }
}

/// A source equivalent created during import can have a terminal map but
/// no thermal limit. Surface its typed line name for an explicit declaration.
/// An OpenDSS normal operating current alone does not supply an emergency cap.
fn unrated_lines(net: &MulticonductorNetwork) -> Vec<&str> {
    let codes: BTreeMap<_, _> = net
        .line_codes()
        .iter()
        .map(|c| (c.name.to_ascii_lowercase(), c))
        .collect();
    let mut missing = vec![];
    for l in net.lines() {
        let code = codes.get(&l.linecode.to_ascii_lowercase());
        let amps = l
            .i_max
            .as_ref()
            .or_else(|| code.and_then(|c| c.i_max.as_ref()));
        let va = l
            .s_max
            .as_ref()
            .or_else(|| code.and_then(|c| c.s_max.as_ref()));
        let rated = |i| {
            [amps, va]
                .into_iter()
                .flatten()
                .any(|v| v.get(i).is_some_and(|x: &f64| x.is_finite() && *x >= 0.))
        };
        if !(0..l.terminal_map_from.len()).all(rated) {
            missing.push(l.name.as_str());
        }
    }
    missing.sort_unstable();
    missing
}

impl Provenance {
    fn collect(&mut self, net: &MulticonductorNetwork) {
        self.name = net.name().clone();
        for b in net.buses() {
            let limits = VoltageLimits {
                vpn_min: b.vpn_min.clone(),
                vpn_max: b.vpn_max.clone(),
                vpp_min: b.vpp_min.clone(),
                vpp_max: b.vpp_max.clone(),
            };
            if limits != VoltageLimits::default() {
                self.planning.buses.insert(b.id.clone(), limits);
            }
        }
        for l in net.lines() {
            if l.i_max.is_some() || l.s_max.is_some() {
                self.planning.lines.insert(
                    l.name.clone(),
                    LineLimits {
                        i_max: l.i_max.clone(),
                        s_max: l.s_max.clone(),
                    },
                );
            }
        }
        for c in net.line_codes() {
            if c.i_max.is_some() || c.s_max.is_some() {
                self.linecodes.insert(
                    c.name.clone(),
                    LineLimits {
                        i_max: c.i_max.clone(),
                        s_max: c.s_max.clone(),
                    },
                );
            }
        }
        for t in net.transformers() {
            let ratings = t
                .windings
                .iter()
                .map(|w| (w.s_rating.is_finite() && w.s_rating > 0.).then_some(w.s_rating))
                .collect();
            self.winding_s_rating_va.insert(t.name.clone(), ratings);
        }
    }

    pub(super) fn cautions(
        &self,
        net: &MulticonductorNetwork,
        target: DistTargetFormat,
        diagnostics: &mut Vec<Diagnostic>,
    ) -> Result<(), EngineError> {
        let missing = unrated_lines(net);
        if !missing.is_empty() {
            let mut note = warning(
                "UNRATED_LINES",
                format!("{} lines lack a finite i_max or s_max on at least one conductor. Check source equivalents and declare known limits in planning.lines.", missing.len()),
            )?;
            note.insert_detail("lines", serde_json::json!(missing))
                .map_err(invalid)?;
            diagnostics.push(note);
        }
        if !self.pmd_pair_buses.is_empty() {
            diagnostics.push(warning(
                "PMD_RETAINED_PAIRS",
                "PMD MATHEMATICAL carries voltage pairs for the buses in provenance.pmd_pair_buses. PowerIO reopens them as metadata. Check that the receiving solver enforces them.",
            )?);
        }
        if self.pmd_pair_buses.len() < self.planning.buses.len()
            && matches!(
                target,
                DistTargetFormat::PmdJson | DistTargetFormat::PmdMathJson
            )
        {
            diagnostics.push(warning(
                "PMD_VOLTAGE_LIMITS",
                "Some phase-to-neutral or phase-to-phase bounds are absent from PMD. Read provenance.planning.buses for all declared limits in volts.",
            )?);
        }
        if target == DistTargetFormat::PmdMathJson
            && (!net.transformers().is_empty()
                || !net.switches().is_empty()
                || !net.sources().is_empty())
        {
            diagnostics.push(warning(
                "PMD_INTERNAL_RATINGS",
                "PMD MATHEMATICAL may add unrated branches for transformer leakage, switch impedance or source equivalents. Check the converted limits before optimizing.",
            )?);
        }
        Ok(())
    }
}

pub(super) fn prepare(
    net: &MulticonductorNetwork,
    editable: bool,
    target: DistTargetFormat,
    options: &ExportOptions,
) -> Result<(MulticonductorNetwork, Provenance), EngineError> {
    let mut output = net.clone();
    let p = &options.planning;
    if !editable && (!p.lines.is_empty() || !p.buses.is_empty()) {
        return Err(invalid(
            "apply planning limits to the network before creating a calculation or result",
        ));
    }
    p.apply(&mut output)?;
    let mut provenance = Provenance::default();
    provenance.planning.transformer_rating_factor = p.transformer_rating_factor;
    if editable && options.prune_grounded {
        provenance.pruned_grounded = prune::unused(&output);
        if !provenance.pruned_grounded.is_empty() {
            for bus in output.buses_mut() {
                if let Some(removed) = provenance.pruned_grounded.get(&bus.id) {
                    bus.terminals.retain(|t| !removed.contains(t));
                    bus.grounded.retain(|t| !removed.contains(t));
                }
            }
        }
    }
    provenance.collect(&output);
    if editable && target == DistTargetFormat::PmdMathJson {
        super::pairs::retain(&mut output, p, &mut provenance)?;
    }
    Ok((output, provenance))
}
