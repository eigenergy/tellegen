//! Branch equivalents for individual switch openings and partial transformers.
//! Keep the physical rows for equipment binding and use the equivalents only
//! for numerical analysis.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

use powerio::{BalancedNetwork, Branch, BusId, BusType, MagnetizingConnection, Transformer3W};

use super::error::{invalid, unsupported, Result};
use super::impedance;

const SWITCH: &str = "tellegen:switch:";

/// The switch rows remain in place, open, with a new branch per closed tie.
#[derive(Debug)]
pub struct SwitchProjection {
    pub network: BalancedNetwork,
    /// Switch row to equivalent branch row. Open switches, self-loops and
    /// switches on already isolated buses have no branch.
    pub switch_rows: Vec<Option<usize>>,
    /// Approximations made in this projection.
    pub notes: Vec<String>,
}

/// Project closed switches on a copy for studies that need to open individual
/// switches. Merging the endpoints would eliminate these branch variables.
pub fn project_switches(source: &BalancedNetwork) -> Result<SwitchProjection> {
    source.check_base_mva().map_err(invalid)?;
    source.validate().map_err(invalid)?;
    let mut network = source.clone();
    let mut notes = Vec::new();
    let switch_rows = switch_branches(&mut network, &mut notes)?;
    Ok(SwitchProjection {
        network,
        switch_rows,
        notes,
    })
}

pub(crate) fn check_switch_ids(net: &BalancedNetwork) -> Result<()> {
    if let Some(row) = net
        .branches()
        .iter()
        .position(|b| b.uid.as_deref().is_some_and(|id| id.starts_with(SWITCH)))
    {
        return Err(invalid(format!(
            "branch row {row} uses a reserved switch identity"
        )));
    }
    Ok(())
}

/// Preserve the PowerIO distinction between a zero bound and an unbounded
/// rating. Reject finite limits lost to underflow or overflow in conversion.
pub(crate) fn scaled_rating(value: f64, base: f64) -> Option<f64> {
    if value == f64::INFINITY {
        return Some(value);
    }
    let rating = value / base;
    (value >= 0. && rating.is_finite() && (value == 0. || rating > 0.)).then_some(rating)
}

pub(crate) fn switch_branches(
    net: &mut BalancedNetwork,
    notes: &mut Vec<String>,
) -> Result<Vec<Option<usize>>> {
    check_switch_ids(net)?;
    let mut rows = vec![None; net.switches().len()];
    if !net.switches().iter().any(|s| s.closed) {
        return Ok(rows);
    }
    let isolated: HashSet<_> = net
        .buses()
        .iter()
        .filter(|b| b.kind == BusType::Isolated)
        .map(|b| b.id)
        .collect();
    let mut branches = Vec::new();
    let mut approximated = 0;
    let mva_per_unit = net.base_mva() / net.per_unit_base();
    for (row, switch) in net.switches().iter().enumerate() {
        if !switch.closed || isolated.contains(&switch.from) || isolated.contains(&switch.to) {
            continue;
        }
        if switch.from == switch.to {
            notes.push(format!(
                "Closed switch row {row} joins bus {} to itself and carries no branch flow",
                switch.from
            ));
            continue;
        }
        let retained = |key: &str| -> Result<Option<f64>> {
            switch
                .extras
                .get(key)
                .map(|value| {
                    value
                        .as_f64()
                        .filter(|v| v.is_finite())
                        .ok_or_else(|| invalid(format!("switch row {row} has invalid {key}")))
                })
                .transpose()
        };
        let x = retained("psse_xpu")?
            .filter(|&x| x != 0.0)
            .unwrap_or_else(|| {
                approximated += 1;
                powerio_tx::PSSE_DEFAULT_ZERO_IMPEDANCE_THRESHOLD
            });
        let mut b = Branch::new(switch.from, switch.to, 0.0, x);
        b.uid = Some(format!("{SWITCH}{row}"));
        // PowerIO normalizes the typed rating. Retained emergency ratings
        // remain in MVA, and the series reactance is always in per unit.
        b.rate_a = switch.thermal_rating.unwrap_or(f64::INFINITY);
        let rating = |key| -> Result<f64> {
            match retained(key)? {
                Some(v) if v < 0.0 => Err(invalid(format!("switch row {row} has negative {key}"))),
                Some(v) if v > 0.0 => scaled_rating(v, mva_per_unit).ok_or_else(|| {
                    invalid(format!(
                        "switch row {row} {key} exceeds the representable range"
                    ))
                }),
                _ => Ok(f64::INFINITY),
            }
        };
        b.rate_b = rating("psse_rate2")?;
        b.rate_c = rating("psse_rate3")?;
        if let Some(limit) = switch.current_rating {
            if !limit.is_finite() || limit < 0.0 {
                return Err(invalid(format!(
                    "switch row {row} has an invalid current rating"
                )));
            }
            b.current_ratings = Some(powerio::BranchCurrentRatings::new(limit, 0.0, 0.0));
        }
        if net.is_normalized() {
            b.angmin = b.angmin.to_radians();
            b.angmax = b.angmax.to_radians();
        }
        rows[row] = Some(net.branches().len() + branches.len());
        branches.push(b);
    }
    if approximated > 0 {
        notes.push(format!(
            "{approximated} ideal switch(es) use {} pu reactance for individual openings",
            powerio_tx::PSSE_DEFAULT_ZERO_IMPEDANCE_THRESHOLD
        ));
    }
    for s in net.switches_mut() {
        s.closed = false;
    }
    net.branches_mut().extend(branches);
    net.validate().map_err(invalid)?;
    Ok(rows)
}

fn grounded(t: &Transformer3W) -> bool {
    t.magnetizing_connection == MagnetizingConnection::StarPoint
        && (t.mag_g != 0.0 || t.mag_b != 0.0)
}

/// The active pair is indexed in PowerIO's Z12, Z23, Z31 order. A zero
/// star leg can result from cancellation to a few ulps in the pair split.
pub(crate) fn midpoint_pair(t: &Transformer3W) -> Option<usize> {
    if !t.in_service {
        return None;
    }
    let active = t.winding_in_service();
    let pair = match active {
        [true, true, false] => 0,
        [false, true, true] => 1,
        [true, false, true] => 2,
        _ => return None,
    };
    // A vanishing total impedance is singular even if the individual
    // legs are finite and have opposite signs.
    if !grounded(t) && t.z[pair].r == 0.0 && t.z[pair].x == 0.0 {
        return Some(pair);
    }
    // Pairwise interpolation can move a finite leg through zero during
    // a control step. Use the midpoint at every setting of that pair.
    if impedance::pairwise(t)
        && t.extras.contains_key("impedance_correction_nominal")
        && !grounded(t)
    {
        return Some(pair);
    }
    let scale = t.z.iter().map(|z| z.r.hypot(z.x)).fold(0.0, f64::max);
    t.calc_star_impedances()
        .into_iter()
        .zip(active)
        .any(|((r, x), live)| live && r.hypot(x) <= 8.0 * f64::EPSILON * scale)
        .then_some(pair)
}

/// With only two live windings and no grounded star admittance, only the
/// sum of the two star impedances affects terminal currents. Put a virtual
/// node halfway along that impedance to keep both winding controls and
/// ratings, even when one physical leg is ideal. The node voltage is the
/// mean of the two voltages referred through their complex taps.
/// For a tap change, apply corrections on the physical transformer and
/// rebuild this view. The midpoint is only valid at the current setting.
pub fn analysis_network(source: &BalancedNetwork) -> Result<Cow<'_, BalancedNetwork>> {
    let mut net = Cow::Borrowed(source);
    let buses = std::cell::OnceCell::new();
    for (row, t) in source.transformers_3w().iter().enumerate() {
        let Some(pair) = midpoint_pair(t) else {
            continue;
        };
        let z = t.z[pair];
        if grounded(t)
            || powerio_tx::network::calc_series_admittance_of(z.r / 2., z.x / 2., row)
                .map_err(invalid)?
                .is_none()
        {
            return Err(unsupported(format!(
                "three-winding transformer row {row} has no finite ungrounded series equivalent"
            )));
        }
        let by_id = buses.get_or_init(|| {
            source
                .buses()
                .iter()
                .map(|b| (b.id, b))
                .collect::<HashMap<BusId, _>>()
        });
        let radians = |a: f64| {
            if source.is_normalized() {
                a
            } else {
                a.to_radians()
            }
        };
        let mut v = (0.0, 0.0);
        for pos in [pair, (pair + 1) % 3] {
            let w = &t.windings[pos];
            let b = by_id
                .get(&w.bus)
                .ok_or_else(|| invalid(format!("missing winding bus {}", w.bus)))?;
            if !w.tap.is_finite()
                || w.tap <= 0.0
                || !w.shift.is_finite()
                || !b.va.is_finite()
                || !b.vm.is_finite()
            {
                return Err(invalid(format!(
                    "three-winding transformer row {row} has an invalid winding setting or bus voltage"
                )));
            }
            let (s, c) = radians(b.va - w.shift).sin_cos();
            v.0 += b.vm * c / (2.0 * w.tap);
            v.1 += b.vm * s / (2.0 * w.tap);
        }
        let vm = v.0.hypot(v.1);
        if !vm.is_finite() {
            return Err(invalid(format!(
                "transformer row {row} has a nonfinite midpoint voltage"
            )));
        }
        let t = &mut net.to_mut().transformers_3w_mut()[row];
        t.star_vm = vm;
        let angle = v.1.atan2(v.0);
        t.star_va = if source.is_normalized() {
            angle
        } else {
            angle.to_degrees()
        };
        for (k, leg) in t.z.iter_mut().enumerate() {
            if k != pair {
                leg.r = z.r / 2.0;
                leg.x = z.x / 2.0;
            }
        }
        // This equivalent is valid only at the present tap settings.
        // Keep the original tables and nominal values on the physical rows.
        impedance::clear_cache(&mut t.extras);
        for k in 0..3 {
            t.set_winding_impedance_correction(k, None);
            t.extras.remove(&format!("psse_tab{}", k + 1));
        }
    }
    Ok(net)
}

/// A single adjustment to an invalid switched-shunt voltage band, in per unit.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[non_exhaustive]
pub struct ShuntRepair {
    /// Original row and bus, before any merge or island selection.
    pub row: usize,
    pub bus: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// The changed bound, `vlow` or `vhigh`.
    pub field: String,
    pub was: f64,
    pub now: f64,
}

/// A study copy with unsupported automatic controls held at their initial settings.
#[derive(Debug)]
pub struct ControlProjection {
    pub network: BalancedNetwork,
    pub repaired_shunts: Vec<ShuntRepair>,
    pub notes: Vec<String>,
}

/// Hold reactive-flow taps and shunts that supervise other devices.
/// If requested, repair inverted voltage bands around the remote or local
/// stored voltage. Leave fixed equipment and its initial injections intact.
pub fn supervise(source: &BalancedNetwork, repair: bool) -> ControlProjection {
    let mut network = source.clone();
    let repaired_shunts = if repair {
        repair_switched_shunts(&mut network)
    } else {
        Vec::new()
    };
    let mut notes = Vec::new();
    held_controls(&mut network, &mut notes);
    ControlProjection {
        network,
        repaired_shunts,
        notes,
    }
}

/// PowerIO represents several supervisory modes as discrete shunts and
/// retains their mode number to distinguish them from voltage regulation.
pub(crate) fn non_voltage_mode(shunt: &powerio::Shunt) -> Option<i64> {
    if shunt.control.as_ref()?.mode != powerio::SwitchedShuntMode::Discrete {
        return None;
    }
    shunt
        .extras
        .get("psse_modsw")?
        .as_i64()
        .filter(|&mode| mode > 2)
}

pub(crate) fn held_controls(net: &mut BalancedNetwork, notes: &mut Vec<String>) {
    if net
        .shunts()
        .iter()
        .any(|s| s.in_service && non_voltage_mode(s).is_some())
    {
        for (row, s) in net
            .shunts_mut()
            .iter_mut()
            .enumerate()
            .filter(|(_, s)| s.in_service)
        {
            let Some(mode) = non_voltage_mode(s) else {
                continue;
            };
            notes.push(format!("Shunt row {row} at bus {} holds its initial susceptance because mode {mode} regulates another device", s.bus));
            if let Some(c) = &mut s.control {
                c.mode = powerio::SwitchedShuntMode::Locked;
            }
        }
    }
    let holds = |c: &Option<powerio::TransformerControl>| {
        c.as_ref()
            .is_some_and(|c| c.enabled && c.mode == powerio::TransformerControlMode::ReactiveFlow)
    };
    let mut freeze = |bus: BusId, c: &mut Option<powerio::TransformerControl>| {
        if !holds(c) {
            return;
        }
        if let Some(c) = c {
            c.enabled = false;
            notes.push(format!("Transformer at bus {bus} holds its tap because reactive flow control is unavailable"));
        }
    };
    if net
        .branches()
        .iter()
        .any(|b| b.in_service && holds(&b.control))
    {
        for b in net.branches_mut().iter_mut().filter(|b| b.in_service) {
            freeze(b.from, &mut b.control);
        }
    }
    if net
        .transformers_3w()
        .iter()
        .any(|t| t.in_service && t.windings.iter().any(|w| holds(&w.control)))
    {
        for t in net
            .transformers_3w_mut()
            .iter_mut()
            .filter(|t| t.in_service)
        {
            let active = t.winding_in_service();
            for (w, live) in t.windings.iter_mut().zip(active) {
                if live {
                    freeze(w.bus, &mut w.control);
                }
            }
        }
    }
}

/// Repair only inverted voltage bands. A four-percent band and at least
/// one percent margin on each side keep the initial control position stable.
pub(crate) fn repair_switched_shunts(net: &mut BalancedNetwork) -> Vec<ShuntRepair> {
    let mut out = Vec::new();
    let vm: HashMap<_, _> = net
        .buses()
        .iter()
        .filter(|b| b.kind != BusType::Isolated)
        .map(|b| (b.id, b.vm))
        .collect();
    for (row, s) in net.shunts_mut().iter_mut().enumerate() {
        if !s.in_service || !vm.contains_key(&s.bus) || non_voltage_mode(s).is_some() {
            continue;
        }
        let Some(c) = &mut s.control else { continue };
        let adjustable = matches!(
            c.mode,
            powerio::SwitchedShuntMode::Continuous | powerio::SwitchedShuntMode::Discrete
        );
        let inverted = c.vlow.is_finite() && c.vlow > c.vhigh && 0.04 < c.vhigh && c.vhigh <= 2.0;
        if !adjustable || !inverted {
            continue;
        }
        let Some(&stored) = vm
            .get(&c.control_bus.unwrap_or(s.bus))
            .filter(|&&v| v > 0.01 && v <= 2.0)
        else {
            continue;
        };
        let mut change = |field: &str, edge: &mut f64, now: f64| {
            out.push(ShuntRepair {
                row,
                bus: s.bus.0,
                id: s
                    .extras
                    .get("id")
                    .and_then(serde_json::Value::as_str)
                    .map(|id| id.trim().to_owned()),
                field: field.into(),
                was: *edge,
                now,
            });
            *edge = now;
        };
        change("vlow", &mut c.vlow, (c.vhigh - 0.04).min(stored - 0.01));
        if stored + 0.01 > c.vhigh {
            change("vhigh", &mut c.vhigh, stored + 0.01);
        }
    }
    out
}

/// A lost voltage target becomes local for generators and switched shunts.
/// Tap controls require an explicit target to preserve their direction.
pub(crate) fn localize_controls(
    net: &mut BalancedNetwork,
    keep: &std::collections::BTreeSet<BusId>,
    notes: &mut Vec<String>,
) {
    let lost = |id: &BusId| !keep.contains(id);
    for g in net
        .generators_mut()
        .iter_mut()
        .filter(|g| keep.contains(&g.bus))
    {
        if let Some(target) = g.regulated_bus.filter(lost) {
            notes.push(format!("Generator at bus {} now regulates locally because target bus {target} is outside the island",g.bus));
            g.regulated_bus = None;
            g.regulating_terminal = None;
        }
    }
    for s in net
        .shunts_mut()
        .iter_mut()
        .filter(|s| keep.contains(&s.bus))
    {
        if let Some(c) = &mut s.control {
            if let Some(target) = c.control_bus.filter(lost) {
                notes.push(format!("Shunt at bus {} now regulates locally because target bus {target} is outside the island",s.bus));
                c.control_bus = None;
                c.regulating_terminal = None;
            }
        }
    }
    let mut freeze = |bus: BusId, control: &mut Option<powerio::TransformerControl>| {
        let Some(c) = control else { return };
        if let Some(target) = c.controlled_bus.filter(lost) {
            if c.enabled && keep.contains(&bus) {
                notes.push(format!("Transformer at bus {bus} holds its tap because target bus {target} is outside the island"));
            }
            c.enabled = false;
            c.controlled_bus = None;
            c.controlled_bus_on_winding_side = false;
            c.regulating_terminal = None;
        }
    };
    // A cut can retain isolated stubs and out-of-service branches
    // between them. Clear both the target and its direction together.
    for b in net.branches_mut() {
        freeze(b.from, &mut b.control);
    }
    for t in net.transformers_3w_mut() {
        for w in &mut t.windings {
            freeze(w.bus, &mut w.control);
        }
    }
}

/// The secondary winding ratio is already folded into the AC impedance.
/// Its square takes a nominal-ratio impedance to this terminal basis.
pub(crate) fn referral_factor(branch: &Branch) -> Option<f64> {
    let ratio = branch.extras.get("psse_winding2_ratio")?.as_f64()?;
    let k = ratio * ratio;
    (ratio > 0.0 && k.is_finite() && k > 0.0 && k != 1.0).then_some(k)
}

/// Use one line threshold for regulator groups and stated transfers.
pub(crate) fn threshold(net: &BalancedNetwork) -> f64 {
    use powerio::SourceFormat;
    if let Some(value) = net
        .solver()
        .as_ref()
        .and_then(|s| s.zero_impedance_threshold)
    {
        return value;
    }
    // Recover retained tie transfers on physical PSS/E cases only. A
    // normalized model can lose both the source threshold and line type.
    match net.source_format() {
        SourceFormat::Psse | SourceFormat::PsseRawx => {
            powerio_tx::PSSE_DEFAULT_ZERO_IMPEDANCE_THRESHOLD
        }
        _ => 0.,
    }
}

pub(crate) fn zero_line(b: &Branch, threshold: f64) -> bool {
    b.in_service
        && b.from != b.to
        && !b.is_transformer()
        && threshold > 0.0
        && b.r == 0.0
        && b.x.abs() <= threshold
}

#[cfg(test)]
mod tests;
