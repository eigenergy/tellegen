//! Choose representative bus angles for soft branch-difference limits.
//! Every integer turn preserves terminal powers, but can change the penalty.

use super::{
    positive_violation, AcOpfPreparation, AcOpfRows, CanonicalAcOpfModel, SoftColumns, INF,
};
use std::collections::{BTreeMap, VecDeque};
use std::f64::consts::{PI, TAU};

/// Restrict only a forest, so every phasor state still has a representative
/// even with a full turn of phase shift around a transformer loop. Prefer to
/// cut a loop where an extra turn costs least at the no-load phase shifts.
pub(super) fn slack_caps(
    prep: &AcOpfPreparation,
    rows: &AcOpfRows,
    start: Option<&[f64]>,
) -> Vec<f64> {
    let b = &prep.branches;
    let mut sets = powerio_tx::union_find::UnionFind::new(prep.n_buses);
    let mut refs = prep.reference_buses.iter().copied();
    if let Some(first) = refs.next() {
        for other in refs {
            sets.union(first, other);
        }
    }
    let mut candidates = Vec::new();
    for (i, row) in rows.angle_difference.iter().enumerate() {
        let (lo, hi) = (b.angle_min[i], b.angle_max[i]);
        if row.is_some() && hi - lo < TAU {
            let center = 0.5 * (lo + hi);
            let diff = start.map_or(b.shift[i], |va| va[b.from_bus[i]] - va[b.to_bus[i]]);
            if start.is_some() && (diff - center).abs() > PI {
                continue;
            }
            let d = diff - TAU * ((diff - center) / TAU).round();
            let cost = |x| positive_violation(x, lo, hi);
            candidates.push((i, cost(d - TAU).min(cost(d + TAU)) - cost(d)));
        }
    }
    candidates.sort_unstable_by(|&(i, a), &(j, c)| {
        c.total_cmp(&a)
            .then_with(|| b.identities[i].cmp(&b.identities[j]))
    });
    let mut caps = vec![INF; prep.n_branches()];
    for (i, _) in candidates {
        if sets.union(b.from_bus[i], b.to_bus[i]) {
            caps[i] = PI - 0.5 * (b.angle_max[i] - b.angle_min[i]);
        }
    }
    caps
}

/// Lift a wrapped start by integer turns along the selected forest.
/// Start each component at its reference bus when one is present.
pub(super) fn unwrap_angle_start(model: &CanonicalAcOpfModel, soft: &SoftColumns, va: &mut [f64]) {
    let prep = &model.preparation;
    let b = &prep.branches;
    let shift = |i: usize| {
        let mid = 0.5 * (b.angle_min[i] + b.angle_max[i]);
        let diff = va[b.from_bus[i]] - va[b.to_bus[i]];
        ((diff - mid) / TAU).round()
    };
    let angles = soft
        .angle_low
        .iter()
        .enumerate()
        .filter_map(|(i, col)| col.filter(|&k| model.problem.x_u[k] < INF).map(|_| i));
    if !angles.clone().any(|i| shift(i) != 0.0) {
        return;
    }
    let mut edges = vec![Vec::new(); va.len()];
    for i in angles {
        let (f, t) = (b.from_bus[i], b.to_bus[i]);
        let turns = shift(i);
        edges[f].push((t, turns));
        edges[t].push((f, -turns));
    }
    let mut shifts = vec![None; va.len()];
    let mut queue = VecDeque::new();
    for root in prep.reference_buses.iter().copied().chain(0..va.len()) {
        if shifts[root].is_some() {
            continue;
        }
        shifts[root] = Some(0.0);
        queue.push_back((root, 0.0));
        while let Some((i, current)) = queue.pop_front() {
            for &(j, change) in &edges[i] {
                if shifts[j].is_none() {
                    let next = current + change;
                    shifts[j] = Some(next);
                    queue.push_back((j, next));
                }
            }
        }
    }
    for (a, n) in va.iter_mut().zip(shifts) {
        *a += TAU * n.unwrap_or(0.0);
    }
}

#[derive(Default)]
struct Cut {
    gain: f64,
    turns: Vec<f64>,
}

/// Loops can wind more than once. Take improving cuts at initialization,
/// limiting the number of passes to the length of a simple path. Always
/// recheck the returned phasors independently before accepting prices.
pub(super) fn refine_start(
    model: &mut CanonicalAcOpfModel,
    va: &mut [f64],
    control: &super::SolveControl,
) {
    let mut shifted = false;
    for _ in 0..va.len() {
        if control.should_stop().is_some() {
            return;
        }
        let cut = best_cut(model, va);
        if cut.gain <= super::PRIMAL_TOLERANCE {
            break;
        }
        shifted = true;
        for (a, turns) in va.iter_mut().zip(cut.turns) {
            *a += turns * TAU;
        }
    }
    if !shifted {
        return;
    }
    let caps = slack_caps(&model.preparation, &model.rows, Some(va));
    if let Some(soft) = &model.soft {
        for (i, cap) in caps.into_iter().enumerate() {
            for col in [soft.angle_low[i], soft.angle_high[i]]
                .into_iter()
                .flatten()
            {
                model.problem.x_u[col] = cap;
            }
        }
    }
}

pub(super) fn cheaper_turn(model: &CanonicalAcOpfModel, va: &[f64]) -> f64 {
    best_cut(model, va).gain
}

/// A full turn on a subset of buses changes only the cut edges. For each
/// directed edge let h(d) be its angular excess. The discrete slopes
/// [h(d)-h(d-τ), h(d+τ)-h(d)] bound the cost of a turn in either direction.
/// A circulation within these intervals certifies minimal excess over all
/// equivalent angles by convexity. Any unsent flow gives the improvement
/// attainable by shifting one side of a minimum cut by a turn.
fn best_cut(model: &CanonicalAcOpfModel, va: &[f64]) -> Cut {
    let Some(soft) = model.soft.as_ref() else {
        return Cut::default();
    };
    let prep = &model.preparation;
    let b = &prep.branches;
    let edges = soft.angle_low.iter().enumerate().filter_map(|(i, col)| {
        let _ = col.as_ref()?;
        let (f, t) = (b.from_bus[i], b.to_bus[i]);
        let d = va[f] - va[t];
        let cost = |x| positive_violation(x, b.angle_min[i], b.angle_max[i]);
        let h = cost(d);
        Some((f, t, h - cost(d - TAU), cost(d + TAU) - h))
    });
    // Zero is already a circulation whenever each difference is nearest
    // its own band. No allocation or flow search on that common path.
    if edges
        .clone()
        .all(|(_, _, low, high)| low <= 0.0 && high >= 0.0)
    {
        return Cut::default();
    }
    unsent_flow(va.len(), prep.reference_buses.iter().copied(), edges)
}

fn unsent_flow(
    n: usize,
    references: impl Iterator<Item = usize>,
    edges: impl Iterator<Item = (usize, usize, f64, f64)>,
) -> Cut {
    // Contract references so that no admissible cut can separate them.
    let mut representative: Vec<_> = (0..n).collect();
    let mut refs = references;
    let anchor = refs.next();
    if let Some(first) = anchor {
        for bus in refs {
            representative[bus] = first;
        }
    }
    let (source, sink) = (n, n + 1);
    let mut graph = vec![BTreeMap::<usize, f64>::new(); n + 2];
    let mut balance = vec![0.0; n];
    for (i, j, low, high) in edges {
        let (from, to) = (representative[i], representative[j]);
        if from == to {
            continue;
        }
        let initial = low.max(0.0).min(high);
        balance[from] -= initial;
        balance[to] += initial;
        *graph[from].entry(to).or_default() += high - initial;
        *graph[to].entry(from).or_default() += initial - low;
    }
    for (i, value) in balance.into_iter().enumerate() {
        if value > 0.0 {
            graph[source].insert(i, value);
        } else if value < 0.0 {
            graph[i].insert(sink, -value);
        }
    }
    let mut parent = vec![usize::MAX; n + 2];
    let mut queue = VecDeque::new();
    loop {
        parent.fill(usize::MAX);
        parent[source] = source;
        queue.clear();
        queue.push_back(source);
        while let Some(i) = queue.pop_front() {
            for (&j, &capacity) in &graph[i] {
                if capacity > 1e-12 && parent[j] == usize::MAX {
                    parent[j] = i;
                    queue.push_back(j);
                }
            }
            if parent[sink] != usize::MAX {
                break;
            }
        }
        if parent[sink] == usize::MAX {
            let gain = graph[source].values().sum();
            let reachable = |i: usize| f64::from(parent[i] != usize::MAX);
            let offset = anchor.map_or(0.0, reachable);
            let turns = representative
                .into_iter()
                .map(|i| reachable(i) - offset)
                .collect();
            return Cut { gain, turns };
        }
        let mut delta = f64::INFINITY;
        let mut j = sink;
        while j != source {
            let i = parent[j];
            delta = delta.min(graph[i][&j]);
            j = i;
        }
        j = sink;
        while j != source {
            let i = parent[j];
            *graph[i].entry(j).or_default() -= delta;
            *graph[j].entry(i).or_default() += delta;
            j = i;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn circulation_matches_exhaustive_turns_in_meshed_networks() {
        // Directed edges, parallel circuits, two references, and a cut
        // involving several buses for which no single-bus move suffices.
        let pairs = [
            (0, 1),
            (1, 2),
            (2, 3),
            (3, 0),
            (2, 0),
            (1, 0),
            (3, 4),
            (4, 1),
        ];
        for seed in 0..128 {
            let edges: Vec<_> = pairs
                .iter()
                .enumerate()
                .map(|(k, &(i, j))| {
                    let d = ((37 * seed + 9 * k * k + 13 * k * seed) % 91) as f64 / 4.0 - 11.0;
                    let h = |x| positive_violation(x, -0.7, 0.2);
                    (i, j, h(d) - h(d - TAU), h(d + TAU) - h(d))
                })
                .collect();
            for refs in [vec![0], vec![0, 4]] {
                let cut = unsent_flow(5, refs.iter().copied(), edges.iter().copied());
                assert!(refs.iter().all(|&i| cut.turns[i] == 0.0));
                let gain = cut.gain;
                let measured: f64 = edges
                    .iter()
                    .map(|&(i, j, lo, hi)| {
                        let k = cut.turns[i] - cut.turns[j];
                        if k > 0.0 {
                            -hi
                        } else if k < 0.0 {
                            lo
                        } else {
                            0.0
                        }
                    })
                    .sum();
                assert!((gain - measured).abs() < 1e-9);
                let best = (0..32_u32)
                    .filter(|&mask| refs.iter().all(|&i| (mask >> i) & 1 == mask & 1))
                    .map(|mask| {
                        edges
                            .iter()
                            .map(|&(i, j, lo, hi)| match ((mask >> i) & 1, (mask >> j) & 1) {
                                (1, 0) => -hi,
                                (0, 1) => lo,
                                _ => 0.0,
                            })
                            .sum::<f64>()
                    })
                    .fold(0.0_f64, f64::max);
                assert!((best - gain).abs() < 1e-8, "{seed}: {gain} vs {best}");
            }
        }
    }
}
