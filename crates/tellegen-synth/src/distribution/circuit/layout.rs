//! Index the requested tree only. A tap's position in this vector is also
//! the index of its incoming span plus one (index zero is the station tap).
use std::collections::{BTreeMap, BTreeSet};

use super::distance;
use crate::distribution::{Feeder, Plan, Point, Station, PRIMARY_KV};
use crate::geom::{meridian_scale, wrap_lon, KM_PER_DEGREE};
use crate::rng::{Stream, StreamTag};
use crate::SynthError::{self, InvalidRequest};

pub(super) const MAX_CUSTOMERS: usize = 6;
pub(super) const MAX_SPLIT_KW: f64 = 30.0;
pub(super) const MAX_STREET_M: f64 = 60.0;

#[derive(Default)]
pub(super) struct Tap {
    pub vertex: usize,
    pub parent: usize,
    pub phase_kw: [f64; 3],
    customers: Vec<usize>,
    children: usize,
    distance: f64,
    street: Option<usize>,
}

#[derive(Default)]
pub(super) struct Group {
    /// (Tap index, building index), ordered away from the transformer.
    pub members: Vec<(usize, usize)>,
    pub kw: f64,
    /// Zero-based primary phase, or all three phases.
    pub phase: Option<usize>,
    pub balanced: Option<usize>,
    pub sizing_draw: f64,
}

fn valid((lon, lat): Point) -> bool {
    (-180.0..=180.0).contains(&lon) && (-90.0..=90.0).contains(&lat)
}

fn attached((x, y): Point, tap: Point, limit_m: f64) -> bool {
    // Match the planner's local projection, 10 cm endpoint snap and mm cut keys.
    let dx = wrap_lon(tap.0 - x) * meridian_scale(y, 1e-6);
    valid((x, y)) && dx.hypot(tap.1 - y) * KM_PER_DEGREE * 1000. <= limit_m + 0.101
}

fn index(plan: &Plan, f: &Feeder, station: &Station) -> Result<Vec<Tap>, SynthError> {
    let street_point = |v| {
        plan.vertices
            .get(v)
            .copied()
            .filter(|&p| valid(p))
            .ok_or_else(|| InvalidRequest(format!("invalid street vertex {v}")))
    };
    if !attached(station.position, street_point(station.vertex)?, 1000.)
        || !PRIMARY_KV.contains(&station.primary_kv)
        || station.high_kv.is_some_and(|v| !v.is_finite() || v <= 0.)
        || !station.peak_kw.is_finite()
        || station.peak_kw <= 0.
    {
        return Err(InvalidRequest(
            "invalid station voltage, peak or street attachment".into(),
        ));
    }
    let mut ids = BTreeMap::from([(station.vertex, 0)]);
    let mut taps = vec![Tap {
        vertex: station.vertex,
        ..Default::default()
    }];
    for span in &f.spans {
        let Some(&parent) = ids.get(&span.from) else {
            return Err(InvalidRequest("spans must follow their parents".into()));
        };
        let metres = distance(plan.vertices[span.from], street_point(span.to)?);
        let route = taps[parent].distance + span.length_m;
        if !route.is_finite()
            || span.length_m <= 0.0
            || metres == 0.
            || (metres - span.length_m).abs() > 0.001
            || ids.insert(span.to, taps.len()).is_some()
        {
            return Err(InvalidRequest(format!(
                "invalid street span or repeated tap from {} to {}",
                span.from, span.to
            )));
        }
        taps[parent].children += 1;
        taps.push(Tap {
            vertex: span.to,
            parent,
            distance: route,
            ..Default::default()
        });
    }

    let mut peak = 0.0;
    let mut ways = BTreeSet::new();
    for &i in &f.buildings {
        let b = plan
            .buildings
            .get(i)
            .ok_or_else(|| InvalidRequest(format!("unknown building {i}")))?;
        let Some(&tap) = ids.get(&b.vertex) else {
            return Err(InvalidRequest(format!("unreachable building {i}")));
        };
        if !attached(b.position, plan.vertices[b.vertex], 250.) {
            return Err(InvalidRequest(format!(
                "invalid position or excessive service drop for building {i}"
            )));
        }
        if !ways.insert(b.way)
            || [b.peak_kw, b.floor_m2, b.watts_per_m2]
                .into_iter()
                .any(|x| !x.is_finite() || x <= 0.0)
            || b.levels
                .is_some_and(|levels| !(1.0..=200.0).contains(&levels))
        {
            return Err(InvalidRequest(format!("invalid or repeated building {i}")));
        }
        taps[tap].customers.push(i);
        peak += b.peak_kw;
    }
    if f.buildings.is_empty()
        || !f.peak_kw.is_finite()
        || !(peak * 1000.).is_finite()
        || (peak - f.peak_kw).abs() > peak * f64::EPSILON * f.buildings.len() as f64
        || taps
            .iter()
            .any(|t| t.children == 0 && t.customers.is_empty())
    {
        return Err(InvalidRequest(
            "feeder demand or endpoints disagree with its buildings".into(),
        ));
    }
    Ok(taps)
}

// Partition a street into the fewest feasible contiguous groups. At a
// fixed count the sum of squared peaks is minimized by equal kW shares.
// A suffix has at most MAX_CUSTOMERS possible first groups.
fn partition(plan: &Plan, taps: &[Tap], customers: &[(usize, usize)], out: &mut Vec<Group>) {
    let n = customers.len();
    let mut cost = vec![(0, 0., n); n + 1];
    for i in (0..n).rev() {
        let start = taps[customers[i].0].distance;
        let mut best = (usize::MAX, f64::INFINITY, n);
        let mut kw = 0.;
        for j in i..(i + MAX_CUSTOMERS).min(n) {
            let (tap, b) = customers[j];
            kw += plan.buildings[b].peak_kw;
            if kw > MAX_SPLIT_KW || taps[tap].distance - start > MAX_STREET_M {
                break;
            }
            let (count, squares, _) = cost[j + 1];
            let candidate = (count + 1, squares + kw * kw, j + 1);
            if candidate < best {
                best = candidate;
            }
        }
        cost[i] = best;
    }
    let mut begin = 0;
    while begin < n {
        let end = cost[begin].2;
        let members = customers[begin..end].to_vec();
        out.push(Group {
            kw: members
                .iter()
                .map(|&(_, i)| plan.buildings[i].peak_kw)
                .sum(),
            members,
            ..Default::default()
        });
        begin = end;
    }
}

fn services(plan: &Plan, f: &Feeder, taps: &mut [Tap]) -> Vec<Group> {
    let mut streets = Vec::new();
    let mut groups = Vec::new();
    for i in 0..taps.len() {
        let p = taps[i].parent;
        // A street secondary can follow curves, but never fork or turn
        // onto another way. Continue through intermediate empty waypoints.
        let mut street = if i != 0
            && taps[p].children == 1
            && (p == 0 || f.spans[p - 1].way == f.spans[i - 1].way)
        {
            taps[p].street
        } else {
            None
        };
        taps[i].customers.sort_unstable();
        for &b in &taps[i].customers {
            let kw = plan.buildings[b].peak_kw;
            if kw > MAX_SPLIT_KW {
                groups.push(Group {
                    members: vec![(i, b)],
                    kw,
                    ..Default::default()
                });
            } else {
                let row = street.get_or_insert_with(|| {
                    streets.push(Vec::new());
                    streets.len() - 1
                });
                streets[*row].push((i, b));
            }
        }
        taps[i].street = street;
    }
    for street in streets {
        partition(plan, taps, &street, &mut groups);
    }
    groups.sort_by(|a, b| b.kw.total_cmp(&a.kw));
    groups
}

// Use phase kW as a current proxy at common power factor and nominal
// voltage. A solved feeder can miss this target, especially with few groups.
fn phases(seed: u64, groups: &mut [Group]) {
    let mut ties = Stream::new(seed, StreamTag::Electrical);
    let mut assigned = [0.0_f64; 3];
    let mut split = Vec::new();
    for (i, g) in groups.iter_mut().enumerate() {
        if g.kw > MAX_SPLIT_KW {
            for kw in &mut assigned {
                *kw += g.kw / 3.;
            }
            continue;
        }
        let min = assigned.into_iter().fold(f64::INFINITY, f64::min);
        let tied: Vec<_> = (0..3).filter(|&p| assigned[p] == min).collect();
        let p = tied[ties.index(tied.len())];
        assigned[p] += g.kw;
        g.balanced = Some(p);
        g.phase = Some(p);
        split.push(i);
    }
    if split.is_empty() {
        return;
    }
    let mut changes = Stream::new(seed, StreamTag::Calibrate);
    let target = changes.range(0.08, 0.12);
    let mean = assigned.iter().sum::<f64>() / 3.;
    let score = |kw: [f64; 3]| {
        let max_dev = kw.into_iter().map(|k| (k - mean).abs()).fold(0., f64::max);
        (max_dev - target * mean).abs()
    };
    let mut remaining = split.len().div_ceil(10);
    // Sample without replacement. Keep a move only if it improves the proxy.
    while remaining > 0 && !split.is_empty() {
        let g = &mut groups[split.swap_remove(changes.index(split.len()))];
        let from = g.balanced.expect("split service");
        let mut best = score(assigned);
        let mut result = assigned;
        let start = changes.index(3);
        for step in 0..3 {
            let p = (start + step) % 3;
            if p == from {
                continue;
            }
            let mut next = assigned;
            next[from] -= g.kw;
            next[p] += g.kw;
            if score(next) < best {
                best = score(next);
                result = next;
                g.phase = Some(p);
            }
        }
        if g.phase != g.balanced {
            remaining -= 1;
            assigned = result;
        }
    }
}

pub(super) fn design(
    plan: &Plan,
    feeder: usize,
    f: &Feeder,
    station: &Station,
) -> Result<(Vec<Tap>, Vec<Group>), SynthError> {
    let mut taps = index(plan, f, station)?;
    let mut groups = services(plan, f, &mut taps);
    let seed = plan.request.seed.wrapping_add(feeder as u64);
    phases(seed, &mut groups);
    let mut mix = Stream::new(seed, StreamTag::Loads);
    for g in &mut groups {
        g.sizing_draw = mix.uniform();
        let tap = &mut taps[g.members[0].0];
        if let Some(phase) = g.phase {
            tap.phase_kw[phase] += g.kw;
        } else {
            for kw in &mut tap.phase_kw {
                *kw += g.kw / 3.;
            }
        }
    }
    for i in (1..taps.len()).rev() {
        let p = taps[i].parent;
        for (phase, kw) in taps[i].phase_kw.into_iter().enumerate() {
            taps[p].phase_kw[phase] += kw;
        }
    }
    Ok((taps, groups))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn as_built_share_is_bounded_and_applies_only_to_split_services() {
        for seed in 0..32 {
            let mut groups: Vec<_> = std::iter::once(45.)
                .chain([5.; 60])
                .map(|kw| Group {
                    kw,
                    ..Default::default()
                })
                .collect();
            phases(seed, &mut groups);
            assert_eq!(groups[0].phase, None);
            let moved = groups.iter().filter(|g| g.phase != g.balanced).count();
            assert!((1..=6).contains(&moved));
            let mut totals = [15.; 3];
            for g in groups.iter().skip(1) {
                totals[g.phase.unwrap()] += g.kw;
            }
            let max = totals
                .into_iter()
                .map(|kw| (kw / 115. - 1.).abs())
                .fold(0., f64::max);
            assert!((0.05..=0.15).contains(&max));
        }
    }
}
