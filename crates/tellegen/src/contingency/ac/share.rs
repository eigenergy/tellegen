//! Reactive output sharing. The leader supplies the residual requirement.
//! Followers contribute fixed injections until the next sharing round.

use crate::contingency::ac::controls::{requirement, QLimit, NO_SHUNT};
use crate::contingency::ac::model::{AcModel, C};
use crate::contingency::ac::newton::{AcState, Aux};

pub(crate) use super::model::ORPHAN;

pub(crate) fn leads(state: &AcState, l: usize) -> bool {
    (state.hold[l].is_some() && state.regulator[l] == NO_SHUNT)
        || matches!(state.aux[l], Aux::Ref { .. })
}

pub(crate) fn allocate(
    model: &AcModel,
    members: &[usize],
    total: f64,
    pg: &[f64],
    limits: bool,
) -> Vec<f64> {
    let gens = &model.gens;
    if members.is_empty() {
        return Vec::new();
    }
    if !model.share_by_rmpct {
        let ranges: Vec<f64> = members
            .iter()
            .map(|&j| gens.qmax[j] - gens.qmin[j])
            .collect();
        let sum: f64 = ranges.iter().sum();
        if !sum.is_finite() && limits {
            // A missing bound cannot supply a finite range weight. Share
            // equally while still honoring the other machines' bounds.
            let lo: Vec<_> = members.iter().map(|&j| gens.qmin[j]).collect();
            let hi: Vec<_> = members.iter().map(|&j| gens.qmax[j]).collect();
            return waterfill(&vec![1.; members.len()], &lo, &hi, total);
        }
        if !(sum.is_finite() && sum > 0.0) {
            return vec![total / members.len() as f64; members.len()];
        }
        let lo: f64 = members.iter().map(|&j| gens.qmin[j]).sum();
        return members
            .iter()
            .zip(&ranges)
            .map(|(&j, r)| gens.qmin[j] + (total - lo) * r / sum)
            .collect();
    }
    let bound = |j: usize| -> (f64, f64) {
        if limits {
            (gens.qmin[j], gens.qmax[j])
        } else {
            (f64::NEG_INFINITY, f64::INFINITY)
        }
    };
    let plants = plants_of(model, members);
    let w: Vec<f64> = plants.iter().map(|js| plant_rmpct(model, js)).collect();
    let lo: Vec<f64> = plants
        .iter()
        .map(|js| js.iter().map(|&j| bound(j).0).sum())
        .collect();
    let hi: Vec<f64> = plants
        .iter()
        .map(|js| js.iter().map(|&j| bound(j).1).sum())
        .collect();
    let parts = waterfill(&w, &lo, &hi, total);
    let mut out = vec![0.0; members.len()];
    for (js, part) in plants.iter().zip(parts) {
        let p: Vec<f64> = js.iter().map(|&j| pg[j].max(0.0)).collect();
        let w: Vec<f64> = if p.iter().sum::<f64>() > NO_OUTPUT {
            p
        } else {
            js.iter().map(|&j| gens.mbase[j]).collect()
        };
        let lo: Vec<f64> = js.iter().map(|&j| bound(j).0).collect();
        let hi: Vec<f64> = js.iter().map(|&j| bound(j).1).collect();
        let mut q = waterfill(&w, &lo, &hi, part);
        if w.contains(&0.) {
            // Zero-MW units receive no initial share. If the running
            // machines saturate, split the remaining plant requirement
            // among those units by machine base, just as at zero total MW.
            let residual = part - q.iter().sum::<f64>();
            if residual.abs() > 1e-12 * part.abs().max(1.) {
                let spare: Vec<_> = w
                    .iter()
                    .enumerate()
                    .filter_map(|(i, &v)| (v == 0.).then_some(i))
                    .collect();
                let weights: Vec<_> = spare.iter().map(|&i| gens.mbase[js[i]]).collect();
                let min: Vec<_> = spare.iter().map(|&i| lo[i]).collect();
                let max: Vec<_> = spare.iter().map(|&i| hi[i]).collect();
                let need = residual + spare.iter().map(|&i| q[i]).sum::<f64>();
                for (i, assigned) in spare.into_iter().zip(waterfill(&weights, &min, &max, need)) {
                    q[i] = assigned;
                }
            }
        }
        for (&j, q) in js.iter().zip(q) {
            let i = members.iter().position(|&m| m == j).expect("a member");
            out[i] = q;
        }
    }
    out
}

const NO_OUTPUT: f64 = 1e-9;

fn plants_of(model: &AcModel, members: &[usize]) -> Vec<Vec<usize>> {
    let mut plants: Vec<(usize, Vec<usize>)> = Vec::new();
    for &j in members {
        let bus = model.gens.bus[j];
        match plants.iter_mut().find(|p| p.0 == bus) {
            Some(p) => p.1.push(j),
            None => plants.push((bus, vec![j])),
        }
    }
    plants.into_iter().map(|p| p.1).collect()
}

pub(crate) fn plant_rmpct(model: &AcModel, machines: &[usize]) -> f64 {
    machines
        .iter()
        .map(|&j| model.gens.weight(j, true))
        .fold(0.0, f64::max)
}

pub(crate) fn waterfill(w: &[f64], lo: &[f64], hi: &[f64], total: f64) -> Vec<f64> {
    let mut w = w.to_vec();
    if w.iter().sum::<f64>() <= 0.0 {
        w.fill(1.0);
    }
    let wsum: f64 = w.iter().sum();
    let (lo_sum, hi_sum): (f64, f64) = (lo.iter().sum(), hi.iter().sum());
    if total >= hi_sum {
        return (0..w.len())
            .map(|i| hi[i] + (total - hi_sum) * w[i] / wsum)
            .collect();
    }
    if total <= lo_sum {
        return (0..w.len())
            .map(|i| lo[i] + (total - lo_sum) * w[i] / wsum)
            .collect();
    }

    let f = |lambda: f64| -> f64 {
        (0..w.len())
            .map(|i| (lambda * w[i]).clamp(lo[i], hi[i]))
            .sum()
    };
    let mut points: Vec<f64> = (0..w.len())
        .filter(|&i| w[i] > 0.0)
        .flat_map(|i| [lo[i] / w[i], hi[i] / w[i]])
        .filter(|p| p.is_finite())
        .collect();
    points.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    points.dedup();

    let slope_below: f64 = (0..w.len())
        .filter(|&i| lo[i] == f64::NEG_INFINITY)
        .map(|i| w[i])
        .sum();
    let slope_above: f64 = (0..w.len())
        .filter(|&i| hi[i] == f64::INFINITY)
        .map(|i| w[i])
        .sum();
    let lambda = if points.is_empty() {
        total / wsum
    } else {
        let at: Vec<f64> = points.iter().map(|&p| f(p)).collect();
        match at.iter().position(|&v| v >= total) {
            Some(0) => {
                let p = points[0];
                if slope_below > 0.0 {
                    p - (at[0] - total) / slope_below
                } else {
                    p
                }
            }
            Some(i) => {
                let (a, b) = (points[i - 1], points[i]);
                let (fa, fb) = (at[i - 1], at[i]);
                if fb > fa {
                    a + (total - fa) * (b - a) / (fb - fa)
                } else {
                    a
                }
            }
            None => {
                let last = points.len() - 1;
                let p = points[last];
                if slope_above > 0.0 {
                    p + (total - at[last]) / slope_above
                } else {
                    p
                }
            }
        }
    };
    (0..w.len())
        .map(|i| (lambda * w[i]).clamp(lo[i], hi[i]))
        .collect()
}

pub(crate) fn groups(model: &AcModel, state: &AcState) -> Vec<(usize, Vec<usize>)> {
    let mut by_lead: std::collections::BTreeMap<usize, Vec<usize>> = Default::default();
    for j in 0..model.gens.len() {
        let l = state.lead[j] as usize;
        if state.gen_on[j] && l < model.dc.n && leads(state, l) {
            by_lead.entry(l).or_default().push(j);
        }
    }
    by_lead.into_iter().collect()
}

pub(crate) fn share_stated(model: &AcModel, state: &mut AcState) {
    state.share_x.fill(f64::NAN);
    state.share_prev.fill(None);
    for (l, members) in groups(model, state) {
        let total: f64 = members.iter().map(|&j| model.gens.qg[j]).sum();
        for (&j, q) in members
            .iter()
            .zip(allocate(model, &members, total, &state.gen_p, true))
        {
            state.assigned[j] = q;
        }
        state.share_x[l] = total;
    }
}

pub(crate) fn pin_followers(model: &AcModel, state: &mut AcState, l: usize, limit: QLimit) -> bool {
    let mut changed = false;
    for j in 0..model.gens.len() {
        if !state.gen_on[j] || state.lead[j] as usize != l || model.gens.bus[j] == l {
            continue;
        }
        let q = match limit {
            QLimit::Max => model.gens.qmax[j],
            QLimit::Min => model.gens.qmin[j],
            QLimit::Free => continue,
        };
        if state.assigned[j] != q {
            state.assigned[j] = q;
            changed = true;
        }
    }
    changed
}

pub(crate) fn restore_followers(model: &AcModel, state: &mut AcState, s: &[C], l: usize) -> bool {
    let Some((_, members)) = groups(model, state).into_iter().find(|g| g.0 == l) else {
        return false;
    };
    let followers: f64 = members
        .iter()
        .filter(|&&j| model.gens.bus[j] != l)
        .map(|&j| state.assigned[j])
        .sum();
    let x = requirement(model, state, s, l) + followers;
    if !x.is_finite() {
        return false;
    }
    state.share_x[l] = x;
    let mut changed = false;
    for (&j, q) in members
        .iter()
        .zip(allocate(model, &members, x, &state.gen_p, true))
    {
        if model.gens.bus[j] == l {
            continue;
        }
        let q = q.clamp(model.gens.qmin[j], model.gens.qmax[j]);
        if q != state.assigned[j] {
            state.assigned[j] = q;
            changed = true;
        }
    }
    changed
}

pub(crate) fn reshare(model: &AcModel, state: &mut AcState, s: &[C], tol: f64) -> bool {
    let (mut changed, accelerated) = share_pass(model, state, s, tol);
    if !changed && accelerated {
        // A secant step can stall against a follower's limit. Confirm
        // the split using actual group outputs before declaring it settled.
        state.share_prev.fill(None);
        changed = share_pass(model, state, s, tol).0;
    }
    if changed {
        state.refresh_injections(model);
    }
    changed
}

fn share_pass(model: &AcModel, state: &mut AcState, s: &[C], tol: f64) -> (bool, bool) {
    let mut changed = false;
    let mut accelerated = false;
    for (l, members) in groups(model, state) {
        let reference = matches!(state.aux[l], Aux::Ref { .. });
        if !reference && state.limit[l] != QLimit::Free {
            continue;
        }
        if members.iter().all(|&j| model.gens.bus[j] == l) {
            continue;
        }
        let followers: f64 = members
            .iter()
            .filter(|&&j| model.gens.bus[j] != l)
            .map(|&j| state.assigned[j])
            .sum();
        let given = requirement(model, state, s, l) + followers;
        let (x, r) = (state.share_x[l], given - state.share_x[l]);
        let total = next_total(x, given, state.share_prev[l]);
        accelerated |= total != given;
        state.share_prev[l] = r.is_finite().then_some((x, r));
        state.share_x[l] = total;
        for (&j, q) in
            members
                .iter()
                .zip(allocate(model, &members, total, &state.gen_p, state.limits))
        {
            if model.gens.bus[j] == l {
                continue;
            }

            let q = if state.limits {
                q.clamp(model.gens.qmin[j], model.gens.qmax[j])
            } else {
                q
            };
            if (q - state.assigned[j]).abs() > tol {
                state.assigned[j] = q;
                changed = true;
            }
        }
    }
    (changed, accelerated)
}

fn next_total(x: f64, given: f64, prev: Option<(f64, f64)>) -> f64 {
    let r = given - x;
    let Some((x0, r0)) = prev else {
        return given;
    };
    if !r.is_finite() || (r - r0).abs() <= 1e-12 * r.abs().max(r0.abs()).max(1.0) {
        return given;
    }
    let step = x - r * (x - x0) / (r - r0);
    if !step.is_finite() || (step - x).abs() > 10.0 * r.abs() {
        return given;
    }
    step
}

#[test]
fn the_sharing_secant_requires_a_resolved_finite_slope_and_a_bounded_step() {
    use super::tests::near;
    let propose = |prev| next_total(1., 1.125, prev);
    // Residual r = 0.625 - x/2 is zero at 1.25.
    near(propose(Some((0.5, 0.375))), 1.25);
    for prev in [
        None,
        Some((0., 0.125)),
        Some((0., 0.125 + 1e-13)),
        Some((0., 0.126)),
        Some((f64::INFINITY, 0.375)),
        Some((0.5, f64::NAN)),
    ] {
        near(propose(prev), 1.125);
    }
}
