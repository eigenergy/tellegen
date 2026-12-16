//! Reactive bounds and voltage regulation. A machine at a reactive
//! limit gives up its voltage constraint until the release test passes.

use serde::{Deserialize, Serialize};

use crate::contingency::ac::model::{AcModel, TapTarget, C};
use crate::contingency::ac::newton::{
    self, AcState, AcWorkspace, Aux, Controls, Start, STATED_AT_LIMIT,
};
use crate::contingency::ac::system::AcSystem;
use crate::contingency::screener::{column, column_mut};

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "mismatch", rename_all = "snake_case")]
#[non_exhaustive]
pub enum QLimits {
    Ignore,
    #[default]
    Immediately,
    AfterMismatch(f64),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Switching {
    #[default]
    All,
    OneAtATime,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QLimit {
    #[default]
    Free,
    Max,
    Min,
}

pub const MAX_FLIPS: u8 = 3;

pub(crate) const PINNED: u8 = u8::MAX;

pub(crate) const NO_SHUNT: u32 = u32::MAX;

const ONE_TARGET: f64 = 1e-9;

pub(crate) fn requirement(model: &AcModel, state: &AcState, s: &[C], k: usize) -> f64 {
    let c = state.q_load(model, k);
    let v = state.vm[k];
    s[k].1 + c[0] + c[1] * v + c[2] * v * v - state.q_fixed[k]
}

fn q_range(model: &AcModel, state: &AcState, k: usize) -> (f64, f64) {
    match state.regulator[k] {
        NO_SHUNT => (state.q_min[k], state.q_max[k]),
        d => {
            let shunt = &model.switched_shunts[d as usize];
            let v2 = state.vm[k] * state.vm[k];
            let b = state.shunt_b[d as usize];
            ((shunt.bmin - b) * v2, (shunt.bmax - b) * v2)
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct LimitCheck {
    pub switching: Switching,
    pub tol: f64,
    pub settling: bool,
    pub machines: bool,
}

pub(crate) fn enforce_q_limits(
    sys: &AcSystem,
    model: &AcModel,
    state: &mut AcState,
    s: &[C],
    check: &LimitCheck,
) -> usize {
    let n = model.dc.n;
    let (tol, settling) = (check.tol, check.settling);
    let mut switched = 0usize;
    let mut restored = false;

    let mut over: Vec<(usize, QLimit, f64)> = Vec::new();
    for k in 0..n {
        let Some((bus, vs)) = state.hold[k] else {
            continue;
        };
        if !check.machines && state.regulator[k] == NO_SHUNT {
            continue;
        }
        match state.limit[k] {
            QLimit::Free => {
                let q = requirement(model, state, s, k);
                let (lo, hi) = q_range(model, state, k);
                if q > hi + tol {
                    over.push((k, QLimit::Max, q - hi));
                } else if q < lo - tol {
                    over.push((k, QLimit::Min, lo - q));
                }
            }
            limit if state.flips[k] < MAX_FLIPS || (settling && state.flips[k] != PINNED) => {
                let v = state.vm[bus as usize];
                let release = match limit {
                    QLimit::Max => v > vs,
                    QLimit::Min => v < vs,
                    QLimit::Free => false,
                };
                if release {
                    state.limit[k] = QLimit::Free;
                    state.aux[k] = Aux::Hold { bus, vs };
                    state.qg[k] = state.q_fixed[k];
                    state.flips[k] += 1;
                    switched += 1;

                    if state.regulator[k] == NO_SHUNT {
                        restored |=
                            crate::contingency::ac::share::restore_followers(model, state, s, k);
                    }
                }
            }
            _ => {}
        }
    }
    if check.switching == Switching::OneAtATime && over.len() > 1 {
        let worst = over
            .iter()
            .copied()
            .max_by(|a, b| a.2.partial_cmp(&b.2).unwrap_or(std::cmp::Ordering::Equal))
            .expect("nonempty");
        over = vec![worst];
    }
    let mut pinned = false;
    for (k, limit, _) in over {
        state.limit[k] = limit;
        state.aux[k] = Aux::Q;
        state.qg[k] = state.q_fixed[k];
        match state.regulator[k] {
            NO_SHUNT => {
                state.qg[k] += match limit {
                    QLimit::Max => state.q_max[k],
                    _ => state.q_min[k],
                };

                pinned |= crate::contingency::ac::share::pin_followers(model, state, k, limit);
            }
            d => {
                let shunt = &model.switched_shunts[d as usize];
                let end = match limit {
                    QLimit::Max => shunt.bmax,
                    _ => shunt.bmin,
                };
                apply_move(sys, model, state, d as usize, end);
            }
        }
        switched += 1;
    }
    if pinned || restored {
        state.refresh_injections(model);
    }
    switched
}

pub(crate) fn regulate_shunts(
    sys: &AcSystem,
    model: &AcModel,
    state: &mut AcState,
    devices: &DeviceSet,
    start: Start,
) {
    let one_target = |shunt: &crate::contingency::ac::model::SwitchedShunt| {
        shunt.continuous && shunt.vhigh - shunt.vlow <= ONE_TARGET
    };
    if !devices.shunts.allows(true) {
        for k in 0..state.regulator.len() {
            if state.regulator[k] != NO_SHUNT {
                state.regulator[k] = NO_SHUNT;
                state.hold[k] = None;
                state.limit[k] = QLimit::Free;
                if matches!(state.aux[k], Aux::Hold { .. }) {
                    state.aux[k] = Aux::Q;
                }
                state.qg[k] = state.q_fixed[k];
            }
        }
        return;
    }
    if !model.switched_shunts.iter().any(one_target) {
        return;
    }

    let n = model.dc.n;
    let zz = state.zz.clone();
    let group = |k: usize| zz[k] as usize;
    let mut held = vec![false; n];
    for k in 0..n {
        if matches!(state.aux[k], Aux::Ref { .. }) {
            held[group(k)] = true;
        }
        if let Some((r, _)) = state.hold[k] {
            held[group(r as usize)] = true;
        }
    }
    for (d, shunt) in model.switched_shunts.iter().enumerate() {
        let (k, c) = (shunt.bus as usize, shunt.control_bus as usize);
        if !one_target(shunt)
            || !state.shunt_on[d]
            || state.hold[k].is_some()
            || !matches!(state.aux[k], Aux::Q)
            || matches!(state.aux[c], Aux::Dead { .. })
            || held[group(c)]
        {
            continue;
        }
        let vs = shunt.vlow;
        state.regulator[k] = d as u32;
        state.hold[k] = Some((c as u32, vs));
        state.aux[k] = Aux::Hold { bus: c as u32, vs };
        state.limit[k] = QLimit::Free;
        held[group(c)] = true;
        if start != Start::Solved {
            state.set_group_voltage(model, c, vs);
            continue;
        }
        let (b, v) = (state.shunt_b[d], state.vm[c]);
        let (limit, end) = if b >= shunt.bmax - STATED_AT_LIMIT && v < vs {
            (QLimit::Max, shunt.bmax)
        } else if b <= shunt.bmin + STATED_AT_LIMIT && v > vs {
            (QLimit::Min, shunt.bmin)
        } else {
            continue;
        };
        state.limit[k] = limit;
        state.aux[k] = Aux::Q;
        apply_move(sys, model, state, d, end);
    }
}

pub(crate) fn fold_shunts(sys: &AcSystem, model: &AcModel, state: &mut AcState, s: &[C]) -> bool {
    let mut moved = false;
    for k in 0..state.regulator.len() {
        let d = state.regulator[k];
        if d == NO_SHUNT
            || state.limit[k] != QLimit::Free
            || !matches!(state.aux[k], Aux::Hold { .. })
        {
            continue;
        }
        let d = d as usize;
        let shunt = &model.switched_shunts[d];
        let q = requirement(model, state, s, k);
        let next =
            (state.shunt_b[d] + q / (state.vm[k] * state.vm[k])).clamp(shunt.bmin, shunt.bmax);
        if next != state.shunt_b[d] {
            apply_move(sys, model, state, d, next);
            moved = true;
        }
    }
    moved
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Moves {
    #[default]
    None,
    Continuous,
    All,
}

impl Moves {
    pub fn allows(self, continuous: bool) -> bool {
        match self {
            Moves::None => false,
            Moves::Continuous => continuous,
            Moves::All => true,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct DeviceSet {
    pub shunts: Moves,
    pub taps: Moves,
    pub phase_shifters: Moves,
}

impl DeviceSet {
    pub fn new(model: &AcModel, controls: &Controls) -> DeviceSet {
        let case = model.case_controls;
        DeviceSet {
            shunts: if model.switched_shunts.is_empty() {
                Moves::None
            } else {
                controls.switched_shunts.moves(case.switched_shunts)
            },
            taps: controls.taps.moves(case.taps),
            phase_shifters: controls.phase_shifters.moves(case.phase_shifters),
        }
    }

    fn any(&self, model: &AcModel) -> bool {
        self.shunts != Moves::None
            || (!model.tap_controls.is_empty()
                && (self.taps != Moves::None || self.phase_shifters != Moves::None))
    }
}

const MAX_REVERSALS: u8 = 2;

pub(crate) fn freeze(state: &mut AcState, d: usize) {
    state.reversals[d] = u8::MAX;
}

fn band_miss(value: f64, low: f64, high: f64) -> f64 {
    (low - value).max(value - high)
}

fn outside(model: &AcModel, state: &AcState, d: usize) -> f64 {
    let shunt = &model.switched_shunts[d];
    let v = state.vm[shunt.control_bus as usize];
    if v < shunt.vlow {
        v - shunt.vlow
    } else if v > shunt.vhigh {
        v - shunt.vhigh
    } else {
        0.0
    }
}

pub(crate) fn frozen_outside(model: &AcModel, state: &AcState) -> bool {
    let dead = |k: usize| matches!(state.aux[k], Aux::Dead { .. });
    let nshunts = model.switched_shunts.len();
    state
        .reversals
        .iter()
        .enumerate()
        // Include devices stopped by the same reversal guard as plan_devices.
        // Explicitly frozen devices use u8::MAX and pass this check too.
        .filter(|&(_, &r)| r > MAX_REVERSALS)
        .any(|(d, _)| {
            if d < nshunts {
                let c = model.switched_shunts[d].control_bus as usize;
                return !dead(c) && outside(model, state, d) != 0.0;
            }
            let tap = &model.tap_controls[d - nshunts];
            let e = tap.branch as usize;
            match tap.target {
                TapTarget::Voltage { bus, low, high, .. } => {
                    let k = bus as usize;
                    !dead(k) && band_miss(state.vm[k], low, high) > 0.0
                }
                TapTarget::Flow { low, high } => {
                    let (sf, _) = injection(model, state, e, state.tap[e], state.shift[e]);
                    let tol = flow_tolerance(model, low, high);
                    state.closed[e] && !(low - tol..=high + tol).contains(&sf.0)
                }
            }
        })
}

pub(crate) fn rest(model: &AcModel, state: &mut AcState, d: usize) {
    state.rest[d] = outside(model, state, d);
}

fn rests(model: &AcModel, state: &AcState, d: usize) -> bool {
    let (at, now) = (state.rest[d], outside(model, state, d));
    at != 0.0 && at.signum() == now.signum() && now.abs() <= at.abs() + 1e-9
}

pub(crate) fn worsened(model: &AcModel, state: &AcState, devices: &[usize]) -> Vec<usize> {
    devices
        .iter()
        .copied()
        .filter(|&d| {
            let Some(shunt) = model.switched_shunts.get(d) else {
                return false;
            };
            let c = shunt.control_bus as usize;
            if shunt.continuous || !state.shunt_on[d] || matches!(state.aux[c], Aux::Dead { .. }) {
                return false;
            }
            outside(model, state, d).abs() > state.last_miss[d] + 1e-9
        })
        .collect()
}

const MIN_REACH: f64 = 1e-3;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Round {
    pub moved: usize,
    pub continuous: usize,
}

fn flow_tolerance(model: &AcModel, low: f64, high: f64) -> f64 {
    const MW: f64 = 0.5;
    const OF_WIDTH: f64 = 1e-3;
    (MW / model.dc.base_mva).max(OF_WIDTH * (high - low))
}

const MAX_SHIFT_STEP: f64 = 0.1;

#[derive(Clone, Copy, Debug)]
struct Move {
    device: usize,
    to: f64,
    miss: f64,
    continuous: bool,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Plan {
    pub round: Round,
    moves: Vec<Move>,
}

impl Plan {
    pub fn devices(&self) -> Vec<usize> {
        self.moves.iter().map(|m| m.device).collect()
    }

    pub fn truncate(&mut self, n: usize) {
        self.moves.truncate(n);
        self.recount();
    }

    pub fn without(&mut self, devices: &[usize]) {
        self.moves.retain(|m| !devices.contains(&m.device));
        self.recount();
    }

    pub fn moves(&self, d: usize) -> bool {
        self.moves.iter().any(|m| m.device == d)
    }

    pub fn only(&mut self, d: usize) {
        self.moves.retain(|m| m.device == d);
        self.recount();
    }

    fn recount(&mut self) {
        self.round = Round {
            moved: self.moves.len(),
            continuous: self.moves.iter().filter(|m| m.continuous).count(),
        };
    }
}

fn releases(model: &AcModel, state: &AcState, c: usize, v: f64, dq: f64) -> bool {
    (0..state.hold.len()).any(|j| {
        let Some((bus, vs)) = state.hold[j] else {
            return false;
        };
        let past = match state.limit[j] {
            QLimit::Max => v > vs,
            QLimit::Min => v < vs,
            QLimit::Free => false,
        };
        if bus as usize != c || !past || state.flips[j] == PINNED {
            return false;
        }
        let (lo, hi) = q_range(model, state, j);
        hi - lo >= dq
    })
}

pub(crate) fn plan_devices(
    sys: &AcSystem,
    model: &AcModel,
    state: &mut AcState,
    work: &mut AcWorkspace,
    devices: &DeviceSet,
    scale: f64,
) -> Plan {
    let mut round = Round::default();
    if !devices.any(model) {
        return Plan::default();
    }
    let alive = |state: &AcState, k: usize| !matches!(state.aux[k], Aux::Dead { .. });
    let mut moves: Vec<Move> = Vec::new();
    let mut factored = false;
    let nshunts = model.switched_shunts.len();
    if devices.shunts != Moves::None {
        for (d, shunt) in model.switched_shunts.iter().enumerate() {
            let (k, c) = (shunt.bus as usize, shunt.control_bus as usize);
            if !devices.shunts.allows(shunt.continuous)
                || !state.shunt_on[d]
                || state.regulator[k] == d as u32
                || !alive(state, k)
                || !alive(state, c)
                || state.reversals[d] > MAX_REVERSALS
            {
                continue;
            }
            let v = state.vm[c];
            let up = if v < shunt.vlow {
                true
            } else if v > shunt.vhigh {
                false
            } else {
                continue;
            };
            let b = state.shunt_b[d];
            let miss = band_miss(v, shunt.vlow, shunt.vhigh);
            let next = if shunt.continuous {
                let end = if up { shunt.bmax } else { shunt.bmin };
                if (end - b).abs() <= 1e-12 || !matches!(state.aux[k], Aux::Q) {
                    continue;
                }
                if !factored {
                    factored = newton::factor_here(sys, model, state, work);
                    if !factored {
                        return Plan::default();
                    }
                }

                let Some(lambda_q) = adjoint_entry(sys, work, 2 * c + 1, 2 * k + 1) else {
                    continue;
                };
                let dv_db = lambda_q * state.vm[k] * state.vm[k];
                if dv_db.abs() < 1e-12 {
                    continue;
                }
                let target = if up { shunt.vlow } else { shunt.vhigh };
                (b + scale * (target - v) / dv_db).clamp(shunt.bmin, shunt.bmax)
            } else {
                if rests(model, state, d) {
                    continue;
                }
                let next = if up {
                    match shunt.positions.iter().find(|&&p| p > b + 1e-12) {
                        Some(&p) => p,
                        None => continue,
                    }
                } else {
                    match shunt.positions.iter().rev().find(|&&p| p < b - 1e-12) {
                        Some(&p) => p,
                        None => continue,
                    }
                };

                if matches!(state.aux[k], Aux::Q) {
                    if !factored {
                        factored = newton::factor_here(sys, model, state, work);
                        if !factored {
                            return Plan::default();
                        }
                    }
                    if let Some(lambda_q) = adjoint_entry(sys, work, 2 * c + 1, 2 * k + 1) {
                        let dq = state.vm[k] * state.vm[k] * (next - b);
                        let after = v + lambda_q * dq;
                        if band_miss(after, shunt.vlow, shunt.vhigh) > miss + 1e-9
                            && !releases(model, state, c, after, dq.abs())
                        {
                            rest(model, state, d);
                            continue;
                        }
                    }
                }
                next
            };
            if (next - b).abs() > 1e-12 {
                round.continuous += usize::from(shunt.continuous);
                moves.push(Move {
                    device: d,
                    to: next,
                    miss,
                    continuous: shunt.continuous,
                });
            }
        }
    }
    for (i, tap) in model.tap_controls.iter().enumerate() {
        let d = nshunts + i;
        let e = tap.branch as usize;
        let (f, t) = (model.dc.br_from[e], model.dc.br_to[e]);
        let enabled = match tap.target {
            TapTarget::Voltage { .. } => devices.taps,
            TapTarget::Flow { .. } => devices.phase_shifters,
        }
        .allows(tap.step == 0.0);
        if !enabled
            || !state.closed[e]
            || !alive(state, f)
            || !alive(state, t)
            || state.reversals[d] > MAX_REVERSALS
        {
            continue;
        }
        let shift = matches!(tap.target, TapTarget::Flow { .. });
        let u = if shift { state.shift[e] } else { state.tap[e] };
        let (value, low, high, watched, sense) = match tap.target {
            TapTarget::Voltage {
                bus,
                low,
                high,
                rises,
            } => {
                if !alive(state, bus as usize) {
                    continue;
                }
                let sense = if rises { 1.0 } else { -1.0 };
                (state.vm[bus as usize], low, high, Some(bus as usize), sense)
            }
            TapTarget::Flow { low, high } => {
                let (sf, _) = injection(model, state, e, state.tap[e], state.shift[e]);
                let tol = flow_tolerance(model, low, high);
                if (low - tol..=high + tol).contains(&sf.0) {
                    continue;
                }
                (sf.0, low, high, None, 0.0)
            }
        };
        let target = if value < low {
            low
        } else if value > high {
            high
        } else {
            continue;
        };

        if watched.is_some() {
            let up = (target - value) * sense > 0.0;
            let stays = if tap.step > 0.0 {
                (tap_position(tap, u, up) - u).abs() <= 1e-12
            } else {
                (u - if up { tap.max } else { tap.min }).abs() <= 1e-12
            };
            if stays {
                continue;
            }
        }
        if !factored {
            factored = newton::factor_here(sys, model, state, work);
            if !factored {
                return Plan::default();
            }
        }
        let Some(slope) = sensitivity(sys, model, state, work, e, shift, watched) else {
            continue;
        };

        if slope.abs() * (tap.max - tap.min) < MIN_REACH {
            continue;
        }
        let slope = if watched.is_some() {
            slope.abs() * sense
        } else {
            slope
        };
        let miss = band_miss(value, low, high);
        let next = if tap.step > 0.0 {
            tap_position(tap, u, (target - value) / slope > 0.0)
        } else {
            let step = (target - value) / slope;
            let step = if shift {
                step.clamp(-MAX_SHIFT_STEP, MAX_SHIFT_STEP)
            } else {
                step
            };
            (u + scale * step).clamp(tap.min, tap.max)
        };
        if (next - u).abs() > 1e-12 {
            round.continuous += usize::from(tap.step == 0.0);
            moves.push(Move {
                device: d,
                to: next,
                miss,
                continuous: tap.step == 0.0,
            });
        }
    }
    round.moved = moves.len();
    Plan { round, moves }
}

pub(crate) fn apply_plan(sys: &AcSystem, model: &AcModel, state: &mut AcState, plan: &Plan) {
    let nshunts = model.switched_shunts.len();
    for &Move {
        device: d,
        to: next,
        miss,
        ..
    } in &plan.moves
    {
        let dir: i8 = if d < nshunts {
            if next > state.shunt_b[d] {
                1
            } else {
                -1
            }
        } else {
            let tap = &model.tap_controls[d - nshunts];
            let e = tap.branch as usize;
            let u = if matches!(tap.target, TapTarget::Flow { .. }) {
                state.shift[e]
            } else {
                state.tap[e]
            };
            if next > u {
                1
            } else {
                -1
            }
        };
        if state.last_move[d] != 0 && state.last_move[d] != dir {
            state.reversals[d] = state.reversals[d].saturating_add(1);
        }
        state.last_move[d] = dir;
        state.last_miss[d] = miss;

        if d < nshunts {
            state.rest[d] = 0.0;
        }
        apply_move(sys, model, state, d, next);
    }
}

fn tap_position(tap: &crate::contingency::ac::model::TapControl, u: f64, up: bool) -> f64 {
    let at = (u - tap.min) / tap.step;
    let steps = ((tap.max - tap.min) / tap.step).round();
    let to = if up {
        (at + 1e-9).floor() + 1.0
    } else {
        (at - 1e-9).ceil() - 1.0
    };
    tap.min + to.clamp(0.0, steps) * tap.step
}

pub(crate) fn apply_move(
    sys: &AcSystem,
    model: &AcModel,
    state: &mut AcState,
    d: usize,
    next: f64,
) {
    let nshunts = model.switched_shunts.len();
    if d < nshunts {
        let k = model.switched_shunts[d].bus as usize;
        let delta = next - state.shunt_b[d];
        state.shunt_b[d] = next;
        state.bs[k] += delta;
        state.b[sys.ybus.diag[k] as usize] += delta;
        return;
    }
    let tap = &model.tap_controls[d - nshunts];
    let e = tap.branch as usize;
    let affected = model.branches.affected(e);
    let old =
        affected.map(|edge| edge.map(|edge| model.branches.block(edge, &state.tap, &state.shift)));
    if matches!(tap.target, TapTarget::Flow { .. }) {
        state.shift[e] = next;
    } else {
        state.tap[e] = next;
    }
    for (edge, old) in affected.into_iter().zip(old) {
        let Some(edge) = edge.filter(|&edge| state.closed[edge]) else {
            continue;
        };
        let new = model.branches.block(edge, &state.tap, &state.shift);
        for ((slot, a), b) in sys.ybus.branch[edge].iter().zip(old.unwrap()).zip(new) {
            state.g[*slot as usize] += b.0 - a.0;
            state.b[*slot as usize] += b.1 - a.1;
        }
    }
}

fn adjoint_entry(sys: &AcSystem, work: &mut AcWorkspace, col: usize, row: usize) -> Option<f64> {
    let adj = column_mut(&mut work.adj, 0);
    adj.fill(0.0);
    adj[col] = 1.0;
    newton::adjoint(sys, work).then(|| column(&work.adj, 0)[row])
}

pub(crate) fn injection(
    model: &AcModel,
    state: &AcState,
    e: usize,
    tap: f64,
    shift: f64,
) -> (C, C) {
    let (f, t) = (model.dc.br_from[e], model.dc.br_to[e]);
    injection_at(
        model
            .branches
            .block_at(e, &state.tap, &state.shift, Some((e, tap, shift))),
        (state.vm[f], state.va[f]),
        (state.vm[t], state.va[t]),
    )
}

pub(super) fn injection_at(block: [C; 4], from: (f64, f64), to: (f64, f64)) -> (C, C) {
    let v = |(vm, va): (f64, f64)| (vm * va.cos(), vm * va.sin());
    let (vf, vt) = (v(from), v(to));
    let [yff, yft, ytf, ytt] = block;
    let mul = |a: C, b: C| (a.0 * b.0 - a.1 * b.1, a.0 * b.1 + a.1 * b.0);
    let i_f = (
        mul(yff, vf).0 + mul(yft, vt).0,
        mul(yff, vf).1 + mul(yft, vt).1,
    );
    let i_t = (
        mul(ytf, vf).0 + mul(ytt, vt).0,
        mul(ytf, vf).1 + mul(ytt, vt).1,
    );
    (mul(vf, (i_f.0, -i_f.1)), mul(vt, (i_t.0, -i_t.1)))
}

fn sensitivity(
    sys: &AcSystem,
    model: &AcModel,
    state: &AcState,
    work: &mut AcWorkspace,
    e: usize,
    shift: bool,
    watched: Option<usize>,
) -> Option<f64> {
    let (f, t) = (model.dc.br_from[e], model.dc.br_to[e]);
    let h = 1e-6;
    let (tap, sh) = (state.tap[e], state.shift[e]);

    let derivatives = model.branches.affected(e).map(|edge| {
        edge.filter(|&edge| state.closed[edge]).map(|edge| {
            let (f, t) = (model.dc.br_from[edge], model.dc.br_to[edge]);
            let at = |delta: f64| {
                let (tap, sh) = if shift {
                    (tap, sh + delta)
                } else {
                    (tap + delta, sh)
                };
                injection_at(
                    model
                        .branches
                        .block_at(edge, &state.tap, &state.shift, Some((e, tap, sh))),
                    (state.vm[f], state.va[f]),
                    (state.vm[t], state.va[t]),
                )
            };
            let (plus, minus) = (at(h), at(-h));
            let difference = |a: C, b: C| ((a.0 - b.0) / (2.0 * h), (a.1 - b.1) / (2.0 * h));
            (
                edge,
                difference(plus.0, minus.0),
                difference(plus.1, minus.1),
            )
        })
    });
    let adj = column_mut(&mut work.adj, 0);
    adj.fill(0.0);
    let direct = match watched {
        Some(c) => {
            adj[2 * c + 1] = 1.0;
            0.0
        }
        None => {
            let block = model.branches.block(e, &state.tap, &state.shift);
            let p = |from, to| injection_at(block, from, to).0 .0;
            let (vf, vt) = ((state.vm[f], state.va[f]), (state.vm[t], state.va[t]));
            let base = p(vf, vt);
            adj[2 * f] = (p((vf.0, vf.1 + h), vt) - base) / h;
            adj[2 * f + 1] = (p((vf.0 + h, vf.1), vt) - base) / h;
            adj[2 * t] = (p(vf, (vt.0, vt.1 + h)) - base) / h;
            adj[2 * t + 1] = (p(vf, (vt.0 + h, vt.1)) - base) / h;
            let (_, from, _) = derivatives
                .iter()
                .flatten()
                .find(|(edge, _, _)| *edge == e)?;
            from.0
        }
    };
    if !newton::adjoint(sys, work) {
        return None;
    }
    let lambda = column(&work.adj, 0);
    let mut through = 0.0;
    for (edge, d_f, d_t) in derivatives.into_iter().flatten() {
        for (bus, d) in [(model.dc.br_from[edge], d_f), (model.dc.br_to[edge], d_t)] {
            let (p, q) = state.aux[bus].physical_rows();
            if p {
                through += lambda[2 * bus] * d.0;
            }
            if q {
                through += lambda[2 * bus + 1] * d.1;
            }
        }
    }
    Some(direct - through)
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod transitions;
