//! Edit the canonical network before a solve or export.
use crate::ElementKey;
use powerio::BalancedNetwork;
use serde::{Deserialize, Serialize};

/// A typed edit to the operating point: the continuous active-demand drag and the
/// branch thermal-rating drag. The enum is `#[non_exhaustive]` and serde-tagged
/// (`{"kind":"add_load","bus":2,"p_mw":50}` /
/// `{"kind":"adjust_branch_rating","branch":3,"delta_mw":-25}`), so topology and
/// other-parameter edits extend the wire format without breaking a client that knows
/// only the demand edit. The element key is an [`ElementKey`] — the original numeric
/// id, or the powerio row uid (`"bus":"buses:1"`) when the network carries uids —
/// so a numeric client's wire shape is unchanged.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[non_exhaustive]
pub enum NetworkEdit {
    /// Add `p_mw` to the active demand at this bus. Repeated edits accumulate; the
    /// committed operating point is the base case plus the whole log.
    AddLoad { bus: ElementKey, p_mw: f64 },
    /// Add `delta_mw` to the thermal rating of this branch. Accumulates like
    /// `AddLoad`; the committed limit is the base rating plus the log.
    AdjustBranchRating { branch: ElementKey, delta_mw: f64 },
}

/// The numeric bus id for a bus edit key. A numeric key is the id itself; a uid
/// resolves to its row's `id` field. Errors on an unresolved uid.
fn bus_id_for_key(net: &BalancedNetwork, key: &ElementKey) -> Result<i64, String> {
    match key {
        ElementKey::Id(id) => Ok(*id),
        ElementKey::Uid(uid) => net
            .buses()
            .iter()
            .find(|b| b.uid.as_deref() == Some(uid))
            .map(|b| b.id.0 as i64)
            .ok_or_else(|| {
                format!("demand edit names bus uid \"{uid}\", which is not in the network")
            }),
    }
}

/// The 1-based branch position for a branch edit key. A numeric key is the position
/// itself; a uid resolves to its row index + 1. Errors on an unresolved uid.
fn branch_id_for_key(net: &BalancedNetwork, key: &ElementKey) -> Result<i64, String> {
    match key {
        ElementKey::Id(id) => Ok(*id),
        ElementKey::Uid(uid) => net
            .branches()
            .iter()
            .position(|br| br.uid.as_deref() == Some(uid))
            .map(|pos| (pos + 1) as i64)
            .ok_or_else(|| {
                format!("rating edit names branch uid \"{uid}\", which is not in the network")
            }),
    }
}

/// Materialize one edit batch onto the exported network, mirroring the
/// solver's semantics on the dense model: a demand delta is constant-power
/// demand and lands on the bus's first in service constant-power load (a new
/// one appears when the bus has none, so a ZIP or exponential load at the bus
/// keeps its stated parts), and a
/// rating delta moves a stated `rate_a`. Both fail closed: a negative bus
/// demand, a non positive resulting rating, an edit on a limit the source
/// never stated (`rate_a == 0` means unlimited), or a key that resolves to
/// no element rejects the export rather than writing a case that disagrees
/// with what was solved.
pub fn apply_network_edits(net: &mut BalancedNetwork, edits: &[NetworkEdit]) -> Result<(), String> {
    let scale = net.per_unit_base() / net.base_mva();
    for edit in edits {
        match edit {
            NetworkEdit::AddLoad { bus, p_mw } => {
                if !p_mw.is_finite() {
                    return Err(format!("demand delta at bus {bus} must be finite"));
                }
                let delta = p_mw * scale;
                let bus_id = bus_id_for_key(net, bus)?;
                let id = usize::try_from(bus_id)
                    .map_err(|_| format!("demand edit bus id {bus_id} out of range"))?;
                if !net.buses().iter().any(|b| b.id.0 == id) {
                    return Err(format!(
                        "demand edit names bus {bus}, which is not in the network"
                    ));
                }
                let total: f64 = net
                    .loads()
                    .iter()
                    .filter(|load| load.in_service && load.bus.0 == id)
                    .map(|load| load.p)
                    .sum();
                if total + delta < -1e-9 {
                    return Err(format!(
                        "demand delta for bus {bus} would make demand negative"
                    ));
                }
                // The solver adds the delta as constant-power demand, so it lands
                // on a constant-power load: one on a ZIP or exponential load would
                // change its stated `p` but not the parts that set its power.
                match net.loads_mut().iter_mut().find(|load| {
                    load.in_service
                        && load.bus.0 == id
                        && matches!(
                            load.voltage_model,
                            None | Some(powerio::LoadVoltageModel::ConstantPower)
                        )
                }) {
                    Some(load) => load.p += delta,
                    None => {
                        net.loads_mut()
                            .push(powerio::Load::new(powerio::BusId(id), delta, 0.0))
                    }
                }
            }
            NetworkEdit::AdjustBranchRating { branch, delta_mw } => {
                if !delta_mw.is_finite() {
                    return Err(format!("rating delta on branch {branch} must be finite"));
                }
                let delta = delta_mw * scale;
                let position = branch_id_for_key(net, branch)?;
                let row = usize::try_from(position)
                    .ok()
                    .and_then(|position| position.checked_sub(1))
                    .ok_or_else(|| format!("rating edit branch {branch} out of range"))?;
                let Some(edited) = net.branches_mut().get_mut(row) else {
                    return Err(format!(
                        "rating edit names branch {branch}, which is not in the network"
                    ));
                };
                if crate::ratings::unlimited(edited.rate_a) {
                    return Err(format!(
                        "rating edit on branch {branch} adjusts a limit the source does not \
                         state (`rate_a` is unlimited); export cannot represent it"
                    ));
                }
                if edited.rate_a + delta <= 1e-9 {
                    return Err(format!(
                        "rating delta for branch {branch} would make the line limit non-positive"
                    ));
                }
                edited.rate_a += delta;
            }
        }
    }
    Ok(())
}

/// Fold aliases before checking bounds, and convert one MW request to source
/// units once (normalized PowerIO networks carry powers in per unit).
pub(crate) fn edited_network(
    net: &BalancedNetwork,
    edits: &crate::Edits,
) -> Result<BalancedNetwork, crate::EngineError> {
    use crate::error::WithCode;
    crate::api::validate_canonical_edits(net, edits)?;
    let mut demand = std::collections::BTreeMap::<i64, f64>::new();
    let mut rates = std::collections::BTreeMap::<i64, f64>::new();
    for (key, &mw) in &edits.deltas {
        *demand
            .entry(bus_id_for_key(net, key).code(crate::ErrorCode::UnknownElement)?)
            .or_default() += mw;
    }
    for (key, &mw) in &edits.rates {
        *rates
            .entry(branch_id_for_key(net, key).code(crate::ErrorCode::UnknownElement)?)
            .or_default() += mw;
    }
    let batch = demand
        .into_iter()
        .map(|(bus, p_mw)| NetworkEdit::AddLoad {
            bus: bus.into(),
            p_mw,
        })
        .chain(
            rates
                .into_iter()
                .map(|(branch, delta_mw)| NetworkEdit::AdjustBranchRating {
                    branch: branch.into(),
                    delta_mw,
                }),
        )
        .collect::<Vec<_>>();
    let mut result = net.clone();
    apply_network_edits(&mut result, &batch).code(crate::ErrorCode::OutOfRange)?;
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn megawatt_edits_materialize_at_the_same_physical_point_after_normalization() {
        let source = crate::model::parse_matpower(crate::model::CASE3).unwrap();
        let mut normalized = source.to_normalized().unwrap();
        let mut edited = source.clone();
        let batch = [
            NetworkEdit::AddLoad {
                bus: 2.into(),
                p_mw: 100.0,
            },
            NetworkEdit::AdjustBranchRating {
                branch: 1.into(),
                delta_mw: 10.0,
            },
        ];
        apply_network_edits(&mut edited, &batch).unwrap();
        apply_network_edits(&mut normalized, &batch).unwrap();
        let expected = edited.to_normalized().unwrap();
        assert!((normalized.loads()[0].p - expected.loads()[0].p).abs() < 1e-10);
        assert!((normalized.branches()[0].rate_a - expected.branches()[0].rate_a).abs() < 1e-10);
    }
}
