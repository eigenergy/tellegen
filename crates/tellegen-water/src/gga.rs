//! The global gradient algorithm (Todini and Pilati) with EPANET's status
//! logic: the hydraulic solver EPANET 2.2 uses, for one instant.
//!
//! Unknowns are junction heads. Every branch (a link, or an emitter
//! discharging to a virtual reservoir at its junction's elevation) is
//! linearised about its current flow as `q' = q - y + p (h_from - h_to)`,
//! with `p` the inverse of its head loss gradient and `y = p · loss(q)`.
//! Mass balance at the junctions then gives the symmetric positive definite
//! system `A h = F`, with `A` the `p`-weighted Laplacian over junction ends.
//! Its pattern depends only on the topology, so the sparse Cholesky
//! factorization's ordering and symbolic analysis are computed once and only
//! the numbers change between iterations.
//!
//! As in EPANET:
//!
//! * a law whose gradient falls below [`G_MIN`] (Hazen and Williams' slope
//!   vanishes at zero flow) is replaced by the line of that gradient there;
//! * a closed branch carries nothing (where EPANET keeps a conductance
//!   `1 / CBIG` and its leak), a small proximal term on every head keeping
//!   the system definite where closures isolate junctions; an open valve
//!   without a minor loss has a linear loss of slope `CSMALL`;
//! * check valves close on reverse flow or adverse head, pumps when asked
//!   for more than their shutoff head; PRVs and PSVs are active, open, or
//!   closed, and an active FCV passes its setting. An active PRV fixes its
//!   downstream head and an active PSV its upstream head; they are
//!   eliminated symmetrically (so the pattern never changes), and their
//!   flows come from the balance at the pinned node, lagged one iteration.
//!
//! Heads are known to about ε |h|; a branch in the linear region near zero
//! flow has conductance `1/G_MIN`, about 1e6, so mass balance is asked for
//! no tighter than that rounding allows (about 1e-8 m³/s at heads of tens
//! of metres), a floor EPANET shares under its looser criterion. The same
//! rounding moves the flows a law is judged at, so on a large network the
//! head residual can stop falling above its tolerance. An iteration that no
//! longer improves it, below [`HEAD_STALL_LIMIT`], ends at its best state.
//!
//! Statuses are checked while EPANET's relative flow change criterion
//! (`Σ|Δq| / Σ|q|`) is above [`STATUS_ACCURACY`] and once more when it
//! falls below. With them settled, Newton continues to the head and mass
//! balance tolerances of the formulations it is checked against, and the
//! state is judged by [`check_solution`] like every other solver here.

use faer::linalg::solvers::Solve;
use faer::sparse::linalg::solvers::{Llt, SymbolicLlt};
use faer::sparse::{Pair, SparseColMat, SymbolicSparseColMat};
use faer::{Mat, Side};
use powerio_water::hydraulics::{
    curve_segment, FlowDirection, HydraulicNode, HydraulicSnapshot, LinkLaw,
};
use powerio_water::model::ValveKind;
use serde::{Deserialize, Serialize};

use crate::content::{check_controls, WaterFlowError};
use crate::residuals::{check_solution, HydraulicResiduals};

/// The largest head loss gradient a law keeps, m per m³/s (EPANET's `CBIG`,
/// 1e8 ft/cfs): above it a law is linearised.
const CBIG: f64 = 1e8 * 0.3048 / 0.028_316_846_592;

/// The smallest head loss gradient a law keeps, m per m³/s (EPANET's
/// `RQTOL`, 1e-7 ft/cfs). A larger floor would shrink the mass balance's
/// rounding floor but moves heads by up to 1e-5 m on Net3's short pipes.
pub const G_MIN: f64 = 1e-7 * 0.3048 / 0.028_316_846_592;
/// The proximal weight on every junction's head change, m³/s per m: keeps
/// the system definite where closed branches isolate junctions, and
/// vanishes at convergence.
const PROXIMAL: f64 = 1e-10;
/// The linear head loss slope of an open valve without a minor loss, and of
/// any other lossless link, m per m³/s: EPANET's `CSMALL`, 1e-6 ft/cfs
/// (EPANET 2.2 `hydraul.h`; EPANET computes in ft and cfs), so about
/// 1.08e-5 here. The residual check and NC/NCD state open valves with the
/// same slope.
pub(crate) const CSMALL: f64 = 1e-6 * 0.3048 / 0.028_316_846_592;
/// Head tolerance of the status checks, m (EPANET's `HTOL`, 0.0005 ft).
const HTOL: f64 = 0.0005 * 0.3048;
/// Flow tolerance of the status checks, m³/s (EPANET's `QTOL`, 1e-4 cfs).
const QTOL: f64 = 1e-4 * 0.028_316_846_592;
/// EPANET's default `ACCURACY`: statuses are checked until the relative
/// flow change falls below it.
pub const STATUS_ACCURACY: f64 = 1e-3;
/// How often converged statuses may change and reopen the iteration.
const MAX_REOPEN: usize = 20;
/// The largest head loss residual, relative to the largest head, at which an
/// iteration that has stopped improving counts as converged (rounding grows
/// with the heads), and the range it is held to, m. Rounding leaves up to
/// about 1e-7 m at heads of a few hundred metres.
const HEAD_STALL_LIMIT: f64 = 1e-8;
const HEAD_STALL_RANGE: (f64, f64) = (1e-6, 1e-5);
/// How many iterations may pass without halving the best head loss residual
/// before it counts as stalled. Away from rounding, Newton's method leaves
/// at most 1/e of it on a power law, and half on a blocked constant-power
/// pump.
const STALL_ITERATIONS: usize = 5;
/// The head loss each loss law starts at, m.
const START_LOSS: f64 = 1.0;

/// Solver options.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(default)]
pub struct GgaOptions {
    /// Iterations at most (statuses and Newton together); `0` skips the
    /// algorithm (a simulation then solves with the content model or NC).
    pub max_iterations: usize,
    /// Head loss residual to reach, m. Where rounding stops it above this,
    /// up to 1e-8 of the largest head (at least 1e-6 m, at most 1e-5 m) is
    /// accepted.
    pub head_tolerance: f64,
    /// Mass balance residual to reach, relative to the total demand.
    pub balance_tolerance: f64,
    /// EPANET's `UNBALANCED CONTINUE n`: when `max_iterations` run out, `n`
    /// more iterations with link statuses frozen, then the state is
    /// accepted as unbalanced. `None` (EPANET's `STOP`) fails instead.
    pub unbalanced_continue: Option<usize>,
    /// EPANET's `CHECKFREQ`: pump, check valve and other status checks
    /// every this many iterations, up to `max_check`, then only once the
    /// flows converge (which keeps statuses from cycling).
    pub check_freq: usize,
    /// EPANET's `MAXCHECK`.
    pub max_check: usize,
    /// EPANET's `DAMPLIMIT`: once the relative flow change is at or below
    /// it, each flow update takes 0.6 of its step, until the statuses
    /// settle; `0` never damps.
    pub damp_limit: f64,
}

impl Default for GgaOptions {
    fn default() -> Self {
        Self {
            max_iterations: 200,
            head_tolerance: 1e-9,
            balance_tolerance: 1e-11,
            unbalanced_continue: None,
            check_freq: 2,
            max_check: 10,
            damp_limit: 0.0,
        }
    }
}

/// A solved instant.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct GgaSolution {
    /// m³/s per snapshot link.
    pub flows: Vec<f64>,
    /// m per snapshot node.
    pub heads: Vec<f64>,
    /// Sorted node indices with no hydraulic reference. Ignore the stored
    /// head at these positions when reading pressure or applying controls.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub undefined_heads: Vec<usize>,
    /// m³/s per node (zero without an emitter).
    pub emitter_flows: Vec<f64>,
    /// The iterations ran out and `unbalanced_continue` accepted the state:
    /// its laws and balances may not hold to the tolerances (EPANET's
    /// "system unbalanced"). `residuals` says by how much.
    pub unbalanced: bool,
    pub iterations: usize,
    /// Status checks that changed a status.
    pub status_changes: usize,
    pub residuals: HydraulicResiduals,
    /// Flows, statuses, and heads to start the next solve of the same
    /// network from (the next instant of a simulation). Not serialized.
    #[serde(skip)]
    pub start: GgaStart,
    /// Subset of undefined_heads with nonzero demand that cannot be met.
    pub disconnected: Vec<usize>,
}

/// A warm start for [`solve_gga`]: flows, and the link statuses (open,
/// closed, active) and heads they belong with. Flows alone, with statuses
/// reset, can sit far from any consistent iterate: an active PRV's flow
/// with the valve back at its initial status.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GgaStart {
    flows: Vec<f64>,
    statuses: Vec<St>,
    heads: Vec<f64>,
}

impl GgaStart {
    /// A start from flows only (one per snapshot link), statuses initial.
    #[must_use]
    pub fn from_flows(flows: &[f64]) -> Self {
        Self {
            flows: flows.to_vec(),
            ..Self::default()
        }
    }
}

/// A branch's status.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum St {
    Open,
    Closed,
    /// A control valve at its set point.
    Active,
}

#[derive(Clone, Copy, Debug)]
enum Law {
    /// `r q|q|^(α-1) + m q|q|`; `cv` admits forward flow only.
    Loss {
        r: f64,
        alpha: f64,
        m: f64,
        cv: bool,
    },
    /// Gain `a - b q^c`, forward only.
    Pump { a: f64, b: f64, c: f64 },
    /// Constant power: gain `k / q`, forward only.
    PumpPower { k: f64 },
    /// EPANET's custom curve, `Network::tables[table]` at relative speed
    /// `speed`, forward only; `shutoff` is its head at zero flow.
    PumpTable {
        table: usize,
        speed: f64,
        shutoff: f64,
    },
    /// An emitter: loss `(q / k)^(1/γ)` to a virtual reservoir at `z`.
    Emitter { k: f64, gamma: f64, z: f64 },
    /// A PRV, PSV, PBV or FCV with its setting (head in m, a drop in m, or
    /// a flow in m³/s) and open-valve minor loss.
    Valve {
        kind: ValveKind,
        setting: f64,
        m: f64,
    },
    /// Closed whatever the heads.
    Shut,
}

#[derive(Clone, Copy, Debug)]
struct Branch {
    from: usize,
    /// `None`: the emitter's virtual reservoir.
    to: Option<usize>,
    law: Law,
}

/// Loss and gradient of an open loss law, linear below [`G_MIN`].
fn loss(r: f64, alpha: f64, m: f64, q: f64) -> (f64, f64) {
    let a = q.abs();
    let g = alpha * r * a.powf(alpha - 1.0) + 2.0 * m * a;
    // NaN (0 · ∞ at zero flow) falls to the linear law too.
    if g.is_nan() || g < G_MIN {
        return (G_MIN * q, G_MIN);
    }
    (r * q * a.powf(alpha - 1.0) + m * q * a, g)
}

/// The network as the iteration sees it, fixed across iterations: junction
/// rows, the branches (the links, then one per emitter), the branches at
/// each node, and the matrix's sparsity pattern.
struct Network<'a> {
    nodes: &'a [HydraulicNode],
    /// The matrix row of each junction; `None` for a fixed head.
    row: Vec<Option<usize>>,
    /// Junction rows.
    n: usize,
    branches: Vec<Branch>,
    /// The first `n_links` branches are the snapshot's links.
    n_links: usize,
    /// Each node's emitter branch.
    emitter_branch: Vec<Option<usize>>,
    /// The branches at each node, in branch order.
    incident: Vec<Vec<usize>>,
    /// A diagonal per junction and both triangles per branch between two
    /// junctions; values are refilled in this order.
    pattern: Vec<Pair<usize, usize>>,
    /// Where each branch's off-diagonal pair starts in `pattern`.
    offdiag: Vec<Option<usize>>,
    symbolic: SymbolicSparseColMat<usize>,
    argsort: faer::sparse::Argsort<usize>,
    /// Σ|demand|, m³/s, at least 1e-6.
    total_demand: f64,
    /// Custom pump curves (m³/s, m at nominal speed).
    tables: Vec<Vec<(f64, f64)>>,
    /// The band physical heads fall in, m: no state rises above the highest
    /// fixed head plus the largest pump lift, nor falls as far below the
    /// lowest elevation. An unbalanced state off by more is no state.
    head_band: (f64, f64),
}

impl<'a> Network<'a> {
    fn new(snapshot: &'a HydraulicSnapshot) -> Result<Self, WaterFlowError> {
        let nodes = snapshot.nodes.as_slice();
        let n_nodes = nodes.len();
        let mut row = vec![None; n_nodes];
        let mut n = 0usize;
        for (i, node) in nodes.iter().enumerate() {
            if node.fixed_head.is_none() {
                row[i] = Some(n);
                n += 1;
            }
        }
        let mut tables: Vec<Vec<(f64, f64)>> = Vec::new();
        let mut branches: Vec<Branch> = snapshot
            .links
            .iter()
            .map(|l| Branch {
                from: l.from,
                to: Some(l.to),
                law: match l.law {
                    LinkLaw::PumpTable { ref points, speed } => {
                        let (h0, _) = curve_segment(points, 0.0);
                        tables.push(points.clone());
                        Law::PumpTable {
                            table: tables.len() - 1,
                            speed,
                            shutoff: speed * speed * h0,
                        }
                    }
                    LinkLaw::Resistance {
                        r,
                        alpha,
                        m,
                        direction,
                    } => Law::Loss {
                        r,
                        alpha,
                        m,
                        cv: direction == FlowDirection::Forward,
                    },
                    LinkLaw::PumpCurve { a, b, c } => Law::Pump { a, b, c },
                    LinkLaw::PumpPower { k } => Law::PumpPower { k },
                    LinkLaw::Control { kind, setting, m } => Law::Valve { kind, setting, m },
                    _ => Law::Shut,
                },
            })
            .collect();
        let n_links = branches.len();
        let mut emitter_branch = vec![None; n_nodes];
        for (i, node) in nodes.iter().enumerate() {
            if let (Some((k, gamma)), Some(_)) = (node.emitter, row[i]) {
                if k > 0.0 && gamma > 0.0 {
                    emitter_branch[i] = Some(branches.len());
                    branches.push(Branch {
                        from: i,
                        to: None,
                        law: Law::Emitter {
                            k,
                            gamma,
                            z: node.elevation,
                        },
                    });
                }
            }
        }
        for b in &branches {
            if let Law::Valve { kind, .. } = b.law {
                if !matches!(
                    kind,
                    ValveKind::Prv | ValveKind::Psv | ValveKind::Pbv | ValveKind::Fcv
                ) {
                    return Err(WaterFlowError::Solver(format!(
                        "the global gradient algorithm does not cover {kind:?} valves"
                    )));
                }
            }
        }
        let mut pattern: Vec<Pair<usize, usize>> =
            (0..n).map(|i| Pair { row: i, col: i }).collect();
        let mut offdiag = vec![None; branches.len()];
        for (k, b) in branches.iter().enumerate() {
            if let (Some(i), Some(j)) = (row[b.from], b.to.and_then(|t| row[t])) {
                if i != j {
                    offdiag[k] = Some(pattern.len());
                    pattern.push(Pair { row: i, col: j });
                    pattern.push(Pair { row: j, col: i });
                }
            }
        }
        let (symbolic, argsort) = SymbolicSparseColMat::try_new_from_indices(n, n, &pattern)
            .map_err(|e| WaterFlowError::Solver(format!("pattern: {e:?}")))?;
        let mut incident: Vec<Vec<usize>> = vec![Vec::new(); n_nodes];
        for (k, b) in branches.iter().enumerate() {
            incident[b.from].push(k);
            if let Some(t) = b.to {
                incident[t].push(k);
            }
        }
        let total_demand: f64 = nodes.iter().map(|x| x.demand.abs()).sum::<f64>().max(1e-6);
        let lift = branches
            .iter()
            .map(|b| match b.law {
                Law::Pump { a, .. } => a,
                Law::PumpTable { shutoff, .. } => shutoff,
                Law::Valve { setting, .. } => setting.abs(),
                _ => 0.0,
            })
            .fold(0.0f64, f64::max);
        let top = nodes
            .iter()
            .map(|x| x.fixed_head.unwrap_or(x.elevation))
            .fold(f64::NEG_INFINITY, f64::max);
        let bottom = nodes
            .iter()
            .map(|x| x.elevation)
            .fold(f64::INFINITY, f64::min);
        let span = (top - bottom).max(0.0) + lift;
        let head_band = (bottom - span, top + lift + span);
        Ok(Self {
            nodes,
            row,
            n,
            branches,
            n_links,
            emitter_branch,
            incident,
            pattern,
            offdiag,
            symbolic,
            argsort,
            total_demand,
            tables,
            head_band,
        })
    }

    /// The head at a branch's far end: its node's, or an emitter's
    /// elevation.
    fn far_head(&self, b: &Branch, h: &[f64]) -> f64 {
        b.to.map_or_else(
            || match b.law {
                Law::Emitter { z, .. } => z,
                _ => 0.0,
            },
            |t| h[t],
        )
    }

    /// The flow a pump starts at: half its shutoff head, the middle of a
    /// custom curve, or 1 cfs at constant power, as in EPANET. `None` for
    /// any other law.
    fn pump_start(&self, law: &Law) -> Option<f64> {
        match *law {
            Law::Pump { a, b, c } => Some((a / (2.0 * b)).powf(1.0 / c)),
            Law::PumpPower { .. } => Some(0.028_316_846_592),
            Law::PumpTable { table, speed, .. } => {
                let pts = &self.tables[table];
                Some(speed * 0.5 * (pts[0].0 + pts[pts.len() - 1].0))
            }
            _ => None,
        }
    }

    /// The flow to restart a pump at that Newton's method cannot take from
    /// zero flow: its starting flow. Where the curve is flat at zero
    /// (exponent above one), the first step divides the spare head by
    /// [`G_MIN`], a flow of 1e6 m³/s and more, which between two fixed heads
    /// nothing holds back; at constant power, zero flow is a fixed point.
    /// `None` for a curve that falls from zero flow on: Newton's method
    /// solves it from there, and from a larger flow can overshoot below zero,
    /// which closes the pump again.
    fn restart_flow(&self, law: &Law) -> Option<f64> {
        match *law {
            Law::Pump { c, .. } if c > 1.0 => self.pump_start(law),
            Law::PumpPower { .. } => self.pump_start(law),
            _ => None,
        }
    }

    /// Restart the pumps that opened since `before`: closed, they carried no
    /// flow. `openings` counts each pump's openings in this solve. Near its
    /// shutoff head a pump can overshoot from its starting flow, close and
    /// open again, so each time it starts at a quarter of the flow before.
    fn start_opened_pumps(
        &self,
        before: &[St],
        status: &[St],
        q: &mut [f64],
        openings: &mut [i32],
    ) {
        for (k, b) in self.branches.iter().enumerate() {
            if before[k] == St::Closed && status[k] == St::Open {
                if let Some(start) = self.restart_flow(&b.law) {
                    q[k] = start * 0.25f64.powi(openings[k]);
                    openings[k] += 1;
                }
            }
        }
    }

    /// The first iterate: given flows, statuses, and heads where they fit,
    /// else EPANET's idea of a sized flow without the diameters (the
    /// snapshot keeps resistances): each loss law at the flow that loses
    /// START_LOSS, a pump at half its shutoff head, an FCV at its setting.
    /// Equal small flows would put most pipes in the linear region, whose
    /// conductance of 1/G_MIN sends the first iterate's flows off by orders
    /// of magnitude. Junction heads start at the highest fixed head.
    fn start(&self, start: Option<&GgaStart>) -> (Vec<f64>, Vec<St>, Vec<f64>) {
        let total_demand = self.total_demand;
        let sized = |r: f64, alpha: f64, m: f64| -> f64 {
            if r > 0.0 {
                (START_LOSS / r).powf(1.0 / alpha)
            } else if m > 0.0 {
                (START_LOSS / m).sqrt()
            } else {
                total_demand
            }
        };
        let q: Vec<f64> = self
            .branches
            .iter()
            .enumerate()
            .map(|(k, b)| {
                if let Some((s, flow)) = start.and_then(|s| Some((s, *s.flows.get(k)?))) {
                    // Without its status, a pump without flow may have been
                    // closed when these flows were solved.
                    let restart = if s.statuses.is_empty() && flow < QTOL {
                        self.restart_flow(&b.law)
                    } else {
                        None
                    };
                    return restart.unwrap_or(flow);
                }
                if let Some(q) = self.pump_start(&b.law) {
                    return q;
                }
                match b.law {
                    Law::Loss { r, alpha, m, .. } => sized(r, alpha, m),
                    Law::Valve {
                        kind: ValveKind::Fcv,
                        setting,
                        ..
                    } => setting,
                    Law::Valve { m, .. } => sized(0.0, 2.0, m),
                    _ => 0.0,
                }
            })
            .collect();
        let mut status: Vec<St> = self
            .branches
            .iter()
            .map(|b| match b.law {
                Law::Shut => St::Closed,
                Law::Valve { .. } => St::Active,
                _ => St::Open,
            })
            .collect();
        // A carried status, where it still fits the branch's law.
        if let Some(carried) = start.filter(|s| s.statuses.len() == self.branches.len()) {
            for (k, b) in self.branches.iter().enumerate() {
                let c = carried.statuses[k];
                let fits = match b.law {
                    Law::Shut
                    | Law::Valve {
                        kind: ValveKind::Pbv,
                        ..
                    } => false,
                    Law::Valve { .. } => true,
                    Law::Loss { cv: true, .. }
                    | Law::Pump { .. }
                    | Law::PumpPower { .. }
                    | Law::PumpTable { .. }
                    | Law::Emitter { .. } => c != St::Active,
                    Law::Loss { .. } => false,
                };
                if fits {
                    status[k] = c;
                }
            }
        }
        let nodes = self.nodes;
        let mut h: Vec<f64> = nodes
            .iter()
            .map(|x| x.fixed_head.unwrap_or(x.elevation))
            .collect();
        let max_fixed = nodes
            .iter()
            .filter_map(|x| x.fixed_head)
            .fold(f64::NEG_INFINITY, f64::max);
        if max_fixed.is_finite() {
            for (i, x) in nodes.iter().enumerate() {
                if self.row[i].is_some() {
                    h[i] = max_fixed.max(x.elevation);
                }
            }
        }
        if let Some(s) = start.filter(|s| s.heads.len() == nodes.len()) {
            for (i, r) in self.row.iter().enumerate() {
                if r.is_some() {
                    h[i] = s.heads[i];
                }
            }
        }
        (q, status, h)
    }

    /// Each branch's linearisation `q' = q − y + p Δh` at flows `q` into `p`
    /// and `y`; returns the heads active PRVs and PSVs pin.
    fn coefficients(
        &self,
        q: &[f64],
        status: &[St],
        p: &mut [f64],
        y: &mut [f64],
    ) -> Vec<Option<f64>> {
        let nodes = self.nodes;
        let mut pinned: Vec<Option<f64>> = vec![None; nodes.len()];
        for (k, b) in self.branches.iter().enumerate() {
            let qk = q[k];
            let (pk, yk) = match (b.law, status[k]) {
                // A closed branch carries nothing: it leaves the matrix (its
                // entries stay, at zero). Where that isolates junctions, the
                // proximal term holds the matrix definite.
                (Law::Shut, _) | (_, St::Closed) => (0.0, qk),
                (Law::Loss { r, alpha, m, .. }, _) => {
                    if r <= 0.0 && m <= 0.0 {
                        (1.0 / CSMALL, qk)
                    } else {
                        let (l, g) = loss(r, alpha, m, qk);
                        (1.0 / g, l / g)
                    }
                }
                (Law::Pump { a, b: bb, c }, _) => {
                    let qp = qk.max(0.0);
                    // An exponent below one has an infinite gradient at zero
                    // flow, which would hold the flow there: capped at CBIG,
                    // as EPANET caps it.
                    let g = (c * bb * qp.powf(c - 1.0)).clamp(G_MIN, CBIG);
                    let l = bb * qp.powf(c) - a;
                    (1.0 / g, l / g)
                }
                // EPANET's `pumpcoeff` for constant power: gradient k / q²,
                // linear where that exceeds CBIG (near zero flow) or falls
                // below the floor.
                (Law::PumpPower { k }, _) => {
                    let (g, linear) = power_gradient(k, qk);
                    if !linear {
                        (1.0 / g, -k / qk / g)
                    } else {
                        // Linear, loss −g q (EPANET's `hloss = -hgrad * Q`).
                        (1.0 / g, -qk)
                    }
                }
                // EPANET's `pumpcoeff` for a custom curve: the segment at
                // the homologous flow, gain s² h0 + s r q.
                (Law::PumpTable { table, speed, .. }, _) => {
                    let qp = qk.max(0.0);
                    let (h0, r) = curve_segment(&self.tables[table], qp / speed);
                    let g = (-speed * r).max(G_MIN);
                    let l = -(speed * speed * h0 + speed * r * qp);
                    (1.0 / g, l / g)
                }
                (Law::Emitter { k: ke, gamma, .. }, _) => {
                    let qe = qk.max(0.0);
                    let n_exp = 1.0 / gamma;
                    let r = ke.powf(-n_exp);
                    let (l, g) = loss(r, n_exp, 0.0, qe);
                    (1.0 / g, l / g)
                }
                (Law::Valve { kind, setting, m }, St::Active) => match kind {
                    ValveKind::Prv => {
                        let to = b.to.expect("a valve has two ends");
                        pinned[to] = Some(nodes[to].elevation + setting);
                        // Its flow, lagged, is known at both ends.
                        (0.0, qk - qk.max(0.0))
                    }
                    ValveKind::Psv => {
                        pinned[b.from] = Some(nodes[b.from].elevation + setting);
                        (0.0, qk - qk.max(0.0))
                    }
                    ValveKind::Fcv => (0.0, qk - setting),
                    _ => {
                        // PBV (EPANET's `pbvcoeff`): the open valve's law
                        // where its minor loss exceeds the setting, else a
                        // drop of exactly the setting: q' = q + (Δh −
                        // setting)/CSMALL, whose fixed point is Δh = setting.
                        if setting == 0.0 || m * qk * qk > setting {
                            open_valve(m, qk)
                        } else {
                            (1.0 / CSMALL, setting / CSMALL)
                        }
                    }
                },
                (Law::Valve { m, .. }, St::Open) => open_valve(m, qk),
            };
            p[k] = pk;
            y[k] = yk;
        }
        pinned
    }

    /// Junctions with no conducting path to a fixed or pinned head (an
    /// island behind closed links, or upstream of an active PRV only): their
    /// heads are undefined and their demand cannot be met. EPANET reports
    /// them as disconnected; here they keep their heads and leave the
    /// balance test.
    fn find_floating(
        &self,
        p: &[f64],
        pinned: &[Option<f64>],
        floating: &mut [bool],
        stack: &mut Vec<usize>,
    ) {
        for (i, f) in floating.iter_mut().enumerate() {
            *f = self.row[i].is_some();
        }
        stack.clear();
        for i in 0..floating.len() {
            if self.row[i].is_none() || pinned[i].is_some() {
                floating[i] = false;
                stack.push(i);
            }
        }
        for (k, b) in self.branches.iter().enumerate() {
            if b.to.is_none() && p[k] > 0.0 && floating[b.from] {
                floating[b.from] = false;
                stack.push(b.from);
            }
        }
        while let Some(i) = stack.pop() {
            for &k in &self.incident[i] {
                if p[k] <= 0.0 {
                    continue;
                }
                let b = &self.branches[k];
                let other = if b.from == i { b.to } else { Some(b.from) };
                if let Some(o) = other {
                    if floating[o] {
                        floating[o] = false;
                        stack.push(o);
                    }
                }
            }
        }
    }

    /// Assemble `A h = F` over junctions into `values` (in `pattern`
    /// order); returns `F`.
    #[allow(clippy::too_many_arguments)] // the iterate, in pieces
    fn assemble(
        &self,
        q: &[f64],
        p: &[f64],
        y: &[f64],
        h: &[f64],
        pinned: &[Option<f64>],
        floating: &[bool],
        values: &mut [f64],
    ) -> Vec<f64> {
        let (row, offdiag) = (&self.row, &self.offdiag);
        values.iter_mut().for_each(|v| *v = 0.0);
        let mut f = vec![0.0; self.n];
        for (i, x) in self.nodes.iter().enumerate() {
            if let Some(r) = row[i] {
                f[r] -= x.demand;
            }
        }
        for (k, b) in self.branches.iter().enumerate() {
            let (pk, qy) = (p[k], q[k] - y[k]);
            let ri = row[b.from];
            let rj = b.to.and_then(|t| row[t]);
            // q' = qy + p (h_from - h_to): out of `from`, into `to`.
            if let Some(i) = ri {
                values[i] += pk;
                f[i] -= qy;
            }
            if let Some(j) = rj {
                values[j] += pk;
                f[j] += qy;
            }
            match (ri, rj) {
                (Some(_), Some(_)) => {
                    if let Some(o) = offdiag[k] {
                        values[o] -= pk;
                        values[o + 1] -= pk;
                    }
                }
                (Some(i), None) => f[i] += pk * self.far_head(b, h),
                (None, Some(j)) => f[j] += pk * h[b.from],
                (None, None) => {}
            }
        }
        // A proximal term ε (h' - h) on every junction: definite where
        // closed branches isolate a junction (which then keeps its head),
        // and zero at convergence, where h' = h.
        for (i, r) in row.iter().enumerate() {
            if let Some(r) = r {
                values[*r] += PROXIMAL;
                f[*r] += PROXIMAL * h[i];
            }
        }
        // Pinned heads, eliminated symmetrically: the pattern stays.
        for (node, hp) in pinned.iter().enumerate() {
            let (Some(hp), Some(r)) = (*hp, row[node]) else {
                continue;
            };
            // The branches at `node` only (in branch order, as a scan would
            // meet them): linear in the network, not in valves × branches.
            for &k in &self.incident[node] {
                let b = &self.branches[k];
                let Some(o) = offdiag[k] else { continue };
                let (ri, rj) = (row[b.from], b.to.and_then(|t| row[t]));
                let other = if ri == Some(r) {
                    rj
                } else if rj == Some(r) {
                    ri
                } else {
                    continue;
                };
                let Some(other) = other else { continue };
                // A_other,r = A_r,other = -p: move to the right side.
                f[other] += p[k] * hp;
                values[o] = 0.0;
                values[o + 1] = 0.0;
            }
            values[r] = 1.0;
            f[r] = hp;
        }
        // Floating junctions hold their heads: identity rows, with the
        // couplings inside their island removed (symmetrically).
        if floating.iter().any(|f| *f) {
            for (k, b) in self.branches.iter().enumerate() {
                if let Some(o) = offdiag[k] {
                    if floating[b.from] || b.to.is_some_and(|t| floating[t]) {
                        values[o] = 0.0;
                        values[o + 1] = 0.0;
                    }
                }
            }
            for (i, r) in row.iter().enumerate() {
                if let (true, Some(r)) = (floating[i], r) {
                    values[*r] = 1.0;
                    f[*r] = h[i];
                }
            }
        }
        f
    }

    /// Solve `A h = F` into the junction heads of `h`, with one step of
    /// iterative refinement: conductances span ten orders of magnitude
    /// (1/G_MIN against long pipes), and the balance at convergence is only
    /// as good as this solve. The symbolic factorization is made once.
    fn solve(
        &self,
        values: &[f64],
        f: &[f64],
        symbolic_llt: &mut Option<SymbolicLlt<usize>>,
        h: &mut [f64],
    ) -> Result<(), WaterFlowError> {
        let n = self.n;
        // Conductances span many orders of magnitude, and on a large network
        // rounding can cost the matrix its definiteness (a non-positive
        // pivot). Then the proximal term grows, ε (h' − h) with a larger ε,
        // a few times: its effect vanishes at convergence, where h' = h.
        let max_diag = values[..n].iter().fold(0.0f64, |m, v| m.max(v.abs()));
        let mut shifted_values;
        let mut shifted_f;
        let (mut values, mut f) = (values, f);
        let mut shifts = [0.0, 1e-12, 1e-9, 1e-6].iter().peekable();
        let llt = loop {
            let shift = *shifts.next().expect("the loop returns before running out");
            if shift > 0.0 {
                let eps = shift * max_diag;
                shifted_values = values.to_vec();
                shifted_f = f.to_vec();
                for (i, r) in self.row.iter().enumerate() {
                    if let Some(r) = r {
                        shifted_values[*r] += eps;
                        shifted_f[*r] += eps * h[i];
                    }
                }
                values = &shifted_values;
                f = &shifted_f;
            }
            let a = SparseColMat::new_from_argsort(self.symbolic.clone(), &self.argsort, values)
                .map_err(|e| WaterFlowError::Solver(format!("matrix: {e:?}")))?;
            if symbolic_llt.is_none() {
                *symbolic_llt = Some(
                    SymbolicLlt::try_new(a.symbolic(), Side::Lower)
                        .map_err(|e| WaterFlowError::Solver(format!("ordering: {e:?}")))?,
                );
            }
            match Llt::try_new_with_symbolic(
                symbolic_llt.clone().expect("set above"),
                a.as_ref(),
                Side::Lower,
            ) {
                Ok(llt) => break llt,
                Err(e) if shifts.peek().is_none() => {
                    return Err(WaterFlowError::Solver(format!("factorization: {e:?}")));
                }
                Err(_) => {}
            }
        };
        let mut x = Mat::<f64>::zeros(n, 1);
        for (i, v) in f.iter().enumerate() {
            x[(i, 0)] = *v;
        }
        llt.solve_in_place(x.as_mut());
        let mut res = Mat::<f64>::zeros(n, 1);
        for (i, v) in f.iter().enumerate() {
            res[(i, 0)] = *v;
        }
        for (e, pair) in self.pattern.iter().enumerate() {
            res[(pair.row, 0)] -= values[e] * x[(pair.col, 0)];
        }
        llt.solve_in_place(res.as_mut());
        for i in 0..n {
            x[(i, 0)] += res[(i, 0)];
        }
        for (i, r) in self.row.iter().enumerate() {
            if let Some(r) = r {
                h[i] = x[(*r, 0)];
            }
        }
        Ok(())
    }

    /// The flows the new heads give; then the lagged flows of active PRVs
    /// and PSVs from the balance at the node they pin. Returns them with
    /// EPANET's relative flow change `Σ|Δq| / Σ|q|`.
    ///
    /// A branch with a floating end keeps its flow: the floating heads were
    /// held, not solved, so their differences say nothing, and a branch near
    /// zero flow (conductance up to `1 / G_MIN`) would turn a held
    /// difference of metres into a flow of 1e6 m³/s that the next solve,
    /// once a status change reconnects the island, could not recover from.
    #[allow(clippy::too_many_arguments)] // the iterate, in pieces
    fn new_flows(
        &self,
        q: &[f64],
        y: &[f64],
        p: &[f64],
        h: &[f64],
        status: &[St],
        floating: &[bool],
        relax: f64,
    ) -> (Vec<f64>, f64) {
        let mut new_q = q.to_vec();
        for (k, b) in self.branches.iter().enumerate() {
            if floating[b.from] || b.to.is_some_and(|t| floating[t]) {
                continue;
            }
            new_q[k] = q[k] + relax * (p[k] * (h[b.from] - self.far_head(b, h)) - y[k]);
            // A constant-power pump's law also holds at a negative flow, the
            // root it must not reach: a step past zero halves its flow
            // instead, as EPANET does.
            if matches!(b.law, Law::PumpPower { .. }) && new_q[k] < 0.0 {
                new_q[k] = q[k] / 2.0;
            }
        }
        for (k, b) in self.branches.iter().enumerate() {
            let (Law::Valve { kind, .. }, St::Active) = (b.law, status[k]) else {
                continue;
            };
            let node = match kind {
                ValveKind::Prv => b.to.expect("two ends"),
                ValveKind::Psv => b.from,
                _ => continue,
            };
            // Net flow the valve must carry for `node` to balance.
            let mut others = -self.nodes[node].demand;
            for &j in &self.incident[node] {
                let bj = &self.branches[j];
                if j == k {
                    continue;
                }
                if bj.to == Some(node) {
                    others += new_q[j];
                }
                if bj.from == node {
                    others -= new_q[j];
                }
            }
            // PRV: inflow at its downstream node; PSV: outflow at upstream.
            new_q[k] = if kind == ValveKind::Prv {
                -others
            } else {
                others
            };
        }
        let mut dq_sum = 0.0;
        let mut q_sum = 0.0;
        for (k, nq) in new_q.iter().enumerate() {
            dq_sum += (nq - q[k]).abs();
            q_sum += nq.abs();
        }
        (new_q, dq_sum / q_sum.max(1e-12))
    }

    /// Disconnected islands: one head each, the island's lowest elevation
    /// (zero pressure at its low point, negative above: nothing supplies
    /// it), and no flow on links inside it.
    fn settle_islands(&self, floating: &[bool], h: &mut [f64], q: &mut [f64]) {
        if !floating.iter().any(|f| *f) {
            return;
        }
        let n_nodes = floating.len();
        let mut island = vec![usize::MAX; n_nodes];
        let mut low = Vec::new();
        let mut stack = Vec::new();
        for i0 in 0..n_nodes {
            if !floating[i0] || island[i0] != usize::MAX {
                continue;
            }
            let id = low.len();
            let mut z = f64::INFINITY;
            island[i0] = id;
            stack.push(i0);
            while let Some(i) = stack.pop() {
                z = z.min(self.nodes[i].elevation);
                for &k in &self.incident[i] {
                    let b = &self.branches[k];
                    let other = if b.from == i { b.to } else { Some(b.from) };
                    if let Some(o) = other {
                        if floating[o] && island[o] == usize::MAX {
                            island[o] = id;
                            stack.push(o);
                        }
                    }
                }
            }
            low.push(z);
        }
        for i in 0..n_nodes {
            if floating[i] {
                h[i] = low[island[i]];
            }
        }
        for (k, b) in self.branches.iter().enumerate() {
            if floating[b.from] && b.to.is_some_and(|t| floating[t]) {
                q[k] = 0.0;
            }
        }
    }
}

/// A constant-power pump's gradient `k / q²`, held to [`G_MIN`, `CBIG`]
/// as EPANET holds it (and `CBIG` at zero flow); whether it was held, the
/// law then linear.
fn power_gradient(k: f64, q: f64) -> (f64, bool) {
    let g = k / (q * q);
    if g.is_nan() || g > CBIG {
        (CBIG, true)
    } else if g < G_MIN {
        (G_MIN, true)
    } else {
        (g, false)
    }
}

/// An open valve's law: its minor loss, else a small linear loss.
fn open_valve(m: f64, q: f64) -> (f64, f64) {
    if m > 0.0 {
        let (l, g) = loss(0.0, 2.0, m, q);
        (1.0 / g, l / g)
    } else {
        (1.0 / CSMALL, q)
    }
}

/// Solve `snapshot` from `start` (flows, statuses, and heads of an earlier
/// solve) when given, else from EPANET's start (sized flows, initial
/// statuses).
///
/// # Errors
/// Junctions no source reaches are settled and reported in
/// [`GgaSolution::disconnected`], not refused.
/// [`WaterFlowError::Solver`] when the iterations do not converge (the
/// caller falls back to the content model or NC) or the factorization
/// fails.
pub fn solve_gga(
    snapshot: &HydraulicSnapshot,
    options: GgaOptions,
    start: Option<&GgaStart>,
) -> Result<GgaSolution, WaterFlowError> {
    // Islands behind closed links are settled, not refused: EPANET solves
    // such a network and reports the junctions with demand there.
    check_controls(snapshot, true)?;
    let net = Network::new(snapshot)?;
    let nodes = net.nodes;
    let n_nodes = nodes.len();
    let (mut q, mut status, mut h) = net.start(start);

    let mut values = vec![0.0; net.pattern.len()];
    let mut symbolic_llt: Option<SymbolicLlt<usize>> = None;
    let mut p = vec![0.0; net.branches.len()];
    let mut y = vec![0.0; net.branches.len()];
    let mut floating = vec![false; n_nodes];
    let mut stack: Vec<usize> = Vec::new();
    let mut iterations = 0;
    let mut status_changes = 0;
    let mut openings = vec![0; net.branches.len()];
    let mut statuses_settled = false;
    let mut reopened = 0;
    // EPANET's UNBALANCED CONTINUE: the iteration at which the frozen
    // extra iterations end, once the regular ones have run out.
    let mut frozen_until: Option<usize> = None;
    let mut unbalanced = false;
    let mut relax = 1.0;
    let mut stall = Stall::default();
    loop {
        if options.max_iterations == 0 {
            return Err(WaterFlowError::Solver(
                "the global gradient algorithm is switched off (0 iterations)".into(),
            ));
        }
        match (frozen_until, options.unbalanced_continue) {
            (Some(end), _) if iterations >= end => {
                unbalanced = true;
                break;
            }
            (None, Some(extra)) if iterations >= options.max_iterations => {
                frozen_until = Some(iterations + extra);
                statuses_settled = true;
                if extra == 0 {
                    unbalanced = true;
                    break;
                }
            }
            (None, None) if iterations >= options.max_iterations => {
                return Err(WaterFlowError::Solver(format!(
                    "the global gradient algorithm did not converge in {iterations} iterations"
                )));
            }
            _ => {}
        }
        iterations += 1;

        let pinned = net.coefficients(&q, &status, &mut p, &mut y);
        net.find_floating(&p, &pinned, &mut floating, &mut stack);
        let f = net.assemble(&q, &p, &y, &h, &pinned, &floating, &mut values);
        net.solve(&values, &f, &mut symbolic_llt, &mut h)?;
        let (new_q, rel) = net.new_flows(&q, &y, &p, &h, &status, &floating, relax);
        // A diverged iterate never recovers: report it now rather than
        // iterate on NaN until the limit (the caller falls back).
        if !rel.is_finite() || h.iter().any(|v| !v.is_finite()) {
            return Err(WaterFlowError::Solver(format!(
                "the global gradient algorithm diverged at iteration {iterations}"
            )));
        }
        // Damping keeps statuses from cycling. Once they have settled it
        // would only hold the residual at 0.4 of each step's rounding, far
        // above what a full step leaves; frozen statuses may not fit the
        // flows, so there it stays.
        let damped = !statuses_settled || frozen_until.is_some();
        relax = if damped && options.damp_limit > 0.0 && rel <= options.damp_limit {
            0.6
        } else {
            1.0
        };
        q = new_q;

        // Status checks: every `check_freq` iterations up to `max_check`, then
        // only once the flows have converged (EPANET's schedule, which
        // keeps statuses from cycling against one another). PRVs and PSVs
        // are checked every iteration (EPANET's `valvestatus`): their lagged
        // flows otherwise carry a reversed or impossible flow until the next
        // scheduled check.
        let before = status.clone();
        if !statuses_settled {
            let check = |status: &mut [St], checks| {
                check_statuses(&net.branches, status, &q, &h, nodes, &floating, checks)
            };
            let valve_changes = check(&mut status, Checks::ControlValves);
            status_changes += valve_changes;
            let scheduled =
                iterations % options.check_freq.max(1) == 0 && iterations <= options.max_check;
            if rel < STATUS_ACCURACY || scheduled {
                let changed = check(&mut status, Checks::Others);
                status_changes += changed;
                if changed == 0 && valve_changes == 0 && rel < STATUS_ACCURACY {
                    statuses_settled = true;
                }
            }
            net.start_opened_pumps(&before, &status, &mut q, &mut openings);
            continue;
        }

        // Converged when the laws and balances hold to the tolerances.
        let (head_res, balance_res) = residual_norms(
            &net.branches,
            &net.tables,
            &status,
            &q,
            &h,
            nodes,
            &net.row,
            &floating,
        );
        // A branch in the linear region near zero flow has conductance
        // 1/G_MIN; heads carry rounding of about ε |h|, which that turns
        // into flow. The balance cannot be asked for below that floor.
        let max_p = p.iter().fold(0.0f64, |m, v| m.max(*v));
        let max_h = h.iter().fold(0.0f64, |m, v| m.max(v.abs()));
        let floor = 64.0 * f64::EPSILON * max_p * max_h;
        let balanced =
            balance_res <= (options.balance_tolerance * net.total_demand.max(1.0)).max(floor);
        if head_res <= options.head_tolerance && balanced {
            break;
        }
        // A status that no longer holds reopens the checks, a bounded
        // number of times; not while statuses are frozen.
        if frozen_until.is_none()
            && check_statuses(
                &net.branches,
                &mut status,
                &q,
                &h,
                nodes,
                &floating,
                Checks::All,
            ) > 0
        {
            status_changes += 1;
            reopened += 1;
            if reopened > MAX_REOPEN {
                // UNBALANCED CONTINUE covers every way a solve fails to
                // settle, as in EPANET: keep the last state.
                if options.unbalanced_continue.is_some() {
                    unbalanced = true;
                    break;
                }
                return Err(WaterFlowError::Solver(format!(
                    "statuses kept changing after convergence ({reopened} times)"
                )));
            }
            net.start_opened_pumps(&before, &status, &mut q, &mut openings);
            statuses_settled = false;
            stall = Stall::default();
            if options.damp_limit > 0.0 && rel <= options.damp_limit {
                relax = 0.6;
            }
        } else if frozen_until.is_none()
            && balanced
            && head_res <= (HEAD_STALL_LIMIT * max_h).clamp(HEAD_STALL_RANGE.0, HEAD_STALL_RANGE.1)
            && stall.reached(head_res, &q, &h)
        {
            (q, h) = (stall.flows, stall.heads);
            break;
        }
    }
    net.settle_islands(&floating, &mut h, &mut q);

    let open = |k: usize| status[k] != St::Closed;
    let flows: Vec<f64> = (0..net.n_links)
        .map(|k| if open(k) { q[k] } else { 0.0 })
        .collect();
    let emitter_flows: Vec<f64> = net
        .emitter_branch
        .iter()
        .map(|e| e.map_or(0.0, |k| if open(k) { q[k].max(0.0) } else { 0.0 }))
        .collect();
    let residuals = check_solution(snapshot, &flows, &h, &emitter_flows);
    // A state at all is finite; an unbalanced one, EPANET's to accept, has
    // no law off by more than the heads can span. A diverged iterate fails
    // like any other.
    let r = residuals.max_head_residual;
    let finite = r.is_finite() && residuals.max_balance_residual.is_finite();
    if !finite || unbalanced {
        let (lo, hi) = net.head_band;
        if !finite || r > hi - lo {
            return Err(WaterFlowError::Solver(format!(
                "the global gradient algorithm diverged ({iterations} iterations; a head residual of {r:.3e} m at {})",
                residuals.worst_link.as_deref().unwrap_or("?")
            )));
        }
    }
    Ok(GgaSolution {
        flows,
        heads: h.clone(),
        emitter_flows,
        unbalanced,
        iterations,
        status_changes,
        residuals,
        // EPANET's "disconnected": floating junctions with demand. One
        // without demand loses nothing; its head is still not defined.
        undefined_heads: (0..n_nodes).filter(|&i| floating[i]).collect(),
        disconnected: (0..n_nodes)
            .filter(|&i| floating[i] && nodes[i].demand != 0.0)
            .collect(),
        start: GgaStart {
            flows: q,
            statuses: status,
            heads: h,
        },
    })
}

/// The best state since the statuses settled, and how long ago it was.
#[derive(Default)]
struct Stall {
    /// Its head loss residual, m; `None` before the first within
    /// [`HEAD_STALL_LIMIT`].
    best: Option<f64>,
    flows: Vec<f64>,
    heads: Vec<f64>,
    /// States recorded since the residual last halved.
    count: usize,
}

impl Stall {
    /// Record a balanced state within the limit whose statuses hold; whether
    /// the residual has stopped falling.
    fn reached(&mut self, residual: f64, q: &[f64], h: &[f64]) -> bool {
        let best = self.best.unwrap_or(f64::INFINITY);
        self.count = if residual <= 0.5 * best {
            0
        } else {
            self.count + 1
        };
        if residual < best {
            self.best = Some(residual);
            self.flows = q.to_vec();
            self.heads = h.to_vec();
        }
        self.count >= STALL_ITERATIONS
    }
}

/// Largest head loss residual over open branches (m), under the laws the
/// iteration solves (linear below [`G_MIN`]), and largest junction imbalance
/// (m³/s). [`check_solution`] judges the result by the exact laws.
#[allow(clippy::too_many_arguments)] // the iterate, in pieces
fn residual_norms(
    branches: &[Branch],
    tables: &[Vec<(f64, f64)>],
    status: &[St],
    q: &[f64],
    h: &[f64],
    nodes: &[powerio_water::hydraulics::HydraulicNode],
    row: &[Option<usize>],
    floating: &[bool],
) -> (f64, f64) {
    let mut head: f64 = 0.0;
    let mut balance = vec![0.0; nodes.len()];
    for (k, b) in branches.iter().enumerate() {
        // Inside a floating island heads and flows are held, not solved, and
        // `settle_islands` gives the island its state afterwards: no law to
        // judge there (as no balance is, below).
        if floating[b.from] || b.to.is_some_and(|t| floating[t]) {
            continue;
        }
        let qk = if status[k] == St::Closed { 0.0 } else { q[k] };
        let ht = b.to.map_or_else(
            || match b.law {
                Law::Emitter { z, .. } => z,
                _ => 0.0,
            },
            |t| h[t],
        );
        let dh = h[b.from] - ht;
        let r = match (b.law, status[k]) {
            (_, St::Closed) | (Law::Shut, _) => 0.0,
            (Law::Loss { r, alpha, m, .. }, _) => {
                if r <= 0.0 && m <= 0.0 {
                    (CSMALL * qk - dh).abs()
                } else {
                    (loss(r, alpha, m, qk).0 - dh).abs()
                }
            }
            (Law::Pump { a, b: bb, c }, _) => (bb * qk.max(0.0).powf(c) - a - dh).abs(),
            (Law::PumpPower { k }, _) => {
                let (g, linear) = power_gradient(k, qk);
                if !linear {
                    (-k / qk - dh).abs()
                } else if g == CBIG && -dh >= g * qk {
                    // Blocked: the far side takes no flow, and the halved
                    // flow goes to zero (EPANET's state, its rise capped).
                    g * qk
                } else {
                    (-g * qk - dh).abs()
                }
            }
            (Law::PumpTable { table, speed, .. }, _) => {
                let qp = qk.max(0.0);
                let (h0, r) = curve_segment(&tables[table], qp / speed);
                (-(speed * speed * h0 + speed * r * qp) - dh).abs()
            }
            (Law::Emitter { k: ke, gamma, .. }, _) => {
                let n_exp = 1.0 / gamma;
                (loss(ke.powf(-n_exp), n_exp, 0.0, qk.max(0.0)).0 - dh).abs()
            }
            (
                Law::Valve {
                    kind: ValveKind::Pbv,
                    setting,
                    m,
                },
                St::Active,
            ) => {
                let open_loss = if m > 0.0 {
                    m * qk * qk.abs()
                } else {
                    CSMALL * qk
                };
                if setting == 0.0 || m * qk * qk > setting {
                    (open_loss - dh).abs()
                } else {
                    (setting - dh).abs()
                }
            }
            (Law::Valve { .. }, St::Active) => 0.0,
            (Law::Valve { m, .. }, St::Open) => {
                if m > 0.0 {
                    (loss(0.0, 2.0, m, qk).0 - dh).abs()
                } else {
                    (CSMALL * qk - dh).abs()
                }
            }
        };
        // NaN, which `max` would skip, is no state: infinitely off.
        head = if r.is_nan() {
            f64::INFINITY
        } else {
            head.max(r)
        };
        balance[b.from] -= qk;
        if let Some(t) = b.to {
            balance[t] += qk;
        }
    }
    let mut bal: f64 = 0.0;
    for (i, x) in nodes.iter().enumerate() {
        if row[i].is_some() && !floating[i] {
            let r = (balance[i] - x.demand).abs();
            bal = if r.is_nan() {
                f64::INFINITY
            } else {
                bal.max(r)
            };
        }
    }
    (head, bal)
}

/// Which statuses a check covers.
#[derive(Clone, Copy)]
enum Checks {
    /// PRVs and PSVs.
    ControlValves,
    /// Everything else.
    Others,
    All,
}

/// EPANET's status checks; returns how many statuses changed.
fn check_statuses(
    branches: &[Branch],
    status: &mut [St],
    q: &[f64],
    h: &[f64],
    nodes: &[powerio_water::hydraulics::HydraulicNode],
    floating: &[bool],
    checks: Checks,
) -> usize {
    let mut changed = 0;
    for (k, b) in branches.iter().enumerate() {
        let control_valve = matches!(
            b.law,
            Law::Valve {
                kind: ValveKind::Prv | ValveKind::Psv,
                ..
            }
        );
        match checks {
            Checks::ControlValves if !control_valve => continue,
            Checks::Others if control_valve => continue,
            _ => {}
        }
        let Some(to) = b.to else {
            // Emitter: discharges only.
            let s = if q[k] < -QTOL { St::Closed } else { St::Open };
            if s != status[k] {
                status[k] = s;
                changed += 1;
            }
            continue;
        };
        let (h1, h2) = (h[b.from], h[to]);
        let dh = h1 - h2;
        let s = status[k];
        // A closed link into a junction cut off from every fixed head: the
        // junction's head is held, not solved, so the usual tests cannot
        // see the demand behind it pulling flow through. Open it, and let
        // the next solve decide. A PRV goes active only with the head
        // upstream to hold its setting, else open (EPANET's `prvstatus`
        // from closed, with the island's head below the setting): pinned at
        // a setting the upstream head cannot reach, the island takes a
        // transient of flow it then has to unwind, and a PRV that closes on
        // the unwinding reopens into the island again, a cycle of a few
        // iterations that never settles.
        if s == St::Closed && floating[to] && !floating[b.from] {
            let next = match b.law {
                Law::Loss { cv: true, .. } | Law::Pump { .. } => Some(St::Open),
                Law::Valve {
                    kind: ValveKind::Prv,
                    setting,
                    ..
                } => Some(if h1 >= nodes[to].elevation + setting + HTOL {
                    St::Active
                } else {
                    St::Open
                }),
                Law::Valve {
                    kind: ValveKind::Psv,
                    ..
                } => Some(St::Open),
                _ => None,
            };
            if let Some(next) = next {
                status[k] = next;
                changed += 1;
                continue;
            }
        }
        let next = match b.law {
            Law::Loss { cv: true, .. } => cv_status(s, dh, q[k]),
            Law::Pump { a, .. } => pump_status(s, dh, q[k], a),
            Law::PumpTable { shutoff, .. } => pump_status(s, dh, q[k], shutoff),
            // EPANET never closes a constant-power pump on its own (no
            // shutoff head, no reverse-flow rule); only a tank limit does.
            Law::PumpPower { .. } => St::Open,
            Law::Valve {
                kind: ValveKind::Prv,
                setting,
                m,
            } => {
                if floating[b.from] {
                    // Nothing upstream to draw from: the valve cannot pass
                    // flow either way.
                    St::Closed
                } else {
                    prv_status(
                        s,
                        q[k],
                        h1,
                        h2,
                        nodes[to].elevation + setting,
                        m * q[k] * q[k],
                    )
                }
            }
            Law::Valve {
                kind: ValveKind::Psv,
                setting,
                m,
            } => psv_status(
                s,
                q[k],
                h1,
                h2,
                nodes[b.from].elevation + setting,
                m * q[k] * q[k],
            ),
            Law::Valve {
                kind: ValveKind::Fcv,
                setting,
                ..
            } => fcv_status(s, dh, q[k], setting),
            _ => s,
        };
        if next != s {
            status[k] = next;
            changed += 1;
        }
    }
    changed
}

/// A check valve (EPANET's `cvstatus`): closed against a reverse gradient
/// or flow, open with a forward gradient, unchanged within the tolerance.
fn cv_status(s: St, dh: f64, q: f64) -> St {
    if dh.abs() > HTOL {
        if dh < -HTOL || q < -QTOL {
            St::Closed
        } else {
            St::Open
        }
    } else if q < -QTOL {
        St::Closed
    } else {
        s
    }
}

/// A pump (EPANET's `pumpstatus`): closed when asked for more than its
/// shutoff head `a` (or running backwards); reopened when the rise falls
/// back below it.
fn pump_status(s: St, dh: f64, q: f64, a: f64) -> St {
    if -dh > a + HTOL || (s == St::Open && q < -QTOL) {
        St::Closed
    } else if s == St::Closed && -dh < a - HTOL {
        St::Open
    } else {
        s
    }
}

/// A PRV (EPANET's `prvstatus`) with heads `h1` upstream, `h2` downstream
/// and set head `hset`.
fn prv_status(s: St, q: f64, h1: f64, h2: f64, hset: f64, open_loss: f64) -> St {
    match s {
        St::Active => {
            if q < -QTOL {
                St::Closed
            } else if h1 - open_loss < hset - HTOL {
                St::Open
            } else {
                St::Active
            }
        }
        St::Open => {
            if q < -QTOL {
                St::Closed
            } else if h2 >= hset + HTOL {
                St::Active
            } else {
                St::Open
            }
        }
        St::Closed => {
            if h1 >= hset + HTOL && h2 < hset - HTOL {
                St::Active
            } else if h1 < hset - HTOL && h1 > h2 + HTOL {
                St::Open
            } else {
                St::Closed
            }
        }
    }
}

/// A PSV (EPANET's `psvstatus`) with heads `h1` upstream, `h2` downstream
/// and set head `hset`.
fn psv_status(s: St, q: f64, h1: f64, h2: f64, hset: f64, open_loss: f64) -> St {
    match s {
        St::Active => {
            if q < -QTOL {
                St::Closed
            } else if h2 + open_loss > hset + HTOL {
                St::Open
            } else {
                St::Active
            }
        }
        St::Open => {
            if q < -QTOL {
                St::Closed
            } else if h1 < hset - HTOL {
                St::Active
            } else {
                St::Open
            }
        }
        St::Closed => {
            if h2 > hset + HTOL && h1 > h2 + HTOL {
                St::Open
            } else if h1 >= hset + HTOL && h1 > h2 + HTOL {
                St::Active
            } else {
                St::Closed
            }
        }
    }
}

/// An FCV (EPANET's `fcvstatus`): open (unable to pass its setting) when
/// the heads would reverse it or the open valve passes less; active again
/// once it passes the setting.
fn fcv_status(s: St, dh: f64, q: f64, setting: f64) -> St {
    match s {
        St::Active if dh < -HTOL || q < -QTOL => St::Open,
        St::Open if q >= setting && dh > -HTOL => St::Active,
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use powerio_water::hydraulics::ResistanceOptions;
    use powerio_water::inp::read_inp;

    /// A reservoir feeding junction A; a PRV from A into a zone Z, Z2
    /// (setting 40 m at Z's 10 m: head 50 m), with `demand` L/s at Z2.
    fn zone(demand: f64) -> HydraulicSnapshot {
        let text = format!(
            "[JUNCTIONS]\n A 10 1\n Z 10 0\n Z2 10 {demand}\n\n[RESERVOIRS]\n R 100\n\n\
             [PIPES]\n P1 R A 1000 300 100 0 Open\n PZ Z Z2 2 250 100 0 Open\n\n\
             [VALVES]\n V1 A Z 250 PRV 40 0\n\n\
             [OPTIONS]\n Units LPS\n Headloss H-W\n\n[END]\n"
        );
        let net = read_inp(&text).unwrap().network;
        HydraulicSnapshot::build(&net, 0, ResistanceOptions::default()).unwrap()
    }

    fn node(snap: &HydraulicSnapshot, id: &str) -> usize {
        snap.nodes.iter().position(|n| n.id == id).unwrap()
    }

    fn link(snap: &HydraulicSnapshot, id: &str) -> usize {
        snap.links.iter().position(|l| l.id == id).unwrap()
    }

    /// An island's heads are held, not solved: a branch inside it keeps its
    /// flow, where a Newton step on a held head difference would give a
    /// near-zero-flow pipe (conductance up to 1/G_MIN) a flow of 1e6 m³/s.
    #[test]
    fn a_branch_in_a_floating_island_keeps_its_flow() {
        let snap = zone(1.0);
        let net = Network::new(&snap).unwrap();
        let (q, status, mut h) = net.start(None);
        let (mut p, mut y) = (vec![0.0; net.branches.len()], vec![0.0; net.branches.len()]);
        net.coefficients(&q, &status, &mut p, &mut y);
        let (z, z2, pz) = (node(&snap, "Z"), node(&snap, "Z2"), link(&snap, "PZ"));
        h[z] = 80.0;
        h[z2] = 60.0;
        let mut floating = vec![false; snap.nodes.len()];
        floating[z] = true;
        floating[z2] = true;
        let (new_q, rel) = net.new_flows(&q, &y, &p, &h, &status, &floating, 1.0);
        assert_eq!(new_q[pz].to_bits(), q[pz].to_bits());
        assert!(rel.is_finite());
        // Nor does the held state count against the laws.
        let (head_res, _) = residual_norms(
            &net.branches,
            &net.tables,
            &status,
            &new_q,
            &h,
            &snap.nodes,
            &net.row,
            &floating,
        );
        let floating_none = vec![false; snap.nodes.len()];
        let (head_res_solved, _) = residual_norms(
            &net.branches,
            &net.tables,
            &status,
            &new_q,
            &h,
            &snap.nodes,
            &net.row,
            &floating_none,
        );
        assert!(head_res_solved > 1.0, "{head_res_solved}");
        assert!(
            head_res < head_res_solved,
            "{head_res} vs {head_res_solved}"
        );
    }

    /// A closed PRV into an island reopens, active only with the head
    /// upstream to hold its setting (50 m), else open.
    #[test]
    fn a_closed_prv_reopens_into_an_island_active_only_if_it_can_hold() {
        for (h_up, expected) in [(120.0, St::Active), (45.0, St::Open)] {
            let snap = zone(1.0);
            let net = Network::new(&snap).unwrap();
            let (a, z, z2, v1) = (
                node(&snap, "A"),
                node(&snap, "Z"),
                node(&snap, "Z2"),
                link(&snap, "V1"),
            );
            let mut status = vec![St::Open; net.branches.len()];
            status[v1] = St::Closed;
            let q = vec![0.0; net.branches.len()];
            let mut h: Vec<f64> = snap
                .nodes
                .iter()
                .map(|n| n.fixed_head.unwrap_or(n.elevation))
                .collect();
            h[a] = h_up;
            let mut floating = vec![false; snap.nodes.len()];
            floating[z] = true;
            floating[z2] = true;
            check_statuses(
                &net.branches,
                &mut status,
                &q,
                &h,
                &snap.nodes,
                &floating,
                Checks::ControlValves,
            );
            assert_eq!(status[v1], expected, "upstream {h_up} m");
        }
    }
}
