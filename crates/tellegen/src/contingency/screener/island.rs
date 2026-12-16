//! Keep the reference component while accounting for the power crossing
//! each cut before the outage.

use super::FactorCache;
use crate::contingency::bridges::components;
use crate::contingency::list::ResolvedCase;
use crate::contingency::report::{IslandPolicy, OutageStatus, ScreenPoint};

pub(super) enum IslandMask {
    Subtree(u32),
    Labels(Vec<bool>),
}

pub(super) struct IslandPlan {
    pub(super) case: ResolvedCase,
    pub(super) mask: IslandMask,
    pub(super) buses: u32,
    pub(super) pu: f64,
}

impl FactorCache {
    pub(crate) fn islands(&self, k: usize) -> bool {
        k < self.m && self.set.bridge(k) && self.set.source_buses_cut(self.set.tree.child[k]) > 0
    }

    pub(crate) fn case_islands(&self, point: &ScreenPoint<'_>, case: &ResolvedCase) -> bool {
        self.island_plan(point, &case.branches, &case.injections)
            .is_some_and(|p| p.buses > 0)
    }

    pub(super) fn island_status(&self, buses: u32, policy: IslandPolicy) -> Option<OutageStatus> {
        if buses == 0 {
            return None;
        }
        match policy {
            IslandPolicy::Report => Some(OutageStatus::SplitsNetwork),
            IslandPolicy::Drop => self
                .set
                .loses_system(buses)
                .then_some(OutageStatus::SystemLoss),
        }
    }

    pub(crate) fn outage_island_status(
        &self,
        point: &ScreenPoint<'_>,
        k: usize,
        policy: IslandPolicy,
    ) -> Option<OutageStatus> {
        self.island_plan(point, &self.set.opened(k as u32), &[])
            .and_then(|plan| self.island_status(plan.buses, policy))
    }

    pub(crate) fn case_island_status(
        &self,
        point: &ScreenPoint<'_>,
        case: &ResolvedCase,
        policy: IslandPolicy,
    ) -> Option<OutageStatus> {
        self.island_plan(point, &case.branches, &case.injections)
            .and_then(|plan| self.island_status(plan.buses, policy))
    }

    pub(super) fn cut_off(&self, mask: &IslandMask, bus: usize) -> bool {
        match mask {
            IslandMask::Subtree(child) => self.set.tree.in_subtree(*child, bus as u32),
            IslandMask::Labels(main) => !main[bus],
        }
    }

    pub(super) fn de_energized(&self, mask: &IslandMask, e: usize) -> bool {
        self.cut_off(mask, self.from[e]) || self.cut_off(mask, self.to[e])
    }

    pub(super) fn island_plan(
        &self,
        point: &ScreenPoint<'_>,
        opened: &[u32],
        changes: &[(u32, f64)],
    ) -> Option<IslandPlan> {
        let (mask, buses) = match opened {
            [] => return None,
            [k] => {
                let e = *k as usize;
                if !self.set.bridge(e) {
                    return None;
                }
                let child = self.set.tree.child[e];
                (IslandMask::Subtree(child), self.set.source_buses_cut(child))
            }
            _ => {
                let mut closed = self.closed.clone();
                for &e in opened {
                    closed[e as usize] = false;
                }
                let labels = components(self.n, &self.from, &self.to, &closed);
                let main = labels[self.ref_bus];
                let keep: Vec<_> = self
                    .live
                    .iter()
                    .zip(labels)
                    .map(|(&live, l)| !live || l == main)
                    .collect();
                if keep.iter().all(|&v| v) {
                    return None;
                }
                let buses = keep[..self.n_source].iter().filter(|&&v| !v).count() as u32;
                (IslandMask::Labels(keep), buses)
            }
        };
        let mut case = ResolvedCase {
            injections: changes
                .iter()
                .copied()
                .filter(|&(i, _)| !self.cut_off(&mask, i as usize))
                .collect(),
            ..Default::default()
        };
        let mut pu = 0.;
        // Keep one temporary connection for each discarded component
        // of the original network. Transfer its total scheduled import
        // to that connection's retained bus. The angle solve then stays
        // grounded while the reported flows exclude the whole component.
        let groups = match &mask {
            IslandMask::Subtree(_) => Vec::new(),
            IslandMask::Labels(keep) => {
                let internal: Vec<_> = (0..self.m)
                    .map(|e| self.closed[e] && !keep[self.from[e]] && !keep[self.to[e]])
                    .collect();
                components(self.n, &self.from, &self.to, &internal)
            }
        };
        let mut anchors = std::collections::HashMap::new();
        for &k in opened {
            let e = k as usize;
            let (f, t) = (self.from[e], self.to[e]);
            let (main, far, p) = match (self.cut_off(&mask, f), self.cut_off(&mask, t)) {
                (false, false) => {
                    case.branches.push(k);
                    continue;
                }
                (true, true) => continue,
                (false, true) => (f, t, point.flow[e]),
                (true, false) => (t, f, -point.flow[e]),
            };
            if !self.closed[e] {
                continue;
            }
            pu += p;
            let group = groups.get(far).copied().unwrap_or(far);
            if let Some(&i) = anchors.get(&group) {
                let entry: &mut (u32, f64) = &mut case.injections[i];
                entry.1 += p;
                case.branches.push(k);
            } else {
                anchors.insert(group, case.injections.len());
                case.injections.push((main as u32, p));
            }
        }
        // A zero slope cannot anchor an island. A stated AC transfer
        // on such a circuit still disappears when a terminal is lost.
        for &e in &self.zero_slope {
            let (f, t) = (self.from[e], self.to[e]);
            let (bus, p) = match (self.cut_off(&mask, f), self.cut_off(&mask, t)) {
                (false, true) => (f, point.flow[e]),
                (true, false) => (t, -point.flow[e]),
                _ => continue,
            };
            pu += p;
            case.injections.push((bus as u32, p));
        }
        Some(IslandPlan {
            case,
            mask,
            buses,
            pu,
        })
    }
}
