//! Edit the canonical network before a solve or export.
use crate::{Edits, ElementKey};
use powerio::BalancedNetwork;
#[cfg(any(feature = "sensitivity", test))]
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};

/// A typed edit to the operating point: the continuous active-demand drag and the
/// branch thermal-rating drag. The enum is `#[non_exhaustive]` and serde-tagged
/// (`{"kind":"add_load","bus":2,"p_mw":50}` /
/// `{"kind":"adjust_branch_rating","branch":3,"delta_mw":-25}`), so topology and
/// other-parameter edits extend the wire format without breaking a client that knows
/// only the demand edit. The element key is an [`ElementKey`] — the original numeric
/// id, or the powerio row uid (`"bus":"buses:1"`) when the network carries uids —
/// so a numeric client's wire shape is unchanged.
#[cfg(any(feature = "sensitivity", test))]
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

/// Collapse the edit log to the cumulative delta maps the model builders consume.
/// Keys fold as written — the id and uid forms of the same element stay distinct
/// entries here and accumulate onto the same element when the model applies them.
#[cfg(any(feature = "sensitivity", test))]
pub(crate) fn fold(log: &[NetworkEdit]) -> Edits {
    let mut deltas: HashMap<ElementKey, f64> = HashMap::new();
    let mut rates: HashMap<ElementKey, f64> = HashMap::new();
    for e in log {
        match e {
            NetworkEdit::AddLoad { bus, p_mw } => {
                *deltas.entry(bus.clone()).or_insert(0.0) += *p_mw
            }
            NetworkEdit::AdjustBranchRating { branch, delta_mw } => {
                *rates.entry(branch.clone()).or_insert(0.0) += *delta_mw
            }
        }
    }
    Edits { deltas, rates }
}

/// Apply cumulative constant-power demand and thermal-rating changes to the source
/// network. Numeric IDs and UIDs for the same element contribute to one change.
#[cfg(any(feature = "sensitivity", test))]
pub fn apply_network_edits(net: &mut BalancedNetwork, edits: &[NetworkEdit]) -> Result<(), String> {
    apply_deltas(net, &fold(edits))
}

pub(crate) fn demand_deltas_by_bus(
    net: &BalancedNetwork,
    deltas: &HashMap<ElementKey, f64>,
) -> Result<BTreeMap<usize, f64>, String> {
    let mut demand = BTreeMap::<usize, f64>::new();
    for (bus, &mw) in deltas {
        let id = bus_id_for_key(net, bus)?;
        let id =
            usize::try_from(id).map_err(|_| format!("demand edit bus id {id} out of range"))?;
        if !net.buses().iter().any(|b| b.id.0 == id) {
            return Err(format!(
                "demand edit names bus {bus}, which is not in the network"
            ));
        }
        *demand.entry(id).or_default() += mw;
    }
    Ok(demand)
}

fn apply_deltas(net: &mut BalancedNetwork, edits: &Edits) -> Result<(), String> {
    let demand = demand_deltas_by_bus(net, &edits.deltas)?;
    let mut ratings = BTreeMap::<usize, f64>::new();
    for (branch, &mw) in &edits.rates {
        let position = branch_id_for_key(net, branch)?;
        let row = usize::try_from(position)
            .ok()
            .and_then(|p| p.checked_sub(1))
            .filter(|&row| row < net.branches().len())
            .ok_or_else(|| {
                format!("rating edit names branch {branch}, which is not in the network")
            })?;
        *ratings.entry(row).or_default() += mw;
    }

    // Validate the whole batch in MW before changing any source rows.
    let scale = net.per_unit_base() / net.base_mva();
    for (&id, &mw) in &demand {
        if !mw.is_finite() {
            return Err(format!("demand delta at bus {id} must be finite"));
        }
        if mw < 0.0 {
            let total: f64 = net
                .loads()
                .iter()
                .filter(|load| load.in_service && load.bus.0 == id)
                .map(|load| load.p)
                .sum();
            if total / scale + mw < -1e-9 {
                return Err(format!(
                    "demand delta for bus {id} would make demand negative"
                ));
            }
        }
    }
    for (&row, &mw) in &ratings {
        let branch = row + 1;
        let stated = net.branches()[row].rate_a;
        if !mw.is_finite() {
            return Err(format!("rating delta on branch {branch} must be finite"));
        }
        if crate::ratings::unlimited(stated) {
            return Err(format!(
                "rating edit on branch {branch} adjusts a limit the source does not \
                 state (`rate_a` is unlimited); export cannot represent it"
            ));
        }
        if stated / scale + mw <= 1e-9 {
            return Err(format!(
                "rating delta for branch {branch} would make the line limit non-positive"
            ));
        }
    }
    let mut changed = false;
    for (id, mw) in demand {
        let mut delta = mw * scale;
        if delta == 0.0 {
            continue;
        }
        // Leave fixed injections and voltage-dependent load laws intact.
        // Consume positive constant-power withdrawals before adding a new row.
        for load in net.loads_mut().iter_mut().filter(|load| {
            load.in_service
                && load.bus.0 == id
                && load.p > 0.0
                && matches!(
                    load.voltage_model,
                    None | Some(powerio::LoadVoltageModel::ConstantPower)
                )
        }) {
            let change = delta.max(-load.p);
            let previous = load.p;
            load.p += change;
            changed |= load.p != previous;
            delta -= change;
            if delta == 0.0 {
                break;
            }
        }
        if delta != 0.0 {
            changed = true;
            net.loads_mut()
                .push(powerio::Load::new(powerio::BusId(id), delta, 0.0));
        }
    }
    for (row, mw) in ratings {
        let previous = net.branches()[row].rate_a;
        let updated = previous + mw * scale;
        if updated != previous {
            net.branches_mut()[row].rate_a = updated;
            changed = true;
        }
    }
    if changed {
        clear_source_flows(net);
    }
    Ok(())
}

const FLOW_KEYS: [&str; 4] = ["pf", "qf", "pt", "qt"];

// Terminal flows imported with a solved network describe the old dispatch.
// Keep starting voltages, setpoints, controls and unrelated source fields.
// On networks without saved flows, avoid copying the shared branch table.
fn clear_source_flows(net: &mut BalancedNetwork) {
    if net.branches().iter().any(|branch| {
        branch.solution.is_some() || FLOW_KEYS.iter().any(|key| branch.extras.contains_key(*key))
    }) {
        for branch in net.branches_mut() {
            branch.solution = None;
            for key in FLOW_KEYS {
                branch.extras.remove(key);
            }
        }
    }
}

/// Apply a solver request to a fresh copy of its canonical network.
pub(crate) fn edited_network(
    net: &BalancedNetwork,
    edits: &Edits,
) -> Result<BalancedNetwork, crate::EngineError> {
    use crate::error::WithCode;
    crate::api::validate_canonical_edits(net, edits)?;
    let mut result = net.clone();
    apply_deltas(&mut result, edits).code(crate::ErrorCode::OutOfRange)?;
    Ok(result)
}

// Recomputing an intervention from the difference of two physical measurements
// can move its reconstructed source value by a few floating-point rounding units.
// Only a scalar changed by the edits can be reconciled. The caller
// compares all remaining fields, row identities, and array lengths exactly.
#[cfg(feature = "sensitivity")]
pub(crate) fn align_edited_column(
    anchor: &serde_json::Value,
    expected: &mut serde_json::Value,
    selected: &serde_json::Value,
    table: &str,
    field: &str,
) {
    let (Some(originals), Some(expected_rows), Some(actual)) = (
        anchor[table].as_array(),
        expected.get_mut(table).and_then(|v| v.as_array_mut()),
        selected[table].as_array(),
    ) else {
        return;
    };
    if expected_rows.len() != actual.len() {
        return;
    }
    for (i, (row, target)) in expected_rows.iter_mut().zip(actual).enumerate() {
        let original = originals.get(i).and_then(|r| r[field].as_f64());
        let (Some(edited), Some(measured)) = (row[field].as_f64(), target[field].as_f64()) else {
            continue;
        };
        if original == Some(edited) || measured == edited {
            continue;
        }
        let magnitude = edited
            .abs()
            .max(measured.abs())
            .max(original.unwrap_or(0.0).abs())
            .max(1.0);
        if (measured - edited).abs() <= 8.0 * f64::EPSILON * magnitude {
            row[field] = target[field].clone();
        }
    }
}

#[cfg(feature = "sensitivity")]
pub(crate) fn align_edited_network(
    anchor: &serde_json::Value,
    expected: &mut serde_json::Value,
    selected: &serde_json::Value,
) {
    align_edited_column(anchor, expected, selected, "loads", "p");
    align_edited_column(anchor, expected, selected, "branches", "rate_a");

    // Earlier edits carried the anchor's imported flows through unchanged.
    // Reconcile only that complete set of annotations with its omission.
    // The caller still compares every other field, including the controls.
    let (Some(source), Some(rows), Some(saved)) = (
        anchor["branches"].as_array(),
        expected.get_mut("branches").and_then(|v| v.as_array_mut()),
        selected["branches"].as_array(),
    ) else {
        return;
    };
    if source.len() != rows.len()
        || source.len() != saved.len()
        || !source
            .iter()
            .zip(rows.iter().zip(saved))
            .all(|(old, (new, actual))| {
                new["solution"].is_null()
                    && actual.get("solution") == old.get("solution")
                    && FLOW_KEYS.iter().all(|key| {
                        new["extras"].get(*key).is_none()
                            && actual["extras"].get(*key) == old["extras"].get(*key)
                    })
            })
    {
        return;
    }
    for (row, old) in rows.iter_mut().zip(source) {
        if !old["solution"].is_null() {
            row["solution"] = old["solution"].clone();
        }
        for key in FLOW_KEYS {
            if let Some(value) = old["extras"].get(key) {
                row["extras"][key] = value.clone();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_effective_changes_invalidate_imported_branch_flows() {
        let mut source = crate::model::parse_matpower(crate::model::CASE3).unwrap();
        for br in source.branches_mut() {
            br.solution = Some(powerio::BranchSolution::new(7., 2., -7., -2.));
            for key in FLOW_KEYS {
                br.extras.insert(key.into(), serde_json::json!(7.0));
            }
            br.extras.insert("circuit".into(), serde_json::json!("A"));
        }
        source.branches_mut()[0].uid = Some("line".into());
        let rating = |branch, delta_mw| NetworkEdit::AdjustBranchRating { branch, delta_mw };
        let load = |p_mw| NetworkEdit::AddLoad {
            bus: 2.into(),
            p_mw,
        };
        let original = serde_json::to_value(&source).unwrap();
        let mut same = source.clone();
        apply_network_edits(
            &mut same,
            &[
                load(0.),
                rating(1.into(), 1.),
                rating(ElementKey::Uid("line".into()), -1.),
            ],
        )
        .unwrap();
        assert_eq!(original, serde_json::to_value(&same).unwrap());
        assert!(apply_network_edits(&mut same, &[load(2.), rating(1.into(), -1e9)]).is_err());
        assert_eq!(original, serde_json::to_value(&same).unwrap());
        for operation in [load(1.), rating(1.into(), 2.)] {
            let mut edited = source.clone();
            apply_network_edits(&mut edited, &[operation]).unwrap();
            for br in edited.branches() {
                assert!(br.solution.is_none());
                assert!(FLOW_KEYS.iter().all(|k| !br.extras.contains_key(*k)));
                assert_eq!(br.extras["circuit"], "A");
            }
            let network = serde_json::to_value(&edited).unwrap();
            for key in ["buses", "generators"] {
                assert_eq!(network[key], original[key]);
            }
        }
        assert_eq!(serde_json::to_value(source).unwrap(), original);
    }

    #[test]
    fn rating_aliases_share_one_limit_and_invalid_edits_leave_the_network_unchanged() {
        let mut net = crate::model::parse_matpower(crate::model::CASE3).unwrap();
        net.branches_mut()[0].uid = Some("line".into());
        let edit = |branch, delta_mw| NetworkEdit::AdjustBranchRating { branch, delta_mw };
        let rating = net.branches()[0].rate_a;
        let restore = edit(ElementKey::Uid("line".into()), 10.0);
        apply_network_edits(&mut net, &[edit(1.into(), -rating), restore]).unwrap();
        assert_eq!(net.branches()[0].rate_a, 10.0);
        let original = net.loads()[0].p;
        let add = NetworkEdit::AddLoad {
            bus: 2.into(),
            p_mw: 1.0,
        };
        assert!(apply_network_edits(&mut net, &[add, edit(1.into(), -10.0)]).is_err());
        assert_eq!(net.loads()[0].p, original);
        assert_eq!(net.branches()[0].rate_a, 10.0);
    }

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

    #[test]
    fn cumulative_edits_use_current_values_and_preserve_created_loads() {
        use powerio::{
            apply_updates, ActivePower, ApparentPower, CalculationUpdate, ComponentId,
            DcPfInstance, NetworkUpdate, OperatingPointUpdate, PioModule, PioValue,
        };
        let pf = |net| DcPfInstance::from_network(net).unwrap();
        let ir = |pf: &DcPfInstance| {
            crate::ir::serialize_module(&PioModule::new(PioValue::DcPfInstance(pf.clone())))
                .unwrap()
        };
        let near = |actual: f64, expected: f64| assert!((actual - expected).abs() < 1e-9);
        // Bus 2 holds the only load, 90 MW, and every line is rated 250 MVA.
        let mut input = pf(crate::model::parse_matpower(crate::model::CASE3).unwrap());
        let mut live = input.network().clone();
        let load = ComponentId::new("load", live.loads()[0].uid.as_deref().unwrap()).unwrap();
        let branch =
            ComponentId::new("branch", live.branches()[0].uid.as_deref().unwrap()).unwrap();
        for (delta, expected) in [(10., 100.), (7., 107.)] {
            apply_network_edits(
                &mut live,
                &[
                    NetworkEdit::AddLoad {
                        bus: 2.into(),
                        p_mw: delta,
                    },
                    NetworkEdit::AdjustBranchRating {
                        branch: 1.into(),
                        delta_mw: -delta,
                    },
                ],
            )
            .unwrap();
            let p = input.network().loads()[0].p + delta;
            let rate = input.network().branches()[0].rate_a - delta;
            apply_updates(
                &mut input,
                &[
                    CalculationUpdate::OperatingPoint(OperatingPointUpdate::LoadActivePower {
                        load: load.clone(),
                        terminal: None,
                        p: ActivePower::from_megawatts(p),
                    }),
                    CalculationUpdate::Network(NetworkUpdate::BranchThermalRating {
                        branch: branch.clone(),
                        terminal: None,
                        rating: ApparentPower::from_megavolt_amperes(rate),
                    }),
                ],
            )
            .unwrap();
            near(input.network().loads()[0].p, expected);
            near(input.network().branches()[0].rate_a, 340. - expected);
            assert_eq!(ir(&input), ir(&pf(live.clone())));
        }
        let count = live.loads().len();
        apply_network_edits(
            &mut live,
            &[NetworkEdit::AddLoad {
                bus: 3.into(),
                p_mw: 3.,
            }],
        )
        .unwrap();
        let updated = input.with_network(live).unwrap();
        let back = crate::ir::deserialize_module(&ir(&updated)).unwrap();
        let PioValue::DcPfInstance(reloaded) = back.value() else {
            panic!("missing PF")
        };
        assert_eq!(reloaded.network().loads().len(), count + 1);
        let added = &reloaded.network().loads()[count];
        assert_eq!(added.bus, powerio::BusId(3));
        near(added.p, 3.);
        assert!(added.uid.is_some());
    }
}
