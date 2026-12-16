//! PowerIO retains PMD MATHEMATICAL terminal pairs with an explicit voltage
//! scale. Supply physical volts and let its writer choose the destination base.

use powerio::MulticonductorNetwork;
use powerio_dist::DistBus;
use serde_json::{json, Value};

use super::{invalid, EngineError, PlanningLimits, Provenance, VoltageLimits};

fn ids(bus: &DistBus, indices: Vec<usize>) -> Option<Vec<i64>> {
    indices
        .into_iter()
        .map(|i| {
            let s = &bus.terminals[i];
            let n = s.parse::<i64>().ok()?;
            (n > 0 && n.to_string() == *s).then_some(n)
        })
        .collect()
}

fn rows(bus: &DistBus, roles: Option<&Value>, limit: &VoltageLimits) -> Option<[Vec<Value>; 2]> {
    let phases = ids(bus, bus.phase_indices(roles))?;
    let mut out = [vec![], vec![]];
    for (dst, (pn, pp)) in out.iter_mut().zip([
        (&limit.vpn_min, &limit.vpp_min),
        (&limit.vpn_max, &limit.vpp_max),
    ]) {
        if let Some(v) = pn {
            let neutral = ids(bus, bus.neutral_indices(roles))?;
            let [n] = neutral.as_slice() else { return None };
            if phases.is_empty() || v.len() != phases.len() {
                return None;
            }
            for (p, x) in phases.iter().zip(v) {
                if !x.is_finite() {
                    return None;
                }
                dst.push(json!([p, n, x]));
            }
        }
        if let Some(v) = pp {
            let n = phases.len();
            if n < 2 || v.len() != n.checked_mul(n - 1)? / 2 {
                return None;
            }
            let pairs = phases
                .iter()
                .enumerate()
                .flat_map(|(i, p)| phases[i + 1..].iter().map(move |q| (p, q)));
            for ((p, q), x) in pairs.zip(v) {
                if !x.is_finite() {
                    return None;
                }
                dst.push(json!([p, q, x]));
            }
        }
    }
    Some(out)
}

pub(super) fn retain(
    net: &mut MulticonductorNetwork,
    options: &PlanningLimits,
    provenance: &mut Provenance,
) -> Result<(), EngineError> {
    if provenance.planning.buses.is_empty() {
        return Ok(());
    }
    let roles = net.terminal_conventions().cloned();
    for b in net.buses_mut() {
        let Some(limits) = provenance.planning.buses.get(&b.id) else {
            continue;
        };
        if ["pmd_vm_pair_lb", "pmd_vm_pair_ub", "pmd_pair_voltage_scale"]
            .iter()
            .any(|k| b.extras.contains_key(*k))
        {
            if options.buses.contains_key(&b.id) {
                return Err(invalid(format!(
                    "bus {} already has retained PMD voltage pairs",
                    b.id
                )));
            }
            continue;
        }
        let Some([lb, ub]) = rows(b, roles.as_ref(), limits) else {
            continue;
        };
        b.extras.insert("pmd_vm_pair_lb".into(), Value::Array(lb));
        b.extras.insert("pmd_vm_pair_ub".into(), Value::Array(ub));
        b.extras.insert("pmd_pair_voltage_scale".into(), json!(1.0));
        b.vpn_min = None;
        b.vpn_max = None;
        b.vpp_min = None;
        b.vpp_max = None;
        provenance.pmd_pair_buses.push(b.id.clone());
    }
    Ok(())
}
