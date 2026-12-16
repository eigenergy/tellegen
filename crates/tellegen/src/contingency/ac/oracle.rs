//! Rebuild an outage from the typed study and solve it without a base factor.
//!
//! Reusing the prepared branch models preserves winding identity, terminal
//! shunts and tap correction tables. The outage gets fresh sparse storage,
//! a full admittance assembly, and an independent connectivity traversal.

use super::controls::{QLimit, NO_SHUNT, PINNED};
use super::engine::{control_moves, detail_rows, limit_rows, AcContingencyDetail, AcScreener};
use super::limits::beyond_rows;
use super::newton::{self, AcState, AcWorkspace, Aux, PfStatus};
use super::report::AcResult;
use super::screen::{AcCase, AcScreenOptions};
use super::system::{admittance, AcSystem};
use super::AcModel;
use crate::contingency::error::{invalid, Result};
use crate::contingency::report::{IslandPolicy, OutageStatus};

pub(crate) fn brute_force(
    screener: &AcScreener,
    case: &AcCase<'_>,
    opts: &AcScreenOptions,
) -> Result<AcContingencyDetail> {
    opts.pf.validate()?;
    let (original, _, _, base) = screener.parts();
    let mut model = original.clone();
    let mut state = base.clone();
    apply_actions(&mut model, &mut state, case)?;
    let dc = &model.dc;
    let disconnected = disconnected(&model, &state);
    let mut result = unsolved(OutageStatus::SplitsNetwork);
    let count = disconnected[..model.n_source_buses]
        .iter()
        .filter(|&&cut| cut)
        .count();
    if count > 0 && opts.islands == IslandPolicy::Report {
        return Ok(AcContingencyDetail::unsolved(dc.bus_numbering(), result));
    }
    remove_island(&model, &mut state, &disconnected, &mut result);
    let live = dc.live[..model.n_source_buses]
        .iter()
        .filter(|&&v| v)
        .count();
    if count > live / 2 {
        result.status = OutageStatus::SystemLoss;
        return Ok(AcContingencyDetail::unsolved(dc.bus_numbering(), result));
    }

    // Start at the same solved control positions. Stamp every surviving
    // terminal block directly, even for parallel and coupled windings.
    let sys = AcSystem::new(&model, &[])?;
    (state.g, state.b) = admittance(
        &sys,
        &model,
        &state.closed,
        &state.tap,
        &state.shift,
        &state.gs,
        &state.bs,
    );
    state.regroup(&model);
    state.refresh_injections(&model);
    state.forget_device_records();
    for flip in &mut state.flips {
        if *flip != PINNED {
            *flip = 0;
        }
    }
    let mut work = AcWorkspace::new(&sys);
    let outcome = newton::solve(&sys, &model, &mut state, &mut work, &opts.pf);
    result.iterations = outcome.iterations;
    let residual = outcome.max_mismatch * dc.base_mva;
    result.max_mismatch_mva = residual.is_finite().then_some(residual);
    result.unsettled = outcome.unsettled.caps();
    let valid = state.aux.iter().enumerate().all(|(k, aux)| {
        matches!(aux, Aux::Dead { .. })
            || (state.vm[k].is_finite() && state.vm[k] > 0. && state.va[k].is_finite())
    });
    if outcome.status != PfStatus::Converged
        || !valid
        || !residual.is_finite()
        || outcome.max_mismatch > opts.pf.tolerance
    {
        result.status = OutageStatus::NotConverged;
        return Ok(AcContingencyDetail::unsolved(dc.bus_numbering(), result));
    }
    result.status = if count == 0 {
        OutageStatus::Screened
    } else {
        OutageStatus::IslandDropped
    };
    result.controls_settled = result.unsettled.is_empty();
    let (flows, voltages) = detail_rows(&model, &state, opts);
    let online = (0..dc.m).filter(|&e| {
        state.closed[e]
            && !matches!(state.aux[dc.br_from[e]], Aux::Dead { .. })
            && !matches!(state.aux[dc.br_to[e]], Aux::Dead { .. })
    });
    for (e, row) in online.zip(&flows) {
        if let Some(value) = row.loading {
            if opts.monitors_branch(&model, e) && result.worst_loading.is_none_or(|w| value > w) {
                result.worst_loading = Some(value);
                result.worst_line = Some(row.branch);
            }
        }
    }
    for k in 0..model.n_source_buses {
        if matches!(state.aux[k], Aux::Dead { .. })
            || !opts.monitors_bus(&model, k)
            || case.quiet_buses.contains(&(k as u32))
        {
            continue;
        }
        let v = state.vm[k];
        if result.vmin.is_none_or(|old| v < old) {
            result.vmin = Some(v);
            result.vmin_bus = Some(dc.report_bus(k));
        }
        if result.vmax.is_none_or(|old| v > old) {
            result.vmax = Some(v);
            result.vmax_bus = Some(dc.report_bus(k));
        }
    }
    Ok(AcContingencyDetail {
        bus_numbering: dc.bus_numbering(),
        result,
        flows,
        voltages,
        at_limits: limit_rows(&model, &state),
        beyond_limits: beyond_rows(&model, &sys, &state, opts.pf.tolerance),
        moves: control_moves(&model, base, &state),
    })
}

fn apply_actions(model: &mut AcModel, state: &mut AcState, case: &AcCase<'_>) -> Result<()> {
    let dc = &model.dc;
    for &e in case.branches {
        state.closed[e as usize] = false;
    }
    for &j in case.generators {
        state.gen_on[j as usize] = false;
    }
    for &row in case.added {
        let j = model
            .gens
            .at_row(row as usize)
            .ok_or_else(|| invalid(format!("missing returning generator row {}", row + 1)))?;
        state.gen_on[j] = true;
    }

    // Fold the requested changes into the copied load curves themselves.
    // A positive bus injection reduces demand. ZIP edits already have
    // the load sign and are evaluated at every Newton iterate.
    for &(k, dp, dq) in case.bus_changes {
        model.buses.p_load[k as usize][0] -= dp;
        model.buses.q_load[k as usize][0] -= dq;
    }
    for &(k, dp, dq) in case.zip_changes {
        let k = k as usize;
        model.buses.p_load[k][1] += dp[0];
        model.buses.p_load[k][2] += dp[1];
        model.buses.q_load[k][1] += dq[0];
        model.buses.q_load[k][2] += dq[1];
    }

    // Reconstruct the diagonal from the physical shunts and the operating
    // susceptance of each regulator. Fixed shunts retain their typed units.
    state.gs.clone_from(&model.buses.gs);
    state.bs.clone_from(&model.buses.bs);
    for (d, shunt) in model.switched_shunts.iter().enumerate() {
        let k = shunt.bus as usize;
        state.bs[k] -= shunt.b0;
        if case.shunt_rows.contains(&shunt.row) {
            state.shunt_on[d] = false;
            state.shunt_b[d] = 0.;
            if state.regulator[k] == d as u32 {
                state.regulator[k] = NO_SHUNT;
                state.aux[k] = Aux::Q;
                state.hold[k] = None;
                state.limit[k] = QLimit::Free;
            }
        }
        if state.shunt_on[d] {
            state.bs[k] += state.shunt_b[d];
        }
    }
    let unit = if dc.network.is_normalized() {
        1.
    } else {
        dc.base_mva
    };
    for (row, shunt) in dc.network.shunts().iter().enumerate() {
        if !shunt.in_service || !case.shunt_rows.contains(&(row as u32)) {
            continue;
        }
        let k = dc
            .bus_ids
            .iter()
            .position(|&id| id == shunt.bus.0)
            .ok_or_else(|| invalid(format!("missing bus for shunt row {}", row + 1)))?;
        state.gs[k] -= shunt.g / unit;
        if !model.switched_shunts.iter().any(|s| s.row as usize == row) {
            state.bs[k] -= shunt.b / unit;
        }
    }
    Ok(())
}

// Walk physical connections directly. An initially dead bus never enters
// the disconnected count, even in a multiple-branch event.
fn disconnected(model: &AcModel, state: &AcState) -> Vec<bool> {
    let dc = &model.dc;
    let mut neighbors = vec![Vec::new(); dc.n];
    for (e, &closed) in state.closed.iter().enumerate() {
        if closed {
            let (f, t) = (dc.br_from[e], dc.br_to[e]);
            neighbors[f].push(t);
            neighbors[t].push(f);
        }
    }
    let mut cut: Vec<bool> = state
        .aux
        .iter()
        .map(|a| !matches!(a, Aux::Dead { .. }))
        .collect();
    let mut stack = vec![dc.ref_bus];
    cut[dc.ref_bus] = false;
    while let Some(bus) = stack.pop() {
        for &next in &neighbors[bus] {
            if cut[next] {
                stack.push(next);
                cut[next] = false;
            }
        }
    }
    cut
}

fn remove_island(model: &AcModel, state: &mut AcState, cut: &[bool], result: &mut AcResult) {
    let dc = &model.dc;
    let mut stars = 0;
    let (mut p, mut q) = (0., 0.);
    for (k, &dead) in cut.iter().enumerate() {
        if dead {
            if model.is_star_bus(k) {
                stars += 1;
            } else {
                result.island_bus_ids.push(dc.report_bus(k));
            }
            let v = state.vm[k];
            let load = |c: [f64; 3]| c[0] + v * (c[1] + v * c[2]);
            p += load(state.p_load(model, k)) - state.p_change[k];
            q += load(state.q_load(model, k)) - state.q_change[k];
            state.aux[k] = Aux::Dead {
                va: state.va[k],
                vm: v,
            };
            state.regulator[k] = NO_SHUNT;
            state.hold[k] = None;
            state.limit[k] = QLimit::Free;
        } else if state.hold[k].is_some_and(|(target, _)| cut[target as usize]) {
            let vs = state.vm[k];
            state.hold[k] = Some((k as u32, vs));
            if matches!(state.aux[k], Aux::Hold { .. }) {
                state.aux[k] = Aux::Hold { bus: k as u32, vs };
            }
        }
    }
    for (j, &bus) in model.gens.bus.iter().enumerate() {
        if state.gen_on[j] && cut[bus] {
            state.gen_on[j] = false;
            p -= state.gen_p[j];
            q -= model.gens.qg[j];
        }
    }
    for j in dc.cut_terminals(|b| cut[b]) {
        state.gen_on[j as usize] = false;
    }
    result.island_star_buses = (stars > 0).then_some(stars);
    if !result.island_bus_ids.is_empty() {
        result.island_buses = Some(result.island_bus_ids.len());
        result.island_mw = Some(p * dc.base_mva);
        result.island_mvar = Some(q * dc.base_mva);
    }
}

fn unsolved(status: OutageStatus) -> AcResult {
    AcResult {
        status,
        iterations: 0,
        max_mismatch_mva: None,
        worst_line: None,
        worst_loading: None,
        vmin: None,
        vmin_bus: None,
        vmax: None,
        vmax_bus: None,
        island_buses: None,
        island_mw: None,
        island_mvar: None,
        island_bus_ids: Vec::new(),
        island_star_buses: None,
        controls_settled: false,
        unsettled: Vec::new(),
    }
}

#[cfg(test)]
mod tests;
