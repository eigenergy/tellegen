//! Seed uncovered road components, assign indivisible demand, then sweep
//! around each station to split its territory into capacity-limited feeders.
use std::collections::BTreeMap;

use super::roads::Graph;
use super::*;
use crate::geom::{meridian_scale, wrap_lon};
use crate::rng::{Stream, StreamTag};
use crate::SynthError::Region;

// TwoSum retains the rounding residual even when the next load is larger.
#[derive(Clone, Copy, Default)]
struct Load {
    sum: f64,
    error: f64,
}

impl Load {
    fn plus(self, load: f64) -> Self {
        let sum = self.sum + load;
        let y = sum - self.sum;
        let residual = (self.sum - (sum - y)) + (load - y);
        let error = self.error + residual;
        Self { sum, error }
    }

    fn kw(self) -> f64 {
        self.sum + self.error
    }
}

fn budget(roads: &Graph, count: usize) -> Result<(), SynthError> {
    if count > 512 || roads.size().saturating_mul(count) > 4_000_000 {
        return Err(Region("station or feeder routing budget exceeded".into()));
    }
    Ok(())
}

fn add_station(
    plan: &mut Plan,
    roads: &Graph,
    distances: &mut Vec<Vec<u64>>,
    mut vertex: usize,
) -> Result<(), SynthError> {
    budget(roads, plan.stations.len() + 1)?;
    // Several buildings can share a tap. Reuse the existing site's road
    // distances to choose the closest free vertex on this component.
    if let Some(d) = distances.iter().find(|d| d[vertex] == 0) {
        let mut available = d.clone();
        for s in &plan.stations {
            available[s.vertex] = u64::MAX;
        }
        vertex = (0..d.len())
            .filter(|&v| available[v] != u64::MAX)
            .min_by_key(|&v| available[v])
            .ok_or_else(|| Region("no free station site on connected streets".into()))?;
    }
    plan.stations.push(Station {
        source: StationSource::Synthetic,
        position: plan.vertices[vertex],
        vertex,
        high_kv: None,
        primary_kv: plan.request.settings.primary_kv,
        primary_tagged: false,
        peak_kw: 0.0,
    });
    distances.push(roads.distances(vertex));
    Ok(())
}

pub(super) fn assign(plan: &mut Plan, roads: &Graph) -> Result<(), SynthError> {
    let station_kw = plan.request.settings.station_kw;
    let feeder_kw = plan.request.settings.feeder_kw;
    let mut components = roads.components();
    let mut demand = BTreeMap::<usize, Vec<usize>>::new();
    for (i, b) in plan.buildings.iter().enumerate() {
        if b.peak_kw > station_kw.min(feeder_kw) {
            return Err(Region(format!(
                "building {} exceeds station or feeder capacity",
                b.way
            )));
        }
        demand.entry(components.find(b.vertex)).or_default().push(i);
    }
    budget(roads, plan.stations.len())?;
    let mut distances: Vec<_> = plan
        .stations
        .iter()
        .map(|s| roads.distances(s.vertex))
        .collect();
    let mut rng = Stream::new(plan.request.seed, StreamTag::Site);
    for (component, ids) in demand {
        let loads: Vec<_> = ids.iter().map(|&i| plan.buildings[i].peak_kw).collect();
        let total = loads.iter().copied().fold(Load::default(), Load::plus);
        // Division can round an exact multiple just above an integer.
        let required = (1..ids.len())
            .find(|&n| n as f64 * station_kw >= total.kw())
            .unwrap_or(ids.len());
        budget(roads, required)?;
        let mut available = 0;
        let mut nearest = vec![u64::MAX; ids.len()];
        for (site, ds) in plan.stations.iter().zip(&distances) {
            if components.find(site.vertex) == component {
                available += 1;
                for (&i, d) in ids.iter().zip(&mut nearest) {
                    *d = (*d).min(ds[plan.buildings[i].vertex]);
                }
            }
        }
        // First site sampled in proportion to demand. Later sites spread
        // out along the roads, including from any existing stations.
        for n in available..required {
            let k = if n == 0 {
                rng.weighted_index(&loads).unwrap()
            } else {
                (0..ids.len()).max_by_key(|&i| nearest[i]).unwrap()
            };
            let vertex = plan.buildings[ids[k]].vertex;
            add_station(plan, roads, &mut distances, vertex)?;
            for (&i, d) in ids.iter().zip(&mut nearest) {
                *d = (*d).min(distances.last().unwrap()[plan.buildings[i].vertex]);
            }
        }
    }

    let mut order: Vec<_> = (0..plan.buildings.len()).collect();
    let demand_kw = |i: usize| plan.buildings[i].peak_kw;
    order.sort_by(|&a, &b| demand_kw(b).total_cmp(&demand_kw(a)));
    let mut territories = vec![(Load::default(), Vec::new()); plan.stations.len()];
    for i in order {
        let b = &plan.buildings[i];
        let (vertex, load) = (b.vertex, b.peak_kw);
        let best = (0..plan.stations.len())
            .filter(|&j| {
                distances[j][vertex] != u64::MAX && territories[j].0.plus(load).kw() <= station_kw
            })
            .min_by_key(|&j| distances[j][vertex]);
        let station = match best {
            Some(j) => j,
            None => {
                // Capacity can fragment because a building cannot be split.
                add_station(plan, roads, &mut distances, vertex)?;
                territories.push(Default::default());
                plan.stations.len() - 1
            }
        };
        let (peak, ids) = &mut territories[station];
        *peak = peak.plus(load);
        ids.push(i);
    }
    let mut rng = Stream::new(plan.request.seed, StreamTag::Topology);
    for (station, (total, mut ids)) in territories.into_iter().enumerate() {
        if ids.is_empty() {
            continue;
        }
        plan.stations[station].peak_kw = total.kw();
        let (x, y) = plan.stations[station].position;
        let rotation = rng.range(0.0, std::f64::consts::TAU);
        let bearing = |i: usize| {
            let p = plan.buildings[i].position;
            let dx = wrap_lon(p.0 - x) * meridian_scale(y, 1e-6);
            ((p.1 - y).atan2(dx) - rotation).rem_euclid(std::f64::consts::TAU)
        };
        ids.sort_by(|&a, &b| bearing(a).total_cmp(&bearing(b)));
        let mut peak = Load::default();
        for i in ids {
            let load = plan.buildings[i].peak_kw;
            if peak.kw() == 0.0 || peak.plus(load).kw() > feeder_kw {
                peak = Load::default();
                budget(roads, plan.feeders.len() + 1)?;
                plan.feeders.push(Feeder {
                    station,
                    peak_kw: 0.0,
                    buildings: Vec::new(),
                    spans: Vec::new(),
                });
            }
            let f = plan.feeders.last_mut().unwrap();
            peak = peak.plus(load);
            f.peak_kw = peak.kw();
            f.buildings.push(i);
        }
    }
    Ok(())
}
