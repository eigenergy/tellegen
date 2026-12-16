//! A convex lower bound on pump energy: WaterModels.jl's CRD relaxation
//! with its binaries relaxed, priced through Tellegen's theorem, on
//! Clarabel.
//!
//! NC and NCD return certified local optima of nonconvex programs. The
//! bound here is a global statement: no operating point of the same
//! problem draws less. Together they bracket the optimum, and their
//! difference is the most POUNCE's answer can be improved.
//!
//! # Constraints (per period, per unit)
//!
//! * **Pipes and open valves**, CRD: `q = q⁺ − q⁻`, `Δh = d⁺ − d⁻`, with a
//!   direction fraction `y ∈ [0, 1]` (WaterModels' binary, relaxed):
//!   `q⁺ ≤ Q⁺ y`, `q⁻ ≤ Q⁻ (1 − y)`, `d⁺ ≥ y φ(q⁺/y)` (the perspective of
//!   the convex loss, a power cone per term), `d⁺ ≤ (φ(Q⁺)/Q⁺) q⁺` (the
//!   secant), and alike for the reverse direction. `Q±` are the flows the
//!   head bounds allow.
//! * **Check valves**: a flowing fraction `λ`: the forward half of a pipe
//!   on `λ`, plus an idle part whose head difference lies between
//!   `(1 − λ) ΔH_min` and zero.
//! * **Pumps**: a flowing fraction `λ`, `q ≤ λ Q_max`, gain `g = g₁ + g₀`
//!   with the flowing part between the perspective of the upper envelope
//!   `A − B q^c` and the chord of the lower envelope, and `g₁ ≥ 0`; the
//!   idle part between `(1 − λ) A_lo` (the shutoff head at the lowest
//!   speed) and `(1 − λ) G_max`. For a variable-speed pump the envelopes are
//!   the curves at its speed range's ends (`A = a s_max²`, `A_lo = a s_min²`,
//!   and `B`, `B_lo` the extreme values of `b s^(2−c)`).
//! * **Active PRV and PSV** permit only forward flow. An FCV can pass
//!   reverse flow and caps forward flow at its setting.
//! * **Emitters**: `q_e ≤ k p^γ` (convex hypograph) and `q_e` above the
//!   chord of `k p^γ` between the pressure bounds.
//! * Mass balance, pressure floors, and in a schedule the tank balances and
//!   level bounds, exactly.
//!
//! # Objective
//!
//! Pump power `ρ g q · gain / η` is bilinear. Tellegen's theorem rewrites
//! the pumps' hydraulic power over a network state as
//!
//! ```text
//! Σ_pumps q g = Σ_pipes q Δh + Σ_valves q Δh + Σ_emitters q_e (h − z)
//!             + Σ_junctions d h + Σ_emitters q_e z − Σ_fixed heads H Q_out,
//! ```
//!
//! and on a hydraulic state each `q Δh` of a pipe is its dissipation
//! `r |q|^(α+1) + m |q|³` (convex), each emitter's `q_e (h − z)` is
//! `k^(−1/γ) q_e^(1+1/γ)` (convex), and each valve's is nonnegative. Each
//! pump's power variable `P_p ≥ 0` then satisfies
//! `Σ η_max,p P_p ≥ ρ g × (the convex right-hand side)`, with `η_max,p` the
//! pump's best efficiency, and the bound minimises `Σ price_p P_p`. A tank
//! in a schedule is a fixed head whose head is a variable; its term
//! `h_k · inflow_k` is bounded below by McCormick's envelope over the
//! tank's level range and the inflow's range in that period. The inflow
//! range comes from two solves of the period's relaxation alone (the
//! least and greatest inflow it allows), capped by what moves the level
//! across its range in one step. It is usually far narrower than the
//! level range alone allows (on Net1, a tenth), and the envelope's gap,
//! which the per-period power floors cannot recover across periods,
//! shrinks with it.
//!
//! # Tightness
//!
//! The bound is as good as the flow bounds behind the secants and the
//! direction fractions. Here they come from head bounds alone (the
//! junctions' floors below, the highest source plus every pump's shutoff
//! head above), which pins little: the relaxed pipes then hardly tie the
//! junction heads to the tanks', and where demand junctions lie below the
//! sources (Net3) the bound can still fall to zero. It is tight where the
//! hydraulics fix the flows, such as a pump feeding every demand.
//! WaterModels.jl runs optimisation-based bound tightening on every head
//! and flow before its relaxations for this reason; the tank inflow ranges
//! above are that tightening for the few variables that matter most.
//! Without the rest, read a small bound as uninformative, not as a large
//! gap.
//!
//! # Assumptions
//!
//! The bound covers operating points where no flowing pump has a negative
//! gain (no pump runs as a turbine) and needs nonnegative prices, pressure
//! floors at or above the elevation at emitter junctions, and no active
//! PBV. Junctions injecting water need a separate upper head bound.

use clarabel::algebra::CscMatrix;
use clarabel::solver::SupportedConeT::{NonnegativeConeT, PowerConeT, ZeroConeT};
use clarabel::solver::{DefaultSettings, DefaultSolver, IPSolver, SolverStatus, SupportedConeT};
use powerio_water::hydraulics::{FlowDirection, HydraulicSnapshot, LinkLaw, GRAVITY};
use powerio_water::model::ValveKind;
use powerio_water::WaterNetwork;
use serde::{Deserialize, Serialize};

use crate::content::{check_solvable, WaterFlowError, WaterFlowOptions, RETRY_LIMIT};
use crate::nonconvex::{
    EfficiencyModel, EnergyPrices, PumpEnergyProblem, PumpScheduleProblem, WATER_DENSITY,
};

/// A lower bound from the relaxation.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct EnergyBound {
    /// No operating point of the problem has a smaller objective: W for
    /// [`pump_energy_lower_bound`], cost for [`pump_schedule_lower_bound`].
    pub lower_bound: f64,
    /// Interior point iterations, over every attempt.
    pub iterations: u32,
    /// The Clarabel tolerance the bound solved at: the one asked for, or a
    /// looser one (at most 1e-6) after Clarabel stalled. The bound is the
    /// smaller of the primal and dual objectives at that tolerance.
    pub tolerance: f64,
}

// ---------------------------------------------------------------------------
// A small conic program builder.

/// `Σ a_i x_i + c`.
#[derive(Clone, Debug, Default)]
struct Affine {
    terms: Vec<(usize, f64)>,
    constant: f64,
}

impl Affine {
    fn var(v: usize, a: f64) -> Self {
        Self {
            terms: vec![(v, a)],
            constant: 0.0,
        }
    }

    fn constant(c: f64) -> Self {
        Self {
            terms: Vec::new(),
            constant: c,
        }
    }

    fn plus(mut self, other: &Affine, scale: f64) -> Self {
        self.terms
            .extend(other.terms.iter().map(|&(v, a)| (v, a * scale)));
        self.constant += other.constant * scale;
        self
    }

    fn add_var(mut self, v: usize, a: f64) -> Self {
        self.terms.push((v, a));
        self
    }
}

/// Minimise `cost · x` over zero rows, nonnegative rows, and power cones.
#[derive(Default)]
struct Conic {
    cost: Vec<f64>,
    /// `e = 0`.
    zero: Vec<Affine>,
    /// `e ≥ 0`.
    nonneg: Vec<Affine>,
    /// `(x, y, z) ∈ K_pow(α)`: `x^α y^(1−α) ≥ |z|`, `x, y ≥ 0`.
    power: Vec<([Affine; 3], f64)>,
}

impl Conic {
    fn var(&mut self, lo: f64, hi: f64) -> usize {
        let v = self.cost.len();
        self.cost.push(0.0);
        if lo.is_finite() {
            self.nonneg
                .push(Affine::var(v, 1.0).plus(&Affine::constant(-lo), 1.0));
        }
        if hi.is_finite() {
            self.nonneg
                .push(Affine::var(v, -1.0).plus(&Affine::constant(hi), 1.0));
        }
        v
    }

    fn zero(&mut self, e: Affine) {
        self.zero.push(e);
    }

    fn nonneg(&mut self, e: Affine) {
        self.nonneg.push(e);
    }

    /// `u ≥ k |z|^p y^(1−p)` for `p ≥ 1` (`y` the constant one when `None`).
    fn epi_power(&mut self, u: usize, k: f64, z: &Affine, p: f64, y: Option<usize>) {
        if k <= 0.0 {
            return;
        }
        if (p - 1.0).abs() < 1e-12 {
            // u ≥ k z (z ≥ 0 wherever this is used).
            self.nonneg(Affine::var(u, 1.0).plus(z, -k));
            return;
        }
        // (u, y, k^(1/p) z): scaling the flow rather than the epigraph keeps
        // the cone's coefficients near one for a nearly lossless pipe.
        let y = y.map_or_else(|| Affine::constant(1.0), |y| Affine::var(y, 1.0));
        let scaled = Affine::default().plus(z, k.powf(1.0 / p));
        self.power.push(([Affine::var(u, 1.0), y, scaled], 1.0 / p));
    }

    /// `|u| ≤ k x^γ` for `γ ∈ (0, 1)`.
    fn hypo_power(&mut self, u: usize, k: f64, x: &Affine, gamma: f64) {
        self.power.push((
            [x.clone(), Affine::constant(1.0), Affine::var(u, 1.0 / k)],
            gamma,
        ));
    }

    /// Solve; the bound is the smaller of the primal and dual objectives.
    fn solve(self, options: WaterFlowOptions) -> Result<(f64, u32, f64), WaterFlowError> {
        let n = self.cost.len();
        if n == 0 {
            return Err(WaterFlowError::Solver(
                "the relaxation has no variables".into(),
            ));
        }
        let mut rows = Vec::new();
        let mut cols = Vec::new();
        let mut vals = Vec::new();
        let mut b = Vec::new();
        let mut cones: Vec<SupportedConeT<f64>> = Vec::new();
        // s = b − A x with s = e = c + Σ a x: b = c, A = −a.
        let mut push = |e: &Affine, rows: &mut Vec<usize>, b: &mut Vec<f64>| {
            let r = b.len();
            for &(v, a) in &e.terms {
                rows.push(r);
                cols.push(v);
                vals.push(-a);
            }
            b.push(e.constant);
        };
        for e in &self.zero {
            push(e, &mut rows, &mut b);
        }
        if !self.zero.is_empty() {
            cones.push(ZeroConeT(self.zero.len()));
        }
        for e in &self.nonneg {
            push(e, &mut rows, &mut b);
        }
        if !self.nonneg.is_empty() {
            cones.push(NonnegativeConeT(self.nonneg.len()));
        }
        for (es, alpha) in &self.power {
            for e in es {
                push(e, &mut rows, &mut b);
            }
            cones.push(PowerConeT(*alpha));
        }
        let m = b.len();
        let a = CscMatrix::new_from_triplets(m, n, rows, cols, vals);
        let p = CscMatrix::zeros((n, n));
        // The objective at unit size first: equilibration scales the
        // constraints, not the cost, and a large cost stalls some solves.
        // Others solve only as posed; either answer is the same bound.
        let largest = self.cost.iter().fold(0.0_f64, |m, c| m.max(c.abs()));
        let mut scales = vec![1.0];
        if largest > 0.0 && (largest - 1.0).abs() > 1e-12 {
            scales.insert(0, largest);
        }
        let mut iterations = 0;
        let mut last = None;
        for cost_scale in scales {
            let cost: Vec<f64> = self.cost.iter().map(|c| c / cost_scale).collect();
            // Retry a stalled solve looser, to RETRY_LIMIT; the bound reports
            // the tolerance it solved at.
            let mut tolerance = options.tolerance;
            loop {
                let settings: DefaultSettings<f64> = DefaultSettings {
                    verbose: false,
                    tol_gap_abs: tolerance,
                    tol_gap_rel: tolerance,
                    tol_feas: tolerance,
                    max_iter: options.max_iter,
                    ..DefaultSettings::default()
                };
                let mut solver = DefaultSolver::new(&p, &cost, &a, &b, &cones, settings)
                    .map_err(|e| WaterFlowError::Solver(format!("Clarabel setup failed: {e:?}")))?;
                solver.solve();
                let s = &solver.solution;
                iterations += s.iterations;
                match s.status {
                    SolverStatus::Solved | SolverStatus::AlmostSolved
                        if s.obj_val.is_finite() && s.obj_val_dual.is_finite() =>
                    {
                        return Ok((
                            s.obj_val.min(s.obj_val_dual) * cost_scale,
                            iterations,
                            tolerance,
                        ));
                    }
                    SolverStatus::PrimalInfeasible => {
                        return Err(WaterFlowError::Infeasible(
                            "the convex relaxation is infeasible, so the problem is".into(),
                        ));
                    }
                    SolverStatus::InsufficientProgress | SolverStatus::MaxIterations
                        if tolerance < RETRY_LIMIT =>
                    {
                        tolerance = (tolerance * 100.0).min(RETRY_LIMIT);
                    }
                    status => {
                        last = Some(status);
                        break;
                    }
                }
            }
        }
        Err(WaterFlowError::Solver(format!(
            "Clarabel ended with status {:?}",
            last.unwrap_or(SolverStatus::Unsolved)
        )))
    }
}

// ---------------------------------------------------------------------------
// One period.

/// A pump's speed range, as factors on its snapshot curve.
fn speed_range(problem: &PumpEnergyProblem, id: &str) -> Result<(f64, f64), WaterFlowError> {
    match problem.speeds.iter().find(|r| r.pump == id) {
        Some(r) if r.min > 0.0 && r.min <= r.max => Ok((r.min, r.max)),
        Some(_) => Err(WaterFlowError::Solver(format!(
            "speed range of `{id}` must satisfy 0 < min <= max"
        ))),
        None => Ok((1.0, 1.0)),
    }
}

/// `φ⁻¹(Δ)` for `φ(q) = r q^α + m q²`, `q ≥ 0`, by bisection.
fn loss_inverse(r: f64, alpha: f64, m: f64, delta: f64) -> f64 {
    if delta <= 0.0 {
        return 0.0;
    }
    let phi = |q: f64| r * q.powf(alpha) + m * q * q;
    let mut hi = 1.0;
    while phi(hi) < delta {
        hi *= 2.0;
    }
    let mut lo = 0.0;
    for _ in 0..200 {
        let mid = 0.5 * (lo + hi);
        if phi(mid) < delta {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    hi
}

/// What one period contributes to the caller.
struct PeriodOut {
    /// Net flow on each link, per unit (`None` when closed).
    flow: Vec<Option<Affine>>,
    /// The right-hand side of the Tellegen bound, per unit of `Q H`, without
    /// the terms of variable-head tanks (the caller adds those).
    tellegen: Affine,
    /// `(link, best efficiency)` of each running pump.
    pumps: Vec<(usize, f64)>,
}

/// Shared scaling.
#[derive(Clone, Copy)]
struct Scale {
    q: f64,
    h: f64,
}

/// The constraints of one period. `tank_heads[i]`, when set, is node `i`'s
/// head variable and its head range in m.
#[allow(clippy::too_many_lines)] // one block per element kind
fn period(
    conic: &mut Conic,
    snapshot: &HydraulicSnapshot,
    problem: &PumpEnergyProblem,
    tank_heads: &[Option<(usize, f64, f64)>],
    scale: Scale,
) -> Result<PeriodOut, WaterFlowError> {
    let nodes = &snapshot.nodes;
    if nodes
        .iter()
        .any(|n| n.fixed_head.is_none() && n.demand < 0.0)
    {
        return Err(WaterFlowError::Solver(
            "the relaxation has no upper head bound for negative junction demands".into(),
        ));
    }
    let Scale { q: qb, h: hb } = scale;

    // Pump envelopes and the largest head any node can reach.
    let mut envelope = vec![None; snapshot.links.len()];
    let mut lift = 0.0;
    for (li, l) in snapshot.links.iter().enumerate() {
        if let LinkLaw::PumpCurve { a, b, c } = l.law {
            if c < 1.0 {
                return Err(WaterFlowError::Solver(format!(
                    "pump `{}`: the relaxation needs a curve exponent c >= 1",
                    l.id
                )));
            }
            let (smin, smax) = speed_range(problem, &l.id)?;
            let (f1, f2) = (smin.powf(2.0 - c), smax.powf(2.0 - c));
            let up = (a * smax * smax, b * f1.min(f2));
            let lo = (a * smin * smin, b * f1.max(f2));
            lift += up.0;
            envelope[li] = Some((up, lo, c));
        }
    }
    let top = nodes
        .iter()
        .zip(tank_heads)
        .filter_map(|(n, t)| t.map(|t| t.2).or(n.fixed_head))
        .fold(f64::NEG_INFINITY, f64::max)
        + lift;
    let floor = |id: &str| {
        problem
            .pressure_overrides
            .iter()
            .find(|(n, _)| n == id)
            .map_or(problem.min_pressure, |(_, p)| *p)
    };
    // Head bounds (m) and expressions (per unit) of every node.
    let mut bounds = Vec::with_capacity(nodes.len());
    let mut head = Vec::with_capacity(nodes.len());
    for (n, t) in nodes.iter().zip(tank_heads) {
        if let Some((v, lo, hi)) = *t {
            bounds.push((lo, hi));
            head.push(Affine::var(v, 1.0));
        } else if let Some(h) = n.fixed_head {
            bounds.push((h, h));
            head.push(Affine::constant(h / hb));
        } else {
            let lo = n.elevation + floor(&n.id);
            if lo > top {
                return Err(WaterFlowError::Infeasible(format!(
                    "junction `{}` needs a head above any the sources and pumps reach",
                    n.id
                )));
            }
            let v = conic.var(lo / hb, top / hb);
            bounds.push((lo, top));
            head.push(Affine::var(v, 1.0));
        }
    }

    let mut flow = vec![None; snapshot.links.len()];
    let mut tellegen = Affine::default();
    let mut pumps = Vec::new();
    let unit = qb * hb;
    for (li, l) in snapshot.links.iter().enumerate() {
        let (i, j) = (l.from, l.to);
        let dh = head[i].clone().plus(&head[j], -1.0);
        // Head difference range across the link, m.
        let dmax = bounds[i].1 - bounds[j].0;
        let dmin = bounds[i].0 - bounds[j].1;
        match l.law {
            LinkLaw::Closed => {}
            LinkLaw::Resistance {
                r,
                alpha,
                m,
                direction,
            } => {
                if r <= 0.0 && m <= 0.0 {
                    // Use the same SI gradient as the hydraulic equations.
                    // Dropping dissipated power only weakens the bound.
                    let forward = direction == FlowDirection::Forward;
                    let q = conic.var(if forward { 0.0 } else { f64::NEG_INFINITY }, f64::INFINITY);
                    let k = crate::gga::CSMALL * qb / hb;
                    if forward {
                        // A closed check valve can sustain a reverse gradient.
                        conic.nonneg(Affine::var(q, k).plus(&dh, -1.0));
                    } else {
                        conic.zero(dh.add_var(q, -k));
                    }
                    flow[li] = Some(Affine::var(q, 1.0));
                    continue;
                }
                let forward_only = direction == FlowDirection::Forward;
                // y: fraction flowing forward (pipe) or flowing at all (CV).
                let y = conic.var(0.0, 1.0);
                let qp_max = loss_inverse(r, alpha, m, dmax) / qb;
                let qn_max = if forward_only {
                    0.0
                } else {
                    loss_inverse(r, alpha, m, -dmin) / qb
                };
                let mut net = Affine::default();
                let mut drop = Affine::default();
                for (sign, q_max, frac) in [
                    (1.0, qp_max, Affine::var(y, 1.0)),
                    (
                        -1.0,
                        qn_max,
                        Affine::var(y, -1.0).plus(&Affine::constant(1.0), 1.0),
                    ),
                ] {
                    if q_max <= 0.0 {
                        continue;
                    }
                    if forward_only && sign < 0.0 {
                        continue;
                    }
                    let q = conic.var(0.0, q_max);
                    let d = conic.var(0.0, f64::INFINITY);
                    // q ≤ Q · frac.
                    conic.nonneg(Affine::default().plus(&frac, q_max).add_var(q, -1.0));
                    // d ≥ frac φ(q/frac): one perspective cone per term.
                    let fv = if sign > 0.0 {
                        y
                    } else {
                        // 1 − y as its own variable for the cone.
                        let w = conic.var(0.0, 1.0);
                        conic.zero(Affine::var(w, 1.0).plus(&frac, -1.0));
                        w
                    };
                    let mut parts = Affine::var(d, -1.0);
                    for (k, p) in [(r * qb.powf(alpha) / hb, alpha), (m * qb * qb / hb, 2.0)] {
                        if k > 0.0 {
                            let t = conic.var(0.0, f64::INFINITY);
                            conic.epi_power(t, k, &Affine::var(q, 1.0), p, Some(fv));
                            parts = parts.add_var(t, 1.0);
                        }
                    }
                    conic.nonneg(Affine::default().plus(&parts, -1.0)); // d ≥ Σ t
                                                                        // Secant: d ≤ (φ(Q)/Q) q.
                    let qs = q_max * qb;
                    let secant = (r * qs.powf(alpha - 1.0) + m * qs) * qb / hb;
                    conic.nonneg(Affine::var(q, secant).add_var(d, -1.0));
                    // Dissipation q·Δh ≥ r|q|^(α+1) + m|q|³ (perspective).
                    for (k, p) in [
                        (r * qb.powf(alpha + 1.0) / unit, alpha + 1.0),
                        (m * qb.powi(3) / unit, 3.0),
                    ] {
                        if k > 0.0 {
                            let t = conic.var(0.0, f64::INFINITY);
                            conic.epi_power(t, k, &Affine::var(q, 1.0), p, Some(fv));
                            tellegen = tellegen.add_var(t, 1.0);
                        }
                    }
                    net = net.add_var(q, sign);
                    drop = drop.add_var(d, sign);
                }
                if forward_only {
                    // Idle part: (1 − y) ΔH_min ≤ d₀ ≤ 0.
                    let d0 = conic.var(f64::NEG_INFINITY, 0.0);
                    let lo = dmin.min(0.0) / hb;
                    conic.nonneg(
                        Affine::var(d0, 1.0)
                            .plus(&Affine::constant(-lo), 1.0)
                            .add_var(y, lo),
                    );
                    drop = drop.add_var(d0, 1.0);
                }
                conic.zero(dh.plus(&drop, -1.0));
                flow[li] = Some(net);
            }
            LinkLaw::PumpCurve { .. } => {
                let ((a_up, b_up), (a_lo, b_lo), c) =
                    envelope[li].unwrap_or(((0.0, 1.0), (0.0, 1.0), 1.0));
                let lam = conic.var(0.0, 1.0);
                let q_cap = (a_up / b_up).powf(1.0 / c);
                let qn = q_cap / qb;
                let q = conic.var(0.0, qn);
                conic.nonneg(Affine::var(lam, qn).add_var(q, -1.0));
                let g1 = conic.var(0.0, f64::INFINITY);
                let g0 = conic.var(f64::NEG_INFINITY, f64::INFINITY);
                // g1 ≤ λ A − B q^c λ^(1−c).
                let t = conic.var(0.0, f64::INFINITY);
                conic.epi_power(
                    t,
                    b_up * qb.powf(c) / hb,
                    &Affine::var(q, 1.0),
                    c,
                    Some(lam),
                );
                conic.nonneg(
                    Affine::var(lam, a_up / hb)
                        .add_var(t, -1.0)
                        .add_var(g1, -1.0),
                );
                // g1 ≥ λ A_lo − B_lo Q^(c−1) q (chord of the lower curve).
                conic.nonneg(
                    Affine::var(g1, 1.0)
                        .add_var(lam, -a_lo / hb)
                        .add_var(q, b_lo * q_cap.powf(c - 1.0) * qb / hb),
                );
                // (1 − λ) A_lo ≤ g0 ≤ (1 − λ) G_max.
                let g_max = (bounds[j].1 - bounds[i].0).max(a_lo);
                conic.nonneg(
                    Affine::var(g0, 1.0)
                        .plus(&Affine::constant(-a_lo / hb), 1.0)
                        .add_var(lam, a_lo / hb),
                );
                conic.nonneg(
                    Affine::constant(g_max / hb)
                        .add_var(lam, -g_max / hb)
                        .add_var(g0, -1.0),
                );
                // h_to − h_from = g1 + g0.
                conic.zero(dh.plus(&Affine::var(g1, 1.0), 1.0).add_var(g0, 1.0));
                flow[li] = Some(Affine::var(q, 1.0));
                let eta = match &problem.efficiency {
                    EfficiencyModel::Constant(e) => *e,
                    EfficiencyModel::Network => snapshot
                        .pump_energy
                        .iter()
                        .find(|e| e.link == li)
                        .map_or(0.0, |e| e.efficiency.max()),
                };
                if !(eta > 0.0 && eta <= 1.0) {
                    return Err(WaterFlowError::Solver(format!(
                        "pump `{}` has no efficiency in (0, 1]",
                        l.id
                    )));
                }
                pumps.push((li, eta));
            }
            LinkLaw::Control { kind, setting, .. } => {
                let (lo, hi) = match kind {
                    ValveKind::Prv | ValveKind::Psv => (0.0, f64::INFINITY),
                    ValveKind::Fcv => (f64::NEG_INFINITY, setting / qb),
                    _ => {
                        return Err(WaterFlowError::Solver(format!(
                            "valve `{}`: the relaxation does not cover active {kind:?} valves",
                            l.id
                        )))
                    }
                };
                let q = conic.var(lo, hi);
                flow[li] = Some(Affine::var(q, 1.0));
            }
            _ => {
                return Err(WaterFlowError::Solver(format!(
                    "link `{}` has a law the relaxation does not know",
                    l.id
                )))
            }
        }
    }

    // Emitters, mass balance, and the junction and source terms.
    let mut balance: Vec<Affine> = vec![Affine::default(); nodes.len()];
    for (l, f) in snapshot.links.iter().zip(&flow) {
        if let Some(f) = f {
            balance[l.from] = std::mem::take(&mut balance[l.from]).plus(f, -1.0);
            balance[l.to] = std::mem::take(&mut balance[l.to]).plus(f, 1.0);
        }
    }
    for (i, n) in nodes.iter().enumerate() {
        if n.fixed_head.is_some() {
            // −H Q_out = H · (net inflow).
            if tank_heads[i].is_none() {
                tellegen = tellegen.plus(&balance[i], n.fixed_head.unwrap_or(0.0) / hb);
            }
            continue;
        }
        let mut inflow = balance[i].clone();
        // d h.
        tellegen = tellegen.plus(&head[i], n.demand / qb);
        if let Some((k, gamma)) = n.emitter {
            if k > 0.0 && gamma > 0.0 {
                let (lo, hi) = (bounds[i].0 - n.elevation, bounds[i].1 - n.elevation);
                if lo < 0.0 {
                    return Err(WaterFlowError::Solver(format!(
                        "emitter at `{}`: the relaxation needs a pressure floor of at least zero",
                        n.id
                    )));
                }
                let e = conic.var(0.0, f64::INFINITY);
                // Pressure, per unit of H.
                let p = head[i]
                    .clone()
                    .plus(&Affine::constant(-n.elevation / hb), 1.0);
                // q̂_e ≤ (k H^γ / Q) p̂^γ.
                if gamma > 1.0 {
                    return Err(WaterFlowError::Solver(
                        "emitter exponent above one needs a different relaxation".into(),
                    ));
                }
                if gamma == 1.0 {
                    conic.zero(Affine::var(e, 1.0).plus(&p, -k * hb / qb));
                } else {
                    conic.hypo_power(e, k * hb.powf(gamma) / qb, &p, gamma);
                }
                // q̂_e ≥ chord between the pressure bounds.
                let f = |x: f64| k * x.powf(gamma) / qb;
                let slope = if hi > lo {
                    (f(hi) - f(lo)) / ((hi - lo) / hb)
                } else {
                    0.0
                };
                conic.nonneg(
                    Affine::var(e, 1.0)
                        .plus(&Affine::constant(-f(lo) + slope * lo / hb), 1.0)
                        .plus(&p, -slope),
                );
                // q_e z + k^(−1/γ) q_e^(1+1/γ).
                tellegen = tellegen.add_var(e, n.elevation / hb);
                let t = conic.var(0.0, f64::INFINITY);
                let pe = 1.0 + 1.0 / gamma;
                conic.epi_power(
                    t,
                    k.powf(-1.0 / gamma) * qb.powf(pe) / unit,
                    &Affine::var(e, 1.0),
                    pe,
                    None,
                );
                tellegen = tellegen.add_var(t, 1.0);
                inflow = inflow.add_var(e, -1.0);
            }
        }
        conic.zero(inflow.plus(&Affine::constant(-n.demand / qb), 1.0));
    }
    Ok(PeriodOut {
        flow,
        tellegen,
        pumps,
    })
}

fn scale_of<'a>(snapshots: impl IntoIterator<Item = &'a HydraulicSnapshot> + Clone) -> Scale {
    let q = snapshots
        .clone()
        .into_iter()
        .map(|s| s.nodes.iter().map(|n| n.demand.abs()).sum::<f64>())
        .fold(1e-3, f64::max);
    let h = snapshots
        .into_iter()
        .flat_map(|s| s.nodes.iter().filter_map(|n| n.fixed_head))
        .map(f64::abs)
        .fold(1.0, f64::max);
    Scale { q, h }
}

/// Add each pump's power variable (per unit of `ρ g Q H`) and the Tellegen
/// row `Σ η_p P̂_p ≥ T`; returns `(link, variable)`.
fn power_rows(conic: &mut Conic, out: &PeriodOut, tellegen: Affine) -> Vec<(usize, usize)> {
    let mut row = Affine::default().plus(&tellegen, -1.0);
    let vars = out
        .pumps
        .iter()
        .map(|&(li, eta)| {
            let v = conic.var(0.0, f64::INFINITY);
            row = std::mem::take(&mut row).add_var(v, eta);
            (li, v)
        })
        .collect();
    conic.nonneg(row);
    vars
}

/// How far each side of a tank's inflow range is widened past what the
/// solver found, per unit: well above the solver's tolerance.
const RANGE_PAD: f64 = 1e-4;

/// A tank's net inflow over one period's relaxation: the expression, from
/// the period's link flows.
fn tank_inflow(snap: &HydraulicSnapshot, out: &PeriodOut, node: usize) -> Affine {
    let mut inflow = Affine::default();
    for (l, f) in snap.links.iter().zip(&out.flow) {
        if let Some(f) = f {
            if l.to == node {
                inflow = inflow.plus(f, 1.0);
            } else if l.from == node {
                inflow = inflow.plus(f, -1.0);
            }
        }
    }
    inflow
}

/// The least and greatest net inflow (per unit) of the tank at `node` over
/// one period's relaxation alone, with every tank's head free in its level
/// range. The relaxation contains every hydraulic state, so the range holds
/// for each of them; `None` when a side is unbounded or does not solve.
/// Solving for the minimum, the bound takes the dual objective where it is
/// lower, so the range errs wide, never narrow.
fn inflow_range(
    snap: &HydraulicSnapshot,
    problem: &PumpEnergyProblem,
    heads: &[Option<(usize, f64, f64)>],
    node: usize,
    scale: Scale,
    options: WaterFlowOptions,
) -> (Option<f64>, Option<f64>) {
    let side = |sign: f64| -> Option<f64> {
        let mut conic = Conic::default();
        // Fresh head variables for the tanks, in their level ranges.
        let local: Vec<Option<(usize, f64, f64)>> = heads
            .iter()
            .map(|h| h.map(|(_, lo, hi)| (conic.var(lo / scale.h, hi / scale.h), lo, hi)))
            .collect();
        let out = period(&mut conic, snap, problem, &local, scale).ok()?;
        let inflow = tank_inflow(snap, &out, node);
        for &(v, a) in &inflow.terms {
            conic.cost[v] += sign * a;
        }
        // Looser than the bound's own solve: the range only sets an
        // envelope, and is widened by more than the tolerance.
        let loose = WaterFlowOptions {
            tolerance: options.tolerance.max(1e-6),
            ..options
        };
        let (obj, _, _) = conic.solve(loose).ok()?;
        let value = sign * (obj + sign * inflow.constant) - sign * RANGE_PAD;
        value.is_finite().then_some(value)
    };
    // min inflow = min(+inflow); max inflow = −min(−inflow).
    (side(1.0), side(-1.0))
}

/// A lower bound on [`optimize_pump_energy`](crate::optimize_pump_energy)'s
/// minimum total pump power, W.
///
/// # Errors
/// [`WaterFlowError::Infeasible`] when the relaxation, and so the problem,
/// has no feasible point; [`WaterFlowError::Solver`] for an element outside
/// the relaxation's assumptions or a solver failure.
pub fn pump_energy_lower_bound(
    snapshot: &HydraulicSnapshot,
    problem: &PumpEnergyProblem,
    options: WaterFlowOptions,
) -> Result<EnergyBound, WaterFlowError> {
    options.validate()?;
    problem.validate(snapshot)?;
    check_solvable(snapshot, true)?;
    crate::content::refuse_pump_tables(snapshot, "the convex bound")?;
    let scale = scale_of([snapshot]);
    let mut conic = Conic::default();
    let none = vec![None; snapshot.nodes.len()];
    let out = period(&mut conic, snapshot, problem, &none, scale)?;
    let tellegen = out.tellegen.clone();
    for (_, v) in power_rows(&mut conic, &out, tellegen) {
        conic.cost[v] = 1.0;
    }
    let (obj, iterations, tolerance) = conic.solve(options)?;
    Ok(EnergyBound {
        lower_bound: obj * WATER_DENSITY * GRAVITY * scale.q * scale.h,
        iterations,
        tolerance,
    })
}

/// A lower bound on
/// [`optimize_pump_schedule`](crate::optimize_pump_schedule)'s minimum
/// cost (energy cost plus water cost).
///
/// # Errors
/// As [`pump_energy_lower_bound`]; also negative prices, which the bound
/// does not cover.
#[allow(clippy::too_many_lines)] // periods, tanks, and the objective
pub fn pump_schedule_lower_bound(
    net: &WaterNetwork,
    problem: &PumpScheduleProblem,
    options: WaterFlowOptions,
) -> Result<EnergyBound, WaterFlowError> {
    options.validate()?;
    let step = net.times.effective_hydraulic_timestep();
    if step == 0 {
        return Err(WaterFlowError::Solver(
            "the hydraulic time step is zero".into(),
        ));
    }
    let n_periods = problem.periods.unwrap_or_else(|| {
        usize::try_from(net.times.duration / step)
            .unwrap_or(usize::MAX)
            .max(1)
    });
    let snapshots =
        crate::simulation::schedule_snapshots(net, n_periods, step, problem.resistance)?;
    for s in &snapshots {
        problem.energy.validate(s)?;
        check_solvable(s, true)?;
        crate::content::refuse_pump_tables(s, "the convex bound")?;
    }
    let price = |k: usize, li: usize| -> f64 {
        match &problem.prices {
            EnergyPrices::PerPeriod(p) => p.get(k).copied().unwrap_or(f64::NAN),
            EnergyPrices::Network => snapshots[k]
                .pump_energy
                .iter()
                .find(|e| e.link == li)
                .map_or(0.0, |e| e.price),
            _ => 1.0,
        }
    };
    if let EnergyPrices::PerPeriod(p) = &problem.prices {
        if p.len() != n_periods {
            return Err(WaterFlowError::Solver(format!(
                "{} prices for {n_periods} periods",
                p.len()
            )));
        }
    }
    let tanks = &snapshots[0].tanks;
    for t in tanks {
        if t.area.is_none() {
            return Err(WaterFlowError::Solver(format!(
                "tank `{}` has a volume curve; only cylindrical tanks are scheduled",
                snapshots[0].nodes[t.node].id
            )));
        }
    }
    let scale = scale_of(&snapshots);
    let (qb, hb) = (scale.q, scale.h);
    let dt = step as f64;
    let mut conic = Conic::default();
    // Tank heads (per unit) at the start of periods 1..=K.
    let tank_vars: Vec<Vec<usize>> = tanks
        .iter()
        .map(|t| {
            (1..=n_periods)
                .map(|k| {
                    let lo = if k == n_periods && problem.tanks_recover {
                        t.min_head.max(t.initial_head)
                    } else {
                        t.min_head
                    };
                    conic.var(lo / hb, t.max_head / hb)
                })
                .collect()
        })
        .collect();
    let tank_head = |j: usize, k: usize| -> Affine {
        if k == 0 {
            Affine::constant(tanks[j].initial_head / hb)
        } else {
            Affine::var(tank_vars[j][k - 1], 1.0)
        }
    };
    let water_cost_at = problem.water_costs_at(&snapshots[0])?;

    // Cost of one per-unit power over a step, in price units per kWh.
    let power_unit = WATER_DENSITY * GRAVITY * qb * hb * dt / 3.6e6;
    for (k, snap) in snapshots.iter().enumerate() {
        let mut heads = vec![None; snap.nodes.len()];
        if k > 0 {
            for (j, t) in tanks.iter().enumerate() {
                heads[t.node] = Some((tank_vars[j][k - 1], t.min_head, t.max_head));
            }
        }
        let out = period(&mut conic, snap, &problem.energy, &heads, scale)?;
        let mut tellegen = out.tellegen.clone();
        for (j, t) in tanks.iter().enumerate() {
            // Inflow (per unit), and the tank balance.
            let inflow = tank_inflow(snap, &out, t.node);
            let c = dt * qb / (t.area.unwrap_or(f64::NAN) * hb);
            conic.zero(
                tank_head(j, k + 1)
                    .plus(&tank_head(j, k), -1.0)
                    .plus(&inflow, -c),
            );
            // h_k · inflow_k, under McCormick's envelope; in period 0 the
            // tank is a fixed head, which `period` already counted.
            if k > 0 {
                let (lo, hi) = (t.min_head / hb, t.max_head / hb);
                // The inflow's range: what the period's relaxation lets the
                // tank take in or give out, and at most what moves its level
                // across the whole range in one step. The envelope's gap
                // grows with this width, and the relaxation's range is
                // usually far narrower than the level's.
                let (rmin, rmax) =
                    inflow_range(snap, &problem.energy, &heads, t.node, scale, options);
                let span = (hi - lo) / c;
                let mut qlo = rmin.map_or(-span, |q| q.max(-span));
                let mut qhi = rmax.map_or(span, |q| q.min(span));
                if qlo > qhi {
                    // Only numerically: fall back to the level range.
                    (qlo, qhi) = (-span, span);
                }
                let h = tank_head(j, k);
                let w = conic.var(f64::NEG_INFINITY, f64::INFINITY);
                // w ≥ lo q + qlo h − lo qlo,  w ≥ hi q + qhi h − hi qhi.
                for (hl, ql) in [(lo, qlo), (hi, qhi)] {
                    conic.nonneg(
                        Affine::var(w, 1.0)
                            .plus(&inflow, -hl)
                            .plus(&h, -ql)
                            .plus(&Affine::constant(hl * ql), 1.0),
                    );
                }
                tellegen = tellegen.add_var(w, 1.0);
            }
        }
        for (li, v) in power_rows(&mut conic, &out, tellegen) {
            let p = price(k, li);
            if !p.is_finite() || p < 0.0 {
                return Err(WaterFlowError::Solver(format!(
                    "period {k}: the bound needs nonnegative prices, got {p}"
                )));
            }
            conic.cost[v] += p * power_unit;
        }
        // Water drawn: the reservoir's net outflow over the step.
        for (l, f) in snap.links.iter().zip(&out.flow) {
            let Some(f) = f else { continue };
            for (node, sign) in [(l.from, 1.0), (l.to, -1.0)] {
                let mu = water_cost_at[node];
                for &(v, a) in &f.terms {
                    conic.cost[v] += sign * mu * dt * qb * a;
                }
            }
        }
    }
    let (obj, iterations, tolerance) = conic.solve(options)?;
    Ok(EnergyBound {
        lower_bound: obj,
        iterations,
        tolerance,
    })
}
