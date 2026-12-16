use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap, VecDeque};

use super::{Plan, Point, Span, SynthError};
use crate::geom::delaunay::{Edge, UnionFind};
use crate::geom::region::{frame_distance_km, nearest_on_segment};
use crate::SynthError::{Osm, Region};

#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Node {
    Ref(i64),
    Coordinates(u64, u64),
}

struct Segment {
    way: i64,
    arterial: bool,
    cuts: BTreeMap<u64, usize>,
}

#[derive(Default)]
pub(super) struct Streets {
    nodes: BTreeMap<Node, usize>,
    points: Vec<Point>,
    segments: BTreeMap<Edge, Segment>,
}

impl Streets {
    pub fn add(
        &mut self,
        way: i64,
        highway: &str,
        refs: Option<&[i64]>,
        geometry: &[Point],
    ) -> Result<(), SynthError> {
        if geometry.len() < 2 || refs.is_some_and(|ids| ids.len() != geometry.len()) {
            return Err(Osm(format!(
                "highway {way} needs matching nodes and geometry"
            )));
        }
        let arterial = matches!(
            highway.trim_end_matches("_link"),
            "motorway" | "trunk" | "primary" | "secondary" | "tertiary"
        );
        let mut last = None;
        let bits = |x: f64| if x == 0.0 { 0 } else { x.to_bits() };
        for (i, &p) in geometry.iter().enumerate() {
            let node = match refs {
                Some(ids) => Node::Ref(ids[i]),
                None => Node::Coordinates(bits(p.0), bits(p.1)),
            };
            if self.points.len() >= 50_000 && !self.nodes.contains_key(&node) {
                return Err(Region("over 50,000 street vertices".into()));
            }
            let v = *self.nodes.entry(node).or_insert_with(|| {
                self.points.push(p);
                self.points.len() - 1
            });
            if self.points[v] != p {
                return Err(Osm(format!("conflicting positions on highway {way}")));
            }
            if let Some(u) = last.filter(|&u| u != v) {
                if self.points[u] == p {
                    return Err(Osm(format!(
                        "coincident consecutive nodes on highway {way}"
                    )));
                }
                self.segments
                    .entry(Edge::new(u, v))
                    .and_modify(|s| {
                        if arterial && !s.arterial {
                            s.way = way;
                            s.arterial = true;
                        }
                    })
                    .or_insert(Segment {
                        way,
                        arterial,
                        cuts: BTreeMap::new(),
                    });
            }
            last = Some(v);
        }
        Ok(())
    }

    /// Split a street at the nearest projection, retaining shared taps. Different
    /// OSM node IDs at a crossing stay separate, even with identical coordinates.
    fn tap(&mut self, p: Point, limit_km: f64) -> Option<usize> {
        let project = |e: &Edge| nearest_on_segment(p.0, p.1, self.points[e.0], self.points[e.1]);
        let (&Edge(u, v), segment, (d, q)) = self
            .segments
            .iter_mut()
            .map(|(e, s)| (e, s, project(e)))
            .min_by(|(_, _, (a, _)), (_, _, (b, _))| a.total_cmp(b))?;
        if !d.is_finite() || d > limit_km {
            return None;
        }
        let distance = frame_distance_km(self.points[u], q);
        if distance < 0.0001 {
            return Some(u);
        }
        if frame_distance_km(self.points[v], q) < 0.0001 {
            return Some(v);
        }
        Some(
            *segment
                .cuts
                .entry((distance * 1e6).round() as u64)
                .or_insert_with(|| {
                    self.points.push(q);
                    self.points.len() - 1
                }),
        )
    }

    pub fn attach(mut self, plan: &mut Plan) -> Result<Graph, SynthError> {
        if self.segments.is_empty() {
            return Err(Osm("no usable highway segments".into()));
        }
        let work = self
            .segments
            .len()
            .saturating_mul(plan.buildings.len() + plan.stations.len());
        if work > 20_000_000 || plan.buildings.len() > 10_000 {
            return Err(Region(
                "distribution street or attachment budget exceeded".into(),
            ));
        }
        for b in &mut plan.buildings {
            b.vertex = self
                .tap(b.position, 0.25)
                .ok_or_else(|| Region(format!("building {} is over 250 m from a road", b.way)))?;
        }
        let before = plan.stations.len();
        let mut occupied = std::collections::BTreeSet::new();
        plan.stations.retain_mut(|s| {
            let Some(v) = self.tap(s.position, 1.0) else {
                return false;
            };
            s.vertex = v;
            occupied.insert(v)
        });
        plan.osm.counts.insert(
            "unavailable_or_duplicate_sites".into(),
            (before - plan.stations.len()) as u64,
        );
        plan.vertices = self.points;
        let mut graph = Graph {
            adj: vec![Vec::new(); plan.vertices.len()],
            spans: Vec::new(),
        };
        for (Edge(mut from, end), segment) in self.segments {
            for to in segment.cuts.into_values().chain([end]) {
                let length_m = frame_distance_km(plan.vertices[from], plan.vertices[to]) * 1000.0;
                if !(length_m.is_finite() && length_m > 0.0) {
                    return Err(Osm(format!("invalid span on highway {}", segment.way)));
                }
                graph.adj[from].push((to, graph.spans.len()));
                graph.adj[to].push((from, graph.spans.len()));
                graph.spans.push(Span {
                    from,
                    to,
                    length_m,
                    way: segment.way,
                    arterial: segment.arterial,
                });
                from = to;
            }
        }
        Ok(graph)
    }
}

#[derive(Default)]
pub(super) struct Graph {
    adj: Vec<Vec<(usize, usize)>>,
    spans: Vec<Span>,
}

#[derive(Clone, Copy)]
struct Label {
    distance: u64,
    owner: usize,
    via: Option<usize>,
}

fn cost(s: &Span, prefer_arterials: bool) -> u64 {
    let mm = (s.length_m * 1000.0).round().max(1.0) as u64;
    mm * if prefer_arterials && s.arterial { 3 } else { 4 }
}

impl Graph {
    pub fn size(&self) -> usize {
        self.adj.len() + self.spans.len()
    }

    pub fn components(&self) -> UnionFind {
        let mut sets = UnionFind::new(self.adj.len());
        for s in &self.spans {
            sets.union(s.from, s.to);
        }
        sets
    }

    pub fn distances(&self, root: usize) -> Vec<u64> {
        self.shortest([root], false)
            .into_iter()
            .map(|l| l.distance)
            .collect()
    }

    fn shortest(
        &self,
        sources: impl IntoIterator<Item = usize>,
        prefer_arterials: bool,
    ) -> Vec<Label> {
        let label = |distance, owner, via| Label {
            distance,
            owner,
            via,
        };
        let mut labels = vec![label(u64::MAX, usize::MAX, None); self.adj.len()];
        let mut queue = BinaryHeap::new();
        for v in sources {
            if labels[v].distance != 0 {
                labels[v] = label(0, v, None);
                queue.push(Reverse((0, v, v)));
            }
        }
        while let Some(Reverse((d, owner, u))) = queue.pop() {
            if (d, owner) != (labels[u].distance, labels[u].owner) {
                continue;
            }
            for &(v, i) in &self.adj[u] {
                let distance = d + cost(&self.spans[i], prefer_arterials);
                if (distance, owner) < (labels[v].distance, labels[v].owner) {
                    labels[v] = label(distance, owner, Some(i));
                    queue.push(Reverse((distance, owner, v)));
                }
            }
        }
        labels
    }

    /// Mehlhorn's Steiner approximation. A crossing between two nearest-terminal
    /// cells represents a path through both shortest-path trees. Kruskal chooses
    /// crossings, then each selected tree path only needs expansion once.
    pub fn route(
        &self,
        root: usize,
        taps: impl Iterator<Item = usize>,
    ) -> Result<Vec<Span>, SynthError> {
        let labels = self.shortest([root].into_iter().chain(taps), true);
        let mut candidates = Vec::new();
        for (i, s) in self.spans.iter().enumerate() {
            let (a, b) = (labels[s.from], labels[s.to]);
            if a.owner != b.owner {
                candidates.push((a.distance + b.distance + cost(s, true), i));
            }
        }
        candidates.sort_unstable();
        let mut selected = vec![false; self.spans.len()];
        let mut sets = UnionFind::new(self.adj.len());
        for (_, i) in candidates {
            let s = self.spans[i];
            if sets.union(labels[s.from].owner, labels[s.to].owner) {
                selected[i] = true;
                for mut u in [s.from, s.to] {
                    while let Some(k) = labels[u].via {
                        if selected[k] {
                            break;
                        }
                        selected[k] = true;
                        let edge = self.spans[k];
                        u = if u == edge.from { edge.to } else { edge.from };
                    }
                }
            }
        }
        let mut order = VecDeque::from([root]);
        let mut reached = vec![false; self.adj.len()];
        reached[root] = true;
        let mut spans = Vec::new();
        while let Some(from) = order.pop_front() {
            for &(to, i) in &self.adj[from] {
                if selected[i] && !reached[to] {
                    reached[to] = true;
                    order.push_back(to);
                    spans.push(Span {
                        from,
                        to,
                        ..self.spans[i]
                    });
                }
            }
        }
        if labels
            .iter()
            .zip(reached)
            .any(|(l, ok)| l.distance == 0 && !ok)
        {
            return Err(Region("feeder spans disconnected road components".into()));
        }
        Ok(spans)
    }
}
