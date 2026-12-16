//! Check transformer correction tables and apply or undo them on a working copy.
//! PowerIO owns the operating coordinates, interpolation and impedance updates.

use std::borrow::Cow;

use powerio::network::{ImpedanceCorrection, ImpedanceCorrectionVariable};
use powerio::{BalancedNetwork, Branch, Extras, Transformer3W};

use super::error::{invalid, unsupported, Result};

const TABLE: &str = "impedance_correction";
const NOMINAL: &str = "impedance_correction_nominal";
const APPLIED: &str = "impedance_correction_applied";

/// An edit after correction makes the edited value the new nominal. Older
/// PowerIO records may contain the nominal alone, before applied values
/// were recorded. A malformed cache must never turn into a second scaling.
fn nominal<T: serde::de::DeserializeOwned + PartialEq>(
    extras: &Extras,
    current: &T,
) -> Result<Option<T>> {
    let read = |key: &str| {
        extras
            .get(key)
            .map(|value| {
                T::deserialize(value).map_err(|_| invalid(format!("malformed {key} metadata")))
            })
            .transpose()
    };
    match (read(NOMINAL)?, read(APPLIED)?) {
        (None, Some(_)) => Err(invalid("applied impedance has no nominal value")),
        (value, applied) => Ok(value.filter(|_| applied.as_ref().is_none_or(|a| a == current))),
    }
}

pub(crate) fn branch_nominal(b: &Branch) -> Result<Option<[f64; 2]>> {
    nominal(&b.extras, &[b.r, b.x])
}

pub(crate) fn transformer_nominal(t: &Transformer3W) -> Result<Option<[[f64; 2]; 3]>> {
    nominal(&t.extras, &t.z.map(|z| [z.r, z.x]))
}

/// PowerIO retains the pair-versus-star correction convention in this field.
pub(crate) fn pairwise(t: &Transformer3W) -> bool {
    t.extras
        .get("psse_zcod")
        .and_then(serde_json::Value::as_i64)
        == Some(1)
}

fn validate(table: &ImpedanceCorrection, tap: f64, degrees: f64) -> Result<()> {
    let bad = || {
        invalid(format!("impedance correction table {} has invalid points or a zero or nonfinite factor at its setting", table.table))
    };
    let finite_factor = |r: f64, x: f64| r.is_finite() && x.is_finite() && (r != 0.0 || x != 0.0);
    if table.points.is_empty()
        || table
            .points
            .iter()
            .any(|p| !p.value.is_finite() || !finite_factor(p.factor_re, p.factor_im))
        || table.points.windows(2).any(|p| p[0].value >= p[1].value)
    {
        return Err(bad());
    }
    let at = match table.variable {
        ImpedanceCorrectionVariable::Ratio => tap,
        ImpedanceCorrectionVariable::Angle => degrees,
        _ => return Err(unsupported("unknown impedance correction variable")),
    };
    if !at.is_finite()
        || !table
            .calc_factor(at)
            .is_some_and(|(r, x)| finite_factor(r, x))
    {
        return Err(bad());
    }
    Ok(())
}

// A retained table reference without the typed table cannot be evaluated.
fn missing(extras: &Extras, key: &str) -> Option<i64> {
    extras.get(key)?.as_i64().filter(|&id| id > 0)
}

pub(crate) fn clear_cache(extras: &mut Extras) {
    extras.remove(NOMINAL);
    extras.remove(APPLIED);
}

/// Return the working network and number of correction targets scaled.
/// With `enabled = false`, restore stored nominal impedances and keep
/// the tables for a future evaluation. A branch or winding edited since
/// its last correction starts from its edited impedance in either mode.
/// The network is borrowed when no correction work is necessary.
pub fn prepare(
    source: &BalancedNetwork,
    enabled: bool,
) -> Result<(Cow<'_, BalancedNetwork>, usize)> {
    let mut net = Cow::Borrowed(source);
    let degrees = |angle: f64| {
        if source.is_normalized() {
            angle.to_degrees()
        } else {
            angle
        }
    };
    let mut targets = 0;
    let cached = |extras: &Extras| extras.contains_key(NOMINAL) || extras.contains_key(APPLIED);
    for (row, b) in source.branches().iter().enumerate() {
        let table = b.impedance_correction();
        if let Some(table) = &table {
            validate(table, b.calc_effective_tap(), degrees(b.shift))?;
            targets += 1;
        } else if b.extras.contains_key(TABLE) {
            return Err(invalid(format!(
                "branch row {row} has a malformed impedance correction table"
            )));
        } else if let Some(id) = missing(&b.extras, "psse_tab") {
            return Err(invalid(format!(
                "branch row {row} names missing impedance correction table {id}"
            )));
        }
        if cached(&b.extras) {
            let nominal = branch_nominal(b)?;
            if !enabled || table.is_none() {
                let b = &mut net.to_mut().branches_mut()[row];
                if let Some([r, x]) = nominal {
                    (b.r, b.x) = (r, x);
                }
                clear_cache(&mut b.extras);
            }
        }
    }
    for (row, t) in source.transformers_3w().iter().enumerate() {
        let mut tables = 0;
        for (w, key) in ["psse_tab1", "psse_tab2", "psse_tab3"]
            .into_iter()
            .enumerate()
        {
            if let Some(table) = t.winding_impedance_correction(w) {
                let at = if pairwise(t) {
                    t.impedance_correction_control_winding().ok_or_else(|| invalid(format!(
                        "pairwise correction on transformer row {row} needs exactly one adjustable winding"
                    )))?
                } else {
                    w
                };
                validate(&table, t.windings[at].tap, degrees(t.windings[at].shift))?;
                tables += 1;
            } else if let Some(id) = missing(&t.extras, key) {
                return Err(invalid(format!("transformer row {row} winding {} names missing impedance correction table {id}", w + 1)));
            }
        }
        if tables == 0 && t.extras.contains_key(TABLE) {
            return Err(invalid(format!(
                "transformer row {row} has malformed winding correction tables"
            )));
        }
        targets += tables;
        if cached(&t.extras) {
            let nominal = transformer_nominal(t)?;
            if !enabled || tables == 0 {
                let t = &mut net.to_mut().transformers_3w_mut()[row];
                if let Some(z) = nominal {
                    for (pair, [r, x]) in t.z.iter_mut().zip(z) {
                        (pair.r, pair.x) = (r, x);
                    }
                }
                clear_cache(&mut t.extras);
            }
        }
    }
    if !enabled || targets == 0 {
        return Ok((net, 0));
    }
    let count = net.to_mut().apply_impedance_correction();
    if count != targets {
        return Err(invalid(format!(
            "PowerIO applied {count} of {targets} impedance corrections"
        )));
    }
    // A finite input and factor can still overflow during complex multiplication.
    if net
        .branches()
        .iter()
        .any(|b| b.extras.contains_key(TABLE) && !(b.r.is_finite() && b.x.is_finite()))
        || net.transformers_3w().iter().any(|t| {
            t.extras.contains_key(TABLE)
                && t.z.iter().any(|z| !(z.r.is_finite() && z.x.is_finite()))
        })
    {
        return Err(invalid("nonfinite corrected transformer impedance"));
    }
    Ok((net, count))
}

#[cfg(test)]
mod tests;
