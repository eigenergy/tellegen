//! Ramp a branch opening from the solved case (zero) to fully open (one).
//! Natural steps solve with active controllers. If these stall, the
//! arclength trace freezes the controller equations at the last accepted
//! point and follows the local solution curve as a diagnostic.

use crate::contingency::error::{invalid, Result};
use serde::{Deserialize, Serialize};

use crate::contingency::ac::chord::{BaseFactor, Chord};
use crate::contingency::ac::model::{AcModel, BusRole, C};
use crate::contingency::ac::newton::{
    self, AcState, AcWorkspace, Aux, ControlCap, PfOptions, PfStatus,
};
use crate::contingency::ac::system::AcSystem;
use crate::contingency::screener::{column, column_mut};
use faer::Mat;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct CpfOptions {
    pub first_step: f64,
    pub max_step: f64,
    pub min_step: f64,

    /// Newton update budget per natural attempt, also bounded by PfOptions.
    pub step_iterations: u32,
    /// Count accepted and rejected steps, including a step too small to advance.
    pub max_controlled_steps: u32,
    /// Initial diagnostic stride. An enlarged stride that crosses
    /// a turn retries at this resolution within the same step budget.
    pub arc_step: f64,
    pub min_arc_step: f64,
    pub max_arc_step: f64,
    pub max_arc_steps: u32,
    pub past_fold: u32,
    pub weakest: usize,
    pub ehv_kv: f64,
}

impl CpfOptions {
    pub fn validate(&self) -> Result<()> {
        for (name, first, min, max) in [
            ("natural", self.first_step, self.min_step, self.max_step),
            (
                "arclength",
                self.arc_step,
                self.min_arc_step,
                self.max_arc_step,
            ),
        ] {
            if ![first, min, max].iter().all(|v| v.is_finite() && *v > 0.0)
                || min > first
                || first > max
            {
                return Err(invalid(format!(
                    "CPF {name} steps require finite 0 < min <= first <= max"
                )));
            }
        }
        if self.past_fold == 0 || !self.ehv_kv.is_finite() || self.ehv_kv < 0.0 {
            return Err(invalid(
                "CPF needs positive fold confirmation and finite nonnegative EHV voltage",
            ));
        }
        Ok(())
    }
}

impl Default for CpfOptions {
    fn default() -> Self {
        CpfOptions {
            first_step: 0.25,
            max_step: 0.25,
            min_step: 1.0 / 1024.0,
            step_iterations: 10,
            max_controlled_steps: 4096,
            arc_step: 0.02,
            min_arc_step: 1e-6,
            max_arc_step: 0.2,
            max_arc_steps: 400,
            past_fold: 3,
            weakest: 10,
            ehv_kv: 300.0,
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[non_exhaustive]
pub struct CpfPoint {
    pub lambda: f64,
    /// Newton corrections at this accepted step, including any accepted
    /// fixed-fraction correction at the end of the controlled path.
    pub iterations: u32,
    pub vmin: f64,
    pub vmin_bus: usize,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[non_exhaustive]
pub struct WeakBus {
    pub bus: usize,
    pub base_kv: f64,
    pub vm: f64,

    /// Signed voltage derivative, pu per unit opening fraction.
    /// Near a fold this can be ill-conditioned even at a small mismatch.
    pub dv_dlambda: f64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum CpfStop {
    #[default]
    Unknown,
    ReachedTarget,
    Fold,
    StepLimit,
    MinimumStep,
    Singular,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[non_exhaustive]
pub struct CpfTrace {
    #[serde(default = "crate::contingency::BusNumbering::missing")]
    pub bus_numbering: crate::contingency::BusNumbering,
    #[serde(default)]
    /// Last path attempted. Check controlled_stop for an operating point.
    pub stop: CpfStop,

    /// Last accepted opening fraction with controllers active.
    pub lambda: f64,
    /// Reason the controlled path ended, retained after a diagnostic arc.
    #[serde(default)]
    pub controlled_stop: CpfStop,
    /// Last attempted power flow, including a rejected step.
    #[serde(default)]
    pub controlled_status: Option<PfStatus>,
    #[serde(default)]
    /// Attempted Newton corrections, including rejected trials.
    pub controlled_iterations: u64,
    /// Total Newton corrections, including rejected arclength steps and
    /// any fixed-fraction sensitivity corrections after a confirmed fold.
    #[serde(default)]
    pub arc_iterations: u64,
    #[serde(default)]
    pub arc_status: Option<PfStatus>,
    /// Opening fraction of the forward-branch sensitivity calculation.
    /// A near-fold sensitivity may receive up to three corrections at
    /// this same fraction without changing the recorded arc trajectory.
    #[serde(default)]
    pub weak_at: Option<f64>,
    pub controlled: Vec<CpfPoint>,

    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unsettled: Vec<ControlCap>,
    pub arclength: Vec<CpfPoint>,
    /// Estimated opening fraction at a confirmed turn of the frozen
    /// equations. Reduce `arc_step` to resolve the turn more closely.
    pub fold: Option<f64>,

    /// A frozen-control diagnostic reached one. Only a controlled
    /// endpoint can become a post-outage operating state.
    pub arc_reached_one: bool,
    pub weakest: Vec<WeakBus>,
    pub weakest_ehv: Vec<WeakBus>,
    pub beyond_limits: usize,
}

pub(crate) struct Outage<'a> {
    pub branches: &'a [u32],
    blocks: Vec<([u32; 4], [C; 4])>,
    ends: Vec<(usize, usize)>,
}

impl<'a> Outage<'a> {
    pub fn new(model: &AcModel, sys: &AcSystem, base: &AcState, branches: &'a [u32]) -> Self {
        let mut blocks = Vec::new();
        let mut ends = Vec::new();
        let mut unique = std::collections::HashSet::new();
        for &e in branches {
            if !base.closed[e as usize] || !unique.insert(e) {
                continue;
            }
            let e = e as usize;
            blocks.push((
                sys.ybus.branch[e],
                model.branches.block(e, &base.tap, &base.shift),
            ));
            ends.push((model.dc.br_from[e], model.dc.br_to[e]));
        }
        Outage {
            branches,
            blocks,
            ends,
        }
    }

    pub fn open(&self, state: &mut AcState) {
        for &e in self.branches {
            state.closed[e as usize] = false;
        }
    }

    pub fn take(&self, state: &mut AcState, dlambda: f64) {
        for &(slots, y) in &self.blocks {
            for (q, &p) in slots.iter().enumerate() {
                state.g[p as usize] -= dlambda * y[q].0;
                state.b[p as usize] -= dlambda * y[q].1;
            }
        }
    }

    fn derivative(&self, state: &AcState, out: &mut [f64]) {
        out.fill(0.0);
        let voltage = |k: usize| (state.vm[k], state.va[k]);
        for (&(_, y), &(f, t)) in self.blocks.iter().zip(&self.ends) {
            let (s_f, s_t) = super::controls::injection_at(y, voltage(f), voltage(t));
            for (k, sk) in [(f, s_f), (t, s_t)] {
                let (p, q) = state.aux[k].physical_rows();
                if p {
                    out[2 * k] -= sk.0;
                }
                if q {
                    out[2 * k + 1] -= sk.1;
                }
            }
        }
    }
}

fn nose(path: &[(f64, f64)]) -> f64 {
    let Some((i, &(_, top))) = path
        .iter()
        .enumerate()
        .max_by(|a, b| a.1 .1.total_cmp(&b.1 .1))
    else {
        return f64::NAN;
    };
    if i == 0 || i + 1 == path.len() {
        return top;
    }
    let [(s0, l0), (s1, l1), (s2, l2)] = [path[i - 1], path[i], path[i + 1]];

    let d01 = (l1 - l0) / (s1 - s0);
    let d12 = (l2 - l1) / (s2 - s1);
    let a = (d12 - d01) / (s2 - s0);
    if !a.is_finite() || a >= 0.0 {
        return top;
    }
    let b = d01 - a * (s0 + s1);
    let s = -b / (2.0 * a);
    let vertex = l0 + d01 * (s - s0) + a * (s - s0) * (s - s1);
    if (s0..=s2).contains(&s) && vertex.is_finite() && vertex >= top {
        vertex
    } else {
        top
    }
}

type Tangent = (Vec<f64>, f64);

fn lowest(model: &AcModel, state: &AcState) -> (f64, usize) {
    let mut best = (f64::INFINITY, 0usize);
    for k in 0..model.dc.n {
        if matches!(state.aux[k], Aux::Dead { .. })
            || matches!(model.buses.role[k], BusRole::Isolated)
            || model.is_star_bus(k)
        {
            continue;
        }
        if state.vm[k] < best.0 {
            best = (state.vm[k], model.dc.report_bus(k));
        }
    }
    best
}

pub(crate) fn trace(
    model: &AcModel,
    sys: &AcSystem,
    base: &AcState,
    outage: &Outage<'_>,
    pf: &PfOptions,
    opts: &CpfOptions,
) -> (CpfTrace, Option<AcState>) {
    let mut out = CpfTrace {
        bus_numbering: model.dc.bus_numbering(),
        ..CpfTrace::default()
    };
    let mut work = AcWorkspace::new(sys);
    let mut at = base.clone();
    outage.open(&mut at);
    let mut lambda = 0.0f64;
    let mut h = opts.first_step;
    let mut seen = newton::Unsettled::default();
    let mut can_correct = false;

    let steps = PfOptions {
        max_iterations: pf.max_iterations.min(opts.step_iterations),
        ..pf.clone()
    };
    let mut factor: Option<Option<BaseFactor>> = None;
    let mut chord = Chord::new(sys);
    out.controlled_stop = CpfStop::StepLimit;
    for _ in 0..opts.max_controlled_steps {
        let target = (lambda + h).min(1.0);
        if target <= lambda {
            out.controlled_stop = CpfStop::MinimumStep;
            break;
        }
        let mut trial = at.clone();
        for f in trial
            .flips
            .iter_mut()
            .filter(|f| **f != crate::contingency::ac::controls::PINNED)
        {
            *f = 0;
        }

        trial.forget_device_records();
        outage.take(&mut trial, target - lambda);
        let base = factor.get_or_insert_with(|| BaseFactor::new(sys, model, &at));
        let on_chord = base.as_ref().map(|base| {
            chord.ready = false;
            chord.carry = false;
            (base, &mut chord)
        });
        let outcome = newton::solve_with(sys, model, &mut trial, &mut work, &steps, on_chord);
        out.controlled_status = Some(outcome.status);
        out.controlled_iterations += u64::from(outcome.iterations);
        let converged = outcome.status == PfStatus::Converged;

        if converged {
            seen.shares |= outcome.unsettled.shares;
            seen.limits |= outcome.unsettled.limits;
            seen.devices |= outcome.unsettled.devices;
            seen.frozen |= outcome.unsettled.frozen;
        }

        if converged && !outcome.unsettled.capped() {
            can_correct = outcome.can_correct && outcome.max_mismatch > 0.;
            at = trial;
            factor = None;
            lambda = target;
            let (vmin, vmin_bus) = lowest(model, &at);
            out.controlled.push(CpfPoint {
                lambda,
                iterations: outcome.iterations,
                vmin,
                vmin_bus,
            });
            if lambda >= 1.0 {
                out.controlled_stop = CpfStop::ReachedTarget;
                break;
            }
            h = (2.0 * h).min(opts.max_step);
        } else {
            h *= 0.5;
            if h < opts.min_step {
                out.controlled_stop = CpfStop::MinimumStep;
                break;
            }
        }
    }
    out.lambda = lambda;
    out.unsettled = seen.caps();
    if lambda >= 1.0 || opts.max_arc_steps == 0 {
        out.stop = out.controlled_stop;
        if lambda < 1.0 && !can_correct {
            return (out, None);
        }
        if let Some(mut d) = slope(sys, model, outage, &at, &mut work) {
            if can_correct {
                refine_controlled(
                    sys,
                    model,
                    outage,
                    pf,
                    &mut work,
                    &mut out,
                    (&mut at, &mut d),
                );
            }
            if lambda >= 1.0 {
                rank_buses(model, sys, opts, pf, &mut out, (lambda, &d, &at));
            }
        }
        return (out, (lambda >= 1.0).then_some(at));
    }
    arclength(
        model,
        sys,
        &at,
        lambda,
        outage,
        pf,
        opts,
        &mut work,
        &mut out,
        can_correct,
    );
    (out, None)
}

#[allow(clippy::too_many_arguments)]
fn arclength(
    model: &AcModel,
    sys: &AcSystem,
    start: &AcState,
    lambda0: f64,
    outage: &Outage<'_>,
    pf: &PfOptions,
    opts: &CpfOptions,
    work: &mut AcWorkspace,
    out: &mut CpfTrace,
    can_correct: bool,
) {
    let n = sys.n;
    let dim = 2 * n;
    let mut st = start.clone();
    let mut lambda = lambda0;

    let mut ab = Mat::<f64>::zeros(dim, 2);

    let tangent = |st: &AcState,
                   work: &mut AcWorkspace,
                   prev: Option<&Tangent>|
     -> Option<(Tangent, Vec<f64>)> {
        let dx = slope(sys, model, outage, st, work)?;
        let norm = dx.iter().fold(1.0_f64, |len, &v| len.hypot(v));
        if !norm.is_finite() {
            return None;
        }
        let mut t: Vec<f64> = dx.iter().map(|v| v / norm).collect();
        let mut tl = 1.0 / norm;
        if let Some((pt, pl)) = prev {
            let dot: f64 = t.iter().zip(pt).map(|(a, b)| a * b).sum::<f64>() + tl * pl;
            if dot < 0.0 {
                t.iter_mut().for_each(|v| *v = -*v);
                tl = -tl;
            }
        }
        Some(((t, tl), dx))
    };
    let Some((mut tan, dvdl)) = tangent(&st, work, None) else {
        out.stop = CpfStop::Singular;
        return;
    };
    out.stop = CpfStop::StepLimit;
    let mut sigma = opts.arc_step;
    let mut peak = (lambda, dvdl, st.clone());
    // Keep the accepted predictor and tangent for the frozen arc. Its
    // initial point can also be the final forward sensitivity sample.
    if can_correct {
        refine_controlled(
            sys,
            model,
            outage,
            pf,
            work,
            out,
            (&mut peak.2, &mut peak.1),
        );
    }
    let mut turned = 0u32;

    let mut path = vec![(0.0f64, lambda)];
    for _ in 0..opts.max_arc_steps {
        let mut trial = st.clone();
        // Clip the final predictor, then constrain its corrector to lambda=1.
        let mut to_target = lambda + sigma * tan.1 >= 1.0;
        let advance = if to_target {
            (1.0 - lambda) / tan.1
        } else {
            sigma
        };
        for k in 0..n {
            trial.va[k] += advance * tan.0[2 * k];
            trial.vm[k] += advance * tan.0[2 * k + 1];
        }
        let mut tl = if to_target {
            1.0
        } else {
            lambda + advance * tan.1
        };
        let (pva, pvm, pl) = (trial.va.clone(), trial.vm.clone(), tl);

        let mut applied = lambda;

        let mut converged = false;
        let mut iterations = 0u32;
        out.arc_status = Some(PfStatus::IterationLimit);
        loop {
            if !tl.is_finite()
                || tl < 0.
                || trial
                    .vm
                    .iter()
                    .zip(&trial.aux)
                    .any(|(&v, a)| !matches!(a, Aux::Dead { .. }) && (!v.is_finite() || v <= 0.0))
            {
                out.arc_status = Some(PfStatus::Diverged);
                break;
            }
            if tl >= 1.0 {
                to_target = true;
                tl = 1.0;
            }
            outage.take(&mut trial, tl - applied);
            applied = tl;
            let worst = newton::mismatch(
                sys,
                model,
                &trial,
                &trial.va,
                &trial.vm,
                &mut work.s,
                &mut work.f,
            );
            let g: f64 = (0..n)
                .map(|k| {
                    tan.0[2 * k] * (trial.va[k] - pva[k])
                        + tan.0[2 * k + 1] * (trial.vm[k] - pvm[k])
                })
                .sum::<f64>()
                + tan.1 * (tl - pl);
            if !worst.is_finite() || !g.is_finite() {
                out.arc_status = Some(PfStatus::Diverged);
                break;
            }
            if worst <= pf.tolerance && (to_target || g.abs() <= pf.tolerance) {
                out.arc_status = Some(PfStatus::Converged);
                converged = true;
                break;
            }
            if iterations == 20 {
                break;
            }
            if !newton::factor_here(sys, model, &trial, work) {
                out.arc_status = Some(PfStatus::Singular);
                break;
            }
            for (r, f) in column_mut(&mut ab, 0).iter_mut().zip(&work.f) {
                *r = -f;
            }
            let rhs_b = column_mut(&mut ab, 1);
            outage.derivative(&trial, rhs_b);
            rhs_b.iter_mut().for_each(|v| *v = -*v);
            if !work.solve(sys, &mut ab) {
                out.arc_status = Some(PfStatus::Singular);
                break;
            }
            let (a, b) = (column(&ab, 0), column(&ab, 1));
            let ta: f64 = tan.0.iter().zip(a).map(|(x, y)| x * y).sum();
            let tb: f64 = tan.0.iter().zip(b).map(|(x, y)| x * y).sum();
            let denom = tb + tan.1;
            if !to_target && (!denom.is_finite() || denom.abs() < 1e-14) {
                out.arc_status = Some(PfStatus::Singular);
                break;
            }
            let dl = if to_target { 0.0 } else { (-g - ta) / denom };
            iterations += 1;
            out.arc_iterations += 1;
            for k in 0..n {
                trial.va[k] += a[2 * k] + b[2 * k] * dl;
                trial.vm[k] += a[2 * k + 1] + b[2 * k + 1] * dl;
            }
            tl += dl;
        }
        if converged && tl == lambda && st.va == trial.va && st.vm == trial.vm {
            // A rounded-away predictor would otherwise repeat one point
            // until the global step budget expired.
            out.stop = CpfStop::MinimumStep;
            break;
        }
        if !converged {
            sigma *= 0.5;
            if sigma < opts.min_arc_step {
                out.stop = CpfStop::MinimumStep;
                break;
            }
            continue;
        }
        let next = tangent(&trial, work, Some(&tan));
        // Resolve a turn at the requested local resolution. A large
        // adaptive stride can cross the nose in a single correction.
        if tl < 1.
            && sigma > opts.arc_step
            && tan.1 > 0.
            && next.as_ref().is_some_and(|((_, dt), _)| *dt < 0.)
        {
            sigma = opts.arc_step;
            continue;
        }
        st = trial;
        lambda = tl;
        path.push((path[path.len() - 1].0 + sigma, lambda));
        let (vmin, vmin_bus) = lowest(model, &st);
        out.arclength.push(CpfPoint {
            lambda,
            iterations,
            vmin,
            vmin_bus,
        });
        let Some((next, d)) = next else {
            if lambda >= 1.0 {
                out.arc_reached_one = true;
                out.stop = CpfStop::ReachedTarget;
            } else {
                out.stop = CpfStop::Singular;
            }
            break;
        };
        tan = next;
        if tan.1 > 0. && lambda > peak.0 {
            peak.0 = lambda;
            peak.1 = d;
            peak.2.clone_from(&st);
        }
        if lambda >= 1.0 {
            out.arc_reached_one = true;
            out.stop = CpfStop::ReachedTarget;
            break;
        }
        if tan.1 < 0.0 {
            turned += 1;
            if turned >= opts.past_fold {
                out.fold = Some(nose(&path));
                out.stop = CpfStop::Fold;
                break;
            }
        } else {
            turned = 0;
        }
        sigma = if iterations <= 4 {
            (1.5 * sigma).min(opts.max_arc_step)
        } else {
            sigma
        };
    }

    if out.stop == CpfStop::Fold && peak.0 > lambda0 {
        out.arc_iterations += refine_peak(sys, model, outage, work, st, &mut peak, pf.tolerance);
    }
    rank_buses(model, sys, opts, pf, out, (peak.0, &peak.1, &peak.2));
}

// A small mismatch can still leave a large voltage error near a turn.
// Estimate it with the tangent's exact factor at the last natural point.
// Try at most one remaining correction, without restarting the search.
fn refine_controlled(
    sys: &AcSystem,
    model: &AcModel,
    outage: &Outage<'_>,
    pf: &PfOptions,
    work: &mut AcWorkspace,
    out: &mut CpfTrace,
    (at, d): (&mut AcState, &mut Vec<f64>),
) {
    let Some(last) = out.controlled.last_mut() else {
        return;
    };
    let tol = pf.tolerance;
    let before = newton::mismatch_from_power(sys, model, at, &at.va, &at.vm, &work.s, &mut work.f);
    if before == 0. || before > tol || !newton::factored_step(sys, work) {
        return;
    }
    let step = column(&work.rhs, 0);
    // At a simple fold the leading residual varies quadratically in
    // voltage. Skip motion below the per-unit roundoff scale or within
    // the requested tolerance. Keep the same local bound as the fold.
    let floor = tol.max(f64::EPSILON.sqrt());
    if step.iter().skip(1).step_by(2).all(|x| x.abs() <= floor)
        || step.iter().any(|x| x.abs() > tol.sqrt())
    {
        return;
    }
    let mut trial = at.clone();
    out.controlled_iterations += 1;
    for k in 0..sys.n {
        trial.va[k] += step[2 * k];
        trial.vm[k] += step[2 * k + 1];
    }
    let balance = terminal_balance(sys, model, outage, at, last.lambda, work);
    if balance > tol {
        return;
    }
    // Validate the actual controls with no further Newton updates.
    let check = PfOptions {
        max_iterations: 0,
        ..pf.clone()
    };
    let result = newton::solve(sys, model, &mut trial, work, &check);
    if result.status != PfStatus::Converged
        || result.unsettled.capped()
        || result.max_mismatch >= before
        || trial.aux != at.aux
        || trial.limit != at.limit
        || trial.hold != at.hold
        || trial.qg != at.qg
        || trial.assigned != at.assigned
        || trial.regulator != at.regulator
        || trial.shunt_b != at.shunt_b
        || trial.tap != at.tap
        || trial.shift != at.shift
        || terminal_balance(sys, model, outage, &trial, last.lambda, work) >= balance
    {
        return;
    }
    let Some(next) = slope(sys, model, outage, &trial, work) else {
        return;
    };
    // Preserve the dominant voltage tangent across the correction.
    let mut gain = 0.0_f64;
    let mut change = 0.0_f64;
    for (a, b) in d.iter().zip(&next).skip(1).step_by(2) {
        gain = gain.max(a.abs());
        change = change.max((b - a).abs());
    }
    if change >= 0.5 * gain {
        return;
    }
    (last.vmin, last.vmin_bus) = lowest(model, &trial);
    last.iterations += 1;
    *at = trial;
    *d = next;
}

// Improve the diagnostic at fixed λ without changing any accepted arc point.
// Reuse the final arc state as scratch. Return the number of corrections tried.
fn refine_peak(
    sys: &AcSystem,
    model: &AcModel,
    outage: &Outage<'_>,
    work: &mut AcWorkspace,
    mut trial: AcState,
    peak: &mut (f64, Vec<f64>, AcState),
    tol: f64,
) -> u64 {
    // At a simple turn |dV/dλ|² grows inversely with distance to the fold.
    // Scale the roundoff indicator by local diagonal admittance. A short
    // line can lose significant digits even for moderate voltage slopes.
    let mut gain = 0.0f64;
    let mut sensitive = false;
    for (pair, &slot) in peak.1.chunks_exact(2).zip(&sys.ybus.diag) {
        let p = slot as usize;
        let scale = (peak.2.g[p].abs() + peak.2.b[p].abs()).max(1.);
        gain = gain.max(pair[1].abs());
        sensitive |= pair[1].powi(4) * f64::EPSILON * scale >= 1.;
    }
    // Even without roundoff, an accepted arc point can carry the full
    // mismatch tolerance. Near a simple fold a residual of order tol can
    // perturb the relative slope by order gain² * tol. Refine once this
    // estimate reaches sqrt(tol), before it consumes half the digits.
    if !sensitive && gain.powi(4) * tol < 1. {
        return 0;
    }
    let mut iterations = 0;
    trial.clone_from(&peak.2);
    // Require contracting changes and keep the total motion below
    // half the original gain, so the dominant tangent cannot flip.
    let mut remaining = 0.5 * gain;
    let mut previous = remaining;
    for attempt in 0..3 {
        if attempt > 0 {
            // Only the voltage changed at this fixed fraction.
            trial.va.copy_from_slice(&peak.2.va);
            trial.vm.copy_from_slice(&peak.2.vm);
        }
        let Some(corrected) = refine(
            sys,
            model,
            outage,
            &mut trial,
            work,
            (peak.0, tol),
            &mut iterations,
        ) else {
            break;
        };
        let mut change = 0.0f64;
        let mut next_gain = 0.0f64;
        for (a, b) in peak.1.iter().zip(&corrected).skip(1).step_by(2) {
            change = change.max((a - b).abs());
            next_gain = next_gain.max(b.abs());
        }
        if change >= previous.min(remaining) {
            break;
        }
        peak.1 = corrected;
        std::mem::swap(&mut trial, &mut peak.2);

        // Newton roughly squares the relative error near a simple
        // turn. A change below ε^(1/8) suggests a remaining error
        // of order ε^(1/4) or less in the peak voltage slope.
        if (next_gain - gain).abs() <= gain * f64::EPSILON.sqrt().sqrt().sqrt() {
            break;
        }
        remaining -= change;
        previous = change;
        gain = next_gain;
    }
    iterations
}

// Sum terminal powers from the series voltage differences. Subtracting
// large, rounded entries of YV can swamp the correction near a fold.
fn terminal_balance(
    sys: &AcSystem,
    model: &AcModel,
    outage: &Outage<'_>,
    st: &AcState,
    lambda: f64,
    work: &mut AcWorkspace,
) -> f64 {
    for (k, s) in work.s.iter_mut().enumerate() {
        let v2 = st.vm[k].powi(2);
        *s = (st.gs[k] * v2, -st.bs[k] * v2);
    }
    for (e, &closed) in st.closed.iter().enumerate() {
        if !closed {
            continue;
        }
        let (i, j) = (model.dc.br_from[e], model.dc.br_to[e]);
        let y = model.branches.model(e, &st.tap, &st.shift, None);
        // Refer the from voltage to the line side, with the to angle zero.
        let (sin, cos) = (st.va[i] - st.va[j] - y.shift).sin_cos();
        let (u, v) = (st.vm[i] / y.tap, st.vm[j]);
        let (re, im) = (u * cos, u * sin);
        let drop = u.mul_add(cos, -v);
        let ir = y.series.re * drop - y.series.im * im;
        let ii = y.series.im * drop + y.series.re * im;
        work.s[i].0 += re * ir + im * ii + u * u * y.from_charging.re;
        work.s[i].1 += im * ir - re * ii - u * u * y.from_charging.im;
        work.s[j].0 += -v * ir + v * v * y.to_charging.re;
        work.s[j].1 += v * ii - v * v * y.to_charging.im;
    }
    // An opening retains the original branch block, including charging.
    let v = |i: usize| (st.vm[i], st.va[i]);
    for (&(_, y), &(i, j)) in outage.blocks.iter().zip(&outage.ends) {
        let (a, b) = super::controls::injection_at(y, v(i), v(j));
        for (k, s) in [(i, a), (j, b)] {
            work.s[k].0 += (1. - lambda) * s.0;
            work.s[k].1 += (1. - lambda) * s.1;
        }
    }
    newton::mismatch_from_power(sys, model, st, &st.va, &st.vm, &work.s, &mut work.f)
}

// One fixed-parameter Newton correction, with the same controls and
// branch status. Never resume the path or promote it to an operating point.
fn refine(
    sys: &AcSystem,
    model: &AcModel,
    outage: &Outage<'_>,
    st: &mut AcState,
    work: &mut AcWorkspace,
    (lambda, tol): (f64, f64),
    iterations: &mut u64,
) -> Option<Vec<f64>> {
    let err = terminal_balance(sys, model, outage, st, lambda, work);
    if err == 0.
        || err > tol
        || !newton::factor_here(sys, model, st, work)
        || !newton::factored_step(sys, work)
    {
        return None;
    }
    let step = column(&work.rhs, 0);
    // At a simple turn the leading residual is quadratic in displacement.
    // A larger update leaves the local neighborhood of the arc point.
    if step.iter().any(|x| x.abs() > tol.sqrt()) {
        return None;
    }
    *iterations += 1;
    for k in 0..sys.n {
        st.va[k] += step[2 * k];
        st.vm[k] += step[2 * k + 1];
        if st.vm[k] <= 0. && !matches!(st.aux[k], Aux::Dead { .. }) {
            return None;
        }
    }
    let worst = newton::mismatch(sys, model, st, &st.va, &st.vm, &mut work.s, &mut work.f);
    if worst > tol || terminal_balance(sys, model, outage, st, lambda, work) > tol {
        return None;
    }
    slope(sys, model, outage, st, work)
}

// Refactor at the corrected point. The last corrector uses a different
// voltage and can give a wrong tangent sign close to a fold.
fn slope(
    sys: &AcSystem,
    model: &AcModel,
    outage: &Outage<'_>,
    st: &AcState,
    work: &mut AcWorkspace,
) -> Option<Vec<f64>> {
    newton::injections(sys, st, &st.va, &st.vm, &mut work.s);
    if !newton::factor_here(sys, model, st, work) {
        return None;
    }
    let rhs = column_mut(&mut work.rhs, 0);
    outage.derivative(st, rhs);
    rhs.iter_mut().for_each(|v| *v = -*v);
    work.solve_rhs(sys).then(|| column(&work.rhs, 0).to_vec())
}

fn rank_buses(
    model: &AcModel,
    sys: &AcSystem,
    opts: &CpfOptions,
    pf: &PfOptions,
    out: &mut CpfTrace,
    peak: (f64, &[f64], &AcState),
) {
    let (lambda, d, at) = peak;
    out.weak_at = Some(lambda);
    let mut weak: Vec<WeakBus> = (0..model.dc.n)
        .filter(|&k| {
            !matches!(at.aux[k], Aux::Dead { .. })
                && !matches!(model.buses.role[k], BusRole::Isolated)
                && !model.is_star_bus(k)
                && d[2 * k + 1].abs() > 1e-12
        })
        .map(|k| WeakBus {
            bus: model.dc.report_bus(k),
            base_kv: model.buses.base_kv[k],
            vm: at.vm[k],
            dv_dlambda: d[2 * k + 1],
        })
        .collect();
    weak.sort_by(|a, b| b.dv_dlambda.abs().total_cmp(&a.dv_dlambda.abs()));
    out.weakest_ehv = weak
        .iter()
        .filter(|w| w.base_kv >= opts.ehv_kv)
        .take(opts.weakest)
        .copied()
        .collect();
    weak.truncate(opts.weakest);
    out.weakest = weak;
    out.beyond_limits = super::limits::beyond_rows(model, sys, at, pf.tolerance).len();
}

#[cfg(test)]
mod tests;
