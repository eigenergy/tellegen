//! Recover individual generator outputs from the solved bus equations.

use super::{aggregate_q, AcNetwork, AcPfQLimitSide, AcPfSolution, BusKind};
use crate::error::{coded, EngineError, ErrorCode};
use crate::AcPfQLimit;

impl AcPfQLimitSide {
    fn bound(self, (lower, upper): (f64, f64)) -> f64 {
        match self {
            Self::Lower => lower,
            Self::Upper => upper,
        }
    }
}

impl AcPfSolution {
    /// Only the final active set. Take the clamped value itself, independent
    /// of the mismatch tolerance and the direction of the voltage change.
    pub(crate) fn q_limits(&self, net: &AcNetwork) -> Vec<AcPfQLimit> {
        if self.converted.iter().all(Option::is_none) {
            return Vec::new();
        }
        let (lo, hi, _) = aggregate_q(net);
        self.converted
            .iter()
            .enumerate()
            .filter_map(|(b, &side)| {
                let side = side?;
                Some(AcPfQLimit {
                    bus: net.bus_ids[b],
                    side,
                    qg_mvar: side.bound((lo[b], hi[b])) * net.base_mva,
                    vm_set_pu: net.vm_set[b],
                    vm_pu: self.vm[b],
                })
            })
            .collect()
    }

    /// Per-unit P and Q in the preparation's generator order. Each island has
    /// its own slack. Never invent a generator for a boundary specified only
    /// by an instance, or count a fixed terminal injection as generation.
    pub(crate) fn dispatch(&self, net: &AcNetwork) -> Result<(Vec<f64>, Vec<f64>), EngineError> {
        let (pd, qd) = net.demand_at(&self.vm);
        let mut pg = net.gen_pg.clone();
        let mut qg = net.gen_qg.clone();
        debug_assert_eq!(net.gen_bus.len(), net.k);
        let mut groups = vec![Vec::new(); net.n];
        for (g, &b) in net.gen_bus.iter().enumerate() {
            groups[b].push(g);
        }
        for (b, group) in groups.iter().enumerate() {
            let Some((&first, others)) = group.split_first() else {
                continue;
            };
            // Other generators keep their schedule. The first covers slack
            // power or any difference explicitly stated in a bus specification.
            let total = if self.kinds[b] == BusKind::Slack {
                self.p[b] + pd[b]
            } else {
                net.pg[b]
            };
            pg[first] = total - others.iter().map(|&g| pg[g]).sum::<f64>();
            let reactive = if let Some(side) = self.converted[b] {
                for &g in group {
                    qg[g] = side.bound((net.qmin[g], net.qmax[g]));
                }
                group.iter().map(|&g| qg[g]).sum()
            } else if self.kinds[b] == BusKind::Pq {
                qg[first] = net.qg[b] - others.iter().map(|&g| qg[g]).sum::<f64>();
                net.qg[b]
            } else {
                let target = self.q[b] + qd[b];
                share_q(net, group, target, &mut qg);
                target
            };
            if !balanced(group, &pg, total, net.base_mva)
                || !balanced(group, &qg, reactive, net.base_mva)
            {
                return Err(coded(
                    ErrorCode::InvalidInput,
                    format!(
                        "cannot represent balanced AC power flow dispatch at bus {}",
                        net.bus_ids[b]
                    ),
                ));
            }
        }
        Ok((pg, qg))
    }
}

/// Check the actual MW or MVAr rows in source order. A tolerance relative to
/// the individual machines could accept arbitrarily large cancellation errors.
fn balanced(group: &[usize], values: &[f64], target: f64, base: f64) -> bool {
    let expected = target * base;
    let actual: f64 = group.iter().map(|&g| values[g] * base).sum();
    expected.is_finite() && (actual - expected).abs() <= 1e-9 + 32. * f64::EPSILON * expected.abs()
}

/// Put each generator at the same fraction of its own range.
/// Slack and unenforced PV buses can require extrapolation outside the range.
fn share_q(net: &AcNetwork, group: &[usize], target: f64, qg: &mut [f64]) {
    if let &[g] = group {
        qg[g] = target;
        return;
    }

    // A missing side has no finite width. Give it enough room to cover
    // the target plus every finite endpoint, only for splitting this total.
    let endpoints = group.iter().flat_map(|&g| [net.qmin[g], net.qmax[g]]);
    let cap = if endpoints.clone().any(|v| !v.is_finite()) {
        (target.abs()
            + endpoints
                .filter(|v| v.is_finite())
                .map(f64::abs)
                .sum::<f64>())
        .min(f64::MAX)
    } else {
        f64::MAX
    };
    let lo = |g: usize| net.qmin[g].max(-cap);
    let hi = |g: usize| net.qmax[g].min(cap);
    // Start at the common fraction that gives the widest unit zero output.
    // Use its nearer endpoint. Identical ranges then start at exactly zero,
    // even if a slack must extrapolate far beyond a finite endpoint.
    // Half-widths and ratios avoid overflow in the width and its sum.
    let width = |g| hi(g) * 0.5 - lo(g) * 0.5;
    let pivot = *group
        .iter()
        .max_by(|&&a, &&b| width(a).total_cmp(&width(b)))
        .unwrap();
    let largest = width(pivot);
    let upper = hi(pivot).abs() < lo(pivot).abs();
    let endpoint = |g| if upper { hi(g) } else { lo(g) };
    let offset = endpoint(pivot);
    let regulate = group.iter().any(|&g| net.gen_regulating[g]);
    let weight = |g| {
        if largest > 0. {
            width(g) / largest
        } else {
            f64::from(!regulate || net.gen_regulating[g])
        }
    };
    let mut total_weight = 0.;
    for &g in group {
        qg[g] = endpoint(g) - offset * weight(g);
        total_weight += weight(g);
    }
    let feasible = group.iter().map(|&g| lo(g)).sum::<f64>() <= target
        && target <= group.iter().map(|&g| hi(g)).sum::<f64>();
    let bound = |g, q: f64| if feasible { q.clamp(lo(g), hi(g)) } else { q };
    let residual = target - group.iter().map(|&g| qg[g]).sum::<f64>();
    for &g in group {
        qg[g] = bound(g, qg[g] + residual * (weight(g) / total_weight));
    }
    if balanced(group, qg, target, net.base_mva) {
        return;
    }

    // Equal fractions can require huge opposing outputs whose smallest
    // representable difference exceeds the whole bus target. Start each
    // unit at its nearest feasible value to zero and split by available
    // headroom in the required direction. Fixed units have zero headroom.
    let start = |g| 0.0_f64.clamp(lo(g), hi(g));
    let residual = target - group.iter().map(|&g| start(g)).sum::<f64>();
    let room = |g| {
        if residual >= 0. {
            hi(g) - start(g)
        } else {
            start(g) - lo(g)
        }
    };
    let scale = group.iter().map(|&g| room(g)).fold(0., f64::max);
    if scale > 0. {
        let total: f64 = group.iter().map(|&g| room(g) / scale).sum();
        for &g in group {
            qg[g] = bound(g, start(g) + residual * ((room(g) / scale) / total));
        }
    }
}
