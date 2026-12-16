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
    open_group: Option<usize>,
}

pub(super) struct Group {
    /// (Tap index, building index), ordered away from the transformer.
    pub members: Vec<(usize, usize)>,
    pub kw: f64,
    /// Zero-based primary phase, or all three phases.
    pub phase: Option<usize>,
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

pub(super) fn design(
    plan: &Plan,
    feeder: usize,
    f: &Feeder,
    station: &Station,
) -> Result<(Vec<Tap>, Vec<Group>), SynthError> {
    let mut taps = index(plan, f, station)?;
    let mut groups: Vec<Group> = Vec::new();
    for i in 0..taps.len() {
        let p = taps[i].parent;
        // A street secondary can follow curves, but never fork or turn
        // onto another way. Keep the current group through empty waypoints.
        let mut open = if i != 0
            && taps[p].children == 1
            && (p == 0 || f.spans[p - 1].way == f.spans[i - 1].way)
        {
            taps[p].open_group
        } else {
            None
        };
        taps[i].customers.sort_unstable();
        for &b in &taps[i].customers {
            let kw = plan.buildings[b].peak_kw;
            let shared = open.filter(|&g| {
                let group = &groups[g];
                group.members.len() < MAX_CUSTOMERS
                    && group.kw + kw <= MAX_SPLIT_KW
                    && taps[i].distance - taps[group.members[0].0].distance <= MAX_STREET_M
            });
            let g = shared.unwrap_or_else(|| {
                groups.push(Group {
                    members: Vec::new(),
                    kw: 0.,
                    phase: None,
                });
                groups.len() - 1
            });
            groups[g].kw += kw;
            groups[g].members.push((i, b));
            if kw <= MAX_SPLIT_KW {
                open = Some(g);
            }
        }
        taps[i].open_group = open;
    }

    // Largest first. A dedicated three-phase service adds the same power
    // to every phase, so it never changes the order of the phase totals.
    groups.sort_by(|a, b| b.kw.total_cmp(&a.kw));
    let mut rng = Stream::new(
        plan.request.seed.wrapping_add(feeder as u64),
        StreamTag::Electrical,
    );
    let mut assigned = [0.0_f64; 3];
    for g in &mut groups {
        let tap = &mut taps[g.members[0].0];
        if g.kw > MAX_SPLIT_KW {
            for kw in &mut tap.phase_kw {
                *kw += g.kw / 3.;
            }
        } else {
            let min = assigned.into_iter().fold(f64::INFINITY, f64::min);
            let tied: Vec<_> = (0..3).filter(|&p| assigned[p] == min).collect();
            let phase = tied[rng.index(tied.len())];
            assigned[phase] += g.kw;
            tap.phase_kw[phase] += g.kw;
            g.phase = Some(phase);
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
