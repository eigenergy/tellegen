//! Newton polishing of an interior point solution: the global gradient
//! algorithm (Todini and Pilati) on the content model's stationarity
//! conditions, started from the conic optimum.
//!
//! The conic solve fixes which one-sided links (check valves, pumps,
//! emitters) carry flow; with that active set fixed the hydraulic equations
//! are smooth, and Newton's method converges quadratically from the conic
//! point to machine precision. Each step solves the junction Schur system
//! `A D⁻¹ Aᵀ δh = r`, which is symmetric positive definite.

use faer::linalg::solvers::Solve;
use faer::sparse::{SparseColMat, Triplet};
use faer::Mat;

use crate::gga::CSMALL;
use powerio_water::hydraulics::{FlowDirection, HydraulicSnapshot, LinkLaw};

/// One branch of the Newton system: a link, or an emitter discharging to a
/// virtual fixed head at its junction's elevation.
#[derive(Clone, Copy)]
struct Branch {
    from: usize,
    /// `None` for an emitter.
    to: Option<usize>,
    law: Law,
    /// Whether the law holds only for `q ≥ 0`.
    one_sided: bool,
}

#[derive(Clone, Copy)]
enum Law {
    /// `φ = r q|q|^(α-1) + m q|q|`.
    Loss { r: f64, alpha: f64, m: f64 },
    /// `φ = -a + b q^c` (head loss of a pump: negative of its gain).
    Pump { a: f64, b: f64, c: f64 },
    /// `φ = z + (q/k)^(1/γ)`: emitter discharge to elevation `z`, written
    /// as the head at the junction.
    Emitter { k: f64, gamma: f64, z: f64 },
}

impl Law {
    /// The head drop the law requires, and its derivative in `q`.
    fn eval(self, q: f64) -> (f64, f64) {
        match self {
            // A lossless link (an open valve without a minor loss): GGA's
            // linear loss CSMALL q.
            Self::Loss { r, m, .. } if r <= 0.0 && m <= 0.0 => (CSMALL * q, CSMALL),
            Self::Loss { r, alpha, m } => {
                let aq = q.abs();
                (
                    r * q * aq.powf(alpha - 1.0) + m * q * aq,
                    r * alpha * aq.powf(alpha - 1.0) + 2.0 * m * aq,
                )
            }
            Self::Pump { a, b, c } => {
                let q = q.max(0.0);
                (-a + b * q.powf(c), b * c * q.powf(c - 1.0))
            }
            Self::Emitter { k, gamma, z } => {
                let q = q.max(0.0);
                let e = 1.0 / gamma;
                (z + (q / k).powf(e), e * k.powf(-e) * q.powf(e - 1.0))
            }
        }
    }
}

/// The polished state.
pub(crate) struct Polished {
    pub flows: Vec<f64>,
    pub heads: Vec<f64>,
    pub emitter_flows: Vec<f64>,
    pub iterations: u32,
}

/// Polish `(flows, heads, emitter_flows)`. Returns `None` when the active set
/// the conic solve chose does not hold up (a carrying one-sided link would
/// reverse), leaving the conic point as the answer.
#[allow(clippy::too_many_lines)] // the Newton loop reads best in one piece
pub(crate) fn polish(
    snapshot: &HydraulicSnapshot,
    flows: &[f64],
    heads: &[f64],
    emitter_flows: &[f64],
    flow_base: f64,
) -> Option<Polished> {
    let nodes = &snapshot.nodes;
    let zero = 1e-9 * flow_base;
    // Junction rows.
    let mut row = vec![None; nodes.len()];
    let mut n = 0;
    for (i, node) in nodes.iter().enumerate() {
        if node.fixed_head.is_none() {
            row[i] = Some(n);
            n += 1;
        }
    }

    // Active branches and their flows; inactive one-sided branches stay at 0.
    let mut branches = Vec::new();
    let mut q = Vec::new();
    let mut link_branch = vec![None; snapshot.links.len()];
    for (li, l) in snapshot.links.iter().enumerate() {
        let (law, one_sided) = match l.law {
            LinkLaw::Resistance {
                r,
                alpha,
                m,
                direction,
            } => (
                Law::Loss { r, alpha, m },
                direction == FlowDirection::Forward,
            ),
            LinkLaw::PumpCurve { a, b, c } => (Law::Pump { a, b, c }, true),
            _ => continue,
        };
        if one_sided && flows[li] <= zero {
            continue;
        }
        link_branch[li] = Some(branches.len());
        branches.push(Branch {
            from: l.from,
            to: Some(l.to),
            law,
            one_sided,
        });
        q.push(flows[li]);
    }
    let mut emitter_branch = vec![None; nodes.len()];
    for (i, node) in nodes.iter().enumerate() {
        if let Some((k, gamma)) = node.emitter {
            if emitter_flows[i] > zero && row[i].is_some() {
                emitter_branch[i] = Some(branches.len());
                branches.push(Branch {
                    from: i,
                    to: None,
                    law: Law::Emitter {
                        k,
                        gamma,
                        z: node.elevation,
                    },
                    one_sided: true,
                });
                q.push(emitter_flows[i]);
            }
        }
    }
    let mut h: Vec<f64> = heads.to_vec();

    let residual = |q: &[f64], h: &[f64]| -> (Vec<f64>, Vec<f64>) {
        let mut f1 = Vec::with_capacity(branches.len());
        let mut f2 = vec![0.0; n];
        for (b, &qb) in branches.iter().zip(q) {
            let drop = h[b.from] - b.to.map_or(0.0, |t| h[t]);
            f1.push(b.law.eval(qb).0 - drop);
            if let Some(r) = row[b.from] {
                f2[r] -= qb;
            }
            if let Some(r) = b.to.and_then(|t| row[t]) {
                f2[r] += qb;
            }
        }
        for (i, node) in nodes.iter().enumerate() {
            if let Some(r) = row[i] {
                f2[r] -= node.demand;
            }
        }
        (f1, f2)
    };
    let merit = |f1: &[f64], f2: &[f64]| {
        let a = f1.iter().fold(0.0f64, |m, v| m.max(v.abs()));
        let b = f2.iter().fold(0.0f64, |m, v| m.max(v.abs()));
        a.max(b / flow_base)
    };

    let mut iterations = 0;
    let (mut f1, mut f2) = residual(&q, &h);
    let mut current = merit(&f1, &f2);
    while current > 1e-11 && iterations < 20 {
        iterations += 1;
        let d: Vec<f64> = branches
            .iter()
            .zip(&q)
            .map(|(b, &qb)| b.law.eval(qb).1)
            .collect();
        let d_floor = 1e-10 * d.iter().fold(0.0f64, |m, &v| m.max(v)).max(1e-300);
        let d: Vec<f64> = d.into_iter().map(|v| v.max(d_floor)).collect();
        // S = A D⁻¹ Aᵀ and rhs = F2 + A D⁻¹ F1 over junction ends, where
        // A has +1 at a branch's from row and −1 at its to row.
        let mut triplets = Vec::new();
        let mut rhs = f2.clone();
        for ((b, &db), &fb) in branches.iter().zip(&d).zip(&f1) {
            let ends = [(row[b.from], 1.0), (b.to.and_then(|t| row[t]), -1.0)];
            for &(ri, si) in &ends {
                let Some(ri) = ri else { continue };
                rhs[ri] += si * fb / db;
                for &(rj, sj) in &ends {
                    if let Some(rj) = rj {
                        triplets.push(Triplet::new(ri, rj, si * sj / db));
                    }
                }
            }
        }
        let dh = if n == 0 {
            Vec::new()
        } else {
            let s = SparseColMat::<usize, f64>::try_new_from_triplets(n, n, &triplets).ok()?;
            let lu = s.sp_lu().ok()?;
            let mut x = Mat::<f64>::zeros(n, 1);
            for (i, &v) in rhs.iter().enumerate() {
                x[(i, 0)] = v;
            }
            lu.solve_in_place(x.as_mut());
            (0..n).map(|i| x[(i, 0)]).collect::<Vec<f64>>()
        };
        let delta_h = |i: usize| row[i].map_or(0.0, |r| dh[r]);
        let dq: Vec<f64> = branches
            .iter()
            .zip(&d)
            .zip(&f1)
            .map(|((b, &db), &fb)| {
                let drop = delta_h(b.from) - b.to.map_or(0.0, delta_h);
                (-fb + drop) / db
            })
            .collect();
        // Backtrack until the merit falls and no carrying one-sided branch
        // reverses.
        let mut step = 1.0;
        loop {
            let qt: Vec<f64> = q.iter().zip(&dq).map(|(a, b)| a + step * b).collect();
            let mut ht = h.clone();
            for (i, hi) in ht.iter_mut().enumerate() {
                *hi += step * delta_h(i);
            }
            let reverses = branches
                .iter()
                .zip(&qt)
                .any(|(b, &qb)| b.one_sided && qb < 0.0);
            if !reverses {
                let (t1, t2) = residual(&qt, &ht);
                let m = merit(&t1, &t2);
                if m < current {
                    q = qt;
                    h = ht;
                    f1 = t1;
                    f2 = t2;
                    current = m;
                    break;
                }
            }
            step *= 0.5;
            if step < 1e-6 {
                return None;
            }
        }
    }
    if current > 1e-8 {
        return None;
    }

    let mut out_flows = vec![0.0; snapshot.links.len()];
    for (li, b) in link_branch.iter().enumerate() {
        if let Some(b) = b {
            out_flows[li] = q[*b];
        }
    }
    let mut out_emitters = vec![0.0; nodes.len()];
    for (i, b) in emitter_branch.iter().enumerate() {
        if let Some(b) = b {
            out_emitters[i] = q[*b];
        }
    }
    Some(Polished {
        flows: out_flows,
        heads: h,
        emitter_flows: out_emitters,
        iterations,
    })
}
