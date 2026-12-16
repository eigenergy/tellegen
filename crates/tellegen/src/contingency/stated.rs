//! Recover active terminal powers at the physical bus voltages in a study.
//! Only synthetic star voltages and retained tie transfers are inferred.
//! Inspect the residual before using this operating point for a DC study.

use powerio::IndexedNetwork;
use powerio_tx::union_find::UnionFind;

use super::error::{invalid, Result};
use super::pi::{pi_branches, radians, zero_z_lines, AcBranches};
use super::DcModel;

/// Per-unit active powers in dense branch order. Both signs point into
/// the branch, so their sum is the active loss.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct StatedFlows {
    pub from: Vec<f64>,
    pub to: Vec<f64>,
    pub check: StatedCheck,
}

/// Reconstruction counts and the largest remaining active imbalance.
#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct StatedCheck {
    /// Transfers recovered by balancing a tree of closed ties.
    pub ties: usize,
    /// Dense columns closing a tie cycle. Their series transfer is set
    /// to zero because bus balances alone cannot determine it.
    pub loop_ties: Vec<usize>,
    /// Star points reconstructed by current balance.
    pub star_points: usize,
    /// Dense bus index and signed per-unit mismatch with largest magnitude.
    /// Positive means the network draws more than the stated injection.
    pub worst: Option<(usize, f64)>,
}

impl StatedFlows {
    /// Through power in the from-to direction after splitting loss evenly.
    pub fn midpoint(&self) -> Vec<f64> {
        self.from
            .iter()
            .zip(&self.to)
            .map(|(f, t)| 0.5 * f - 0.5 * t)
            .collect()
    }

    /// Withdraw half of each loss at each endpoint, in dense bus order.
    /// Use the same model that produced these flows.
    pub fn loss_withdrawal(&self, model: &DcModel) -> Vec<f64> {
        let mut out = vec![0.; model.n];
        for e in 0..model.m {
            let half = 0.5 * self.from[e] + 0.5 * self.to[e];
            out[model.br_from[e]] += half;
            out[model.br_to[e]] += half;
        }
        out
    }
}

/// Evaluate the stored operating point without redispatch or an AC solve.
/// Use [`StatedCheck::worst`] to check its active balance, including at
/// the reference bus. Changing a switch leaves physical voltages fixed.
pub fn stated_flows(model: &DcModel) -> Result<StatedFlows> {
    let branches = pi_branches(model)?;
    let volts = stated_voltages(model, &branches)?;
    let ties = zero_z_lines(model);
    let power = branches.flows(&volts.vm, &volts.va, &branches.tap, &branches.shift, |e| {
        model.sw[e] > 0. && !ties[e]
    })?;
    let mut flows = StatedFlows {
        from: power.pf,
        to: power.pt,
        check: StatedCheck {
            star_points: volts.star_points,
            ..Default::default()
        },
    };
    let injection = stated_injection(model, &branches, &volts.vm)?;
    if ties.contains(&true) {
        recover_ties(model, &branches, &volts.vm, &ties, &injection, &mut flows);
    }
    let mismatch = balance(model, &injection, &flows);
    for (k, &p) in mismatch.iter().enumerate().filter(|(k, _)| model.live[*k]) {
        if !p.is_finite() {
            return Err(invalid(format!(
                "nonfinite stated balance at bus {}",
                model.bus_ids[k]
            )));
        }
        if flows.check.worst.is_none_or(|(_, old)| p.abs() > old.abs()) {
            flows.check.worst = Some((k, p));
        }
    }
    Ok(flows)
}

struct StatedVoltages {
    vm: Vec<f64>,
    va: Vec<f64>,
    star_points: usize,
}

pub(crate) fn magnitudes(model: &DcModel) -> Result<Vec<f64>> {
    let branches = pi_branches(model)?;
    Ok(stated_voltages(model, &branches)?.vm)
}

fn stated_voltages(model: &DcModel, branches: &AcBranches) -> Result<StatedVoltages> {
    if model.sw.len() != model.m || model.sw.iter().any(|&s| s != 0. && s != 1.) {
        return Err(invalid("each branch must be closed (1) or open (0)"));
    }
    let mut vm = vec![1.; model.n];
    let mut va = vec![0.; model.n];
    for (k, bus) in model
        .network
        .buses()
        .iter()
        .take(model.n_source_buses)
        .enumerate()
    {
        if !model.live[k] {
            continue;
        }
        if !(bus.vm > 0. && bus.vm.is_finite() && bus.va.is_finite()) {
            return Err(invalid(format!(
                "bus {} needs a positive finite voltage magnitude and a finite angle",
                bus.id
            )));
        }
        vm[k] = bus.vm;
        va[k] = radians(&model.network, bus.va);
    }
    // A synthetic star has zero external injection. Its shunt and all
    // closed windings give one complex equation at the star. The voltage
    // stored for that node may be a placeholder or predate an opening.
    let mut star_points = 0;
    for legs in &model.transformer_3w_windings {
        let Some(&first) = legs.first() else { continue };
        let star = model.br_to[first as usize];
        let (mut g, mut b) = (branches.gs[star], branches.bs[star]);
        let (mut ir, mut ii) = (0., 0.);
        let mut scale = g.hypot(b);
        let mut connected = false;
        for &leg in legs {
            let e = leg as usize;
            if model.sw[e] == 0. {
                continue;
            }
            connected = true;
            let bus = model.br_from[e];
            let [_, _, transfer, own] = branches.columns().calc_branch_admittance(e);
            let (sin, cos) = va[bus].sin_cos();
            ir -= vm[bus] * (transfer.re * cos - transfer.im * sin);
            ii -= vm[bus] * (transfer.re * sin + transfer.im * cos);
            g += own.re;
            b += own.im;
            scale += own.norm();
        }
        if !connected {
            // An open transformer draws no current at any terminal.
            vm[star] = 0.;
            continue;
        }
        let norm = g.hypot(b);
        if !norm.is_finite() || norm <= 8. * f64::EPSILON * scale {
            return Err(invalid(format!(
                "singular current balance at star bus {}",
                model.bus_ids[star]
            )));
        }
        // Divide by the diagonal in polar form to avoid squaring its magnitude.
        vm[star] = ir.hypot(ii) / norm;
        let angle = ii.atan2(ir) - b.atan2(g);
        va[star] = angle.sin().atan2(angle.cos());
        if !vm[star].is_finite() || !va[star].is_finite() {
            return Err(invalid(format!(
                "nonfinite voltage at star bus {}",
                model.bus_ids[star]
            )));
        }
        star_points += 1;
    }
    Ok(StatedVoltages {
        vm,
        va,
        star_points,
    })
}

fn stated_injection(model: &DcModel, branches: &AcBranches, vm: &[f64]) -> Result<Vec<f64>> {
    let index = IndexedNetwork::new(&model.network);
    let mut p: Vec<_> = (0..model.n)
        .map(|k| model.hvdc[k] - branches.gs[k] * vm[k] * vm[k])
        .collect();
    for (&bus, &pg) in model.gen_bus.iter().zip(&model.gen_pg) {
        p[bus] += pg;
    }
    for load in model.network.loads().iter().filter(|l| l.in_service) {
        let k = index
            .bus_index(load.bus)
            .ok_or_else(|| invalid(format!("undeclared load bus {}", load.bus)))?;
        let power = load.calc_power_at(vm[k], model.bus_kv[k]).map_err(|err| {
            invalid(format!(
                "load at bus {} has invalid voltage data. {err}",
                load.bus
            ))
        })?;
        p[k] -= power.p / index.per_unit_base();
    }
    Ok(p)
}

fn balance(model: &DcModel, injection: &[f64], flows: &StatedFlows) -> Vec<f64> {
    let mut mismatch: Vec<_> = injection.iter().map(|p| -p).collect();
    for e in 0..model.m {
        mismatch[model.br_from[e]] += flows.from[e];
        mismatch[model.br_to[e]] += flows.to[e];
    }
    mismatch
}

// Rounded voltage angles on short ties can swamp their actual transfers.
// Recover only the series part from active balance. Retain any terminal
// charging, including on the tie that closes a cycle.
fn recover_ties(
    model: &DcModel,
    branches: &AcBranches,
    vm: &[f64],
    ties: &[bool],
    injection: &[f64],
    flows: &mut StatedFlows,
) {
    let mut sets = UnionFind::new(model.n);
    let mut adjacent = vec![Vec::new(); model.n];
    for (e, &tie) in ties.iter().enumerate() {
        if !tie || model.sw[e] == 0. {
            continue;
        }
        let (f, t) = (model.br_from[e], model.br_to[e]);
        flows.from[e] = branches.g_fr[e] * vm[f] * vm[f];
        flows.to[e] = branches.columns().g_to[e] * vm[t] * vm[t];
        if sets.union(f, t) {
            adjacent[f].push((e, t));
            adjacent[t].push((e, f));
            flows.check.ties += 1;
        } else {
            flows.check.loop_ties.push(e);
        }
    }
    let mut mismatch = balance(model, injection, flows);
    let mut seen = vec![false; model.n];
    let mut order = Vec::new();
    // Leave a group imbalance at the reference, or at its first dense
    // row if the group contains no reference. Process leaves first.
    for root in std::iter::once(model.ref_bus).chain(0..model.n) {
        if seen[root] || adjacent[root].is_empty() {
            continue;
        }
        seen[root] = true;
        let mut stack = vec![root];
        while let Some(at) = stack.pop() {
            for &(e, far) in &adjacent[at] {
                if seen[far] {
                    continue;
                }
                seen[far] = true;
                order.push((far, e, at));
                stack.push(far);
            }
        }
    }
    for (child, e, parent) in order.into_iter().rev() {
        let transfer = if model.br_to[e] == child {
            mismatch[child]
        } else {
            -mismatch[child]
        };
        flows.from[e] += transfer;
        flows.to[e] -= transfer;
        mismatch[parent] += mismatch[child];
    }
}

#[cfg(test)]
mod tests;
