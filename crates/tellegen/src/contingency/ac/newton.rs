//! Bus angle and voltage are adjacent unknowns. The matching rows are
//! active and reactive balance unless a voltage or angle is prescribed.
//! Constraint rows are scaled for the linear solve. The stopping norm
//! always uses the unscaled physical mismatch.

use faer::dyn_stack::{MemBuffer, MemStack, StackReq};
use faer::perm::PermRef;
use faer::sparse::linalg::lu::simplicial::{
    factorize_simplicial_numeric_lu, factorize_simplicial_numeric_lu_scratch,
    solve_in_place_scratch, SimplicialLu,
};
use faer::sparse::SparseColMatRef;
use faer::{Conj, Mat, Par};
use serde::{Deserialize, Serialize};

use super::controls::{Moves, QLimit, QLimits, Switching, NO_SHUNT};
use crate::contingency::ac::model::{AcModel, BusRole, C};
use crate::contingency::ac::system::AcSystem;
use crate::contingency::screener::{column, column_mut};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum PfStatus {
    Converged,
    IterationLimit,
    Diverged,
    Singular,
    SlackLimit,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Start {
    /// Use solved voltages for PSS/E data, otherwise the case setpoints.

    #[default]
    Auto,

    /// Start with the input voltages adjusted to active setpoints.
    Case,
    /// Use one per unit at the reference angle before applying setpoints.
    Flat,
    /// Keep stored voltages and check for machines already at a limit.
    Solved,
}

impl Start {
    pub fn resolve(self, model: &AcModel) -> Start {
        use powerio::SourceFormat;
        match self {
            Start::Auto => match model.dc.network.source_format() {
                SourceFormat::Psse | SourceFormat::PsseRawx => Start::Solved,
                _ => Start::Case,
            },
            other => other,
        }
    }
}

pub(crate) const STATED_AT_LIMIT: f64 = 1e-5;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct PfOptions {
    /// Maximum unscaled nodal error in per unit, or radians for a fixed angle.
    pub tolerance: f64,

    /// Newton updates per segment between changes of the control equations.
    pub max_iterations: u32,
    pub start: Start,
    pub q_limits: QLimits,
    pub q_switching: Switching,
    pub controls: Controls,
    pub step: Step,
    pub slack: Slack,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Slack {
    #[default]
    Single,
    Distributed,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Step {
    #[default]
    Halving,
    OptimalMultiplier,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Adjust {
    #[default]
    Case,
    Locked,
    Enabled,
    Continuous,
}

impl Adjust {
    pub(crate) fn moves(self, case: Option<bool>) -> Moves {
        match self {
            Adjust::Case if case.unwrap_or(false) => Moves::All,
            Adjust::Case | Adjust::Locked => Moves::None,
            Adjust::Enabled => Moves::All,
            Adjust::Continuous => Moves::Continuous,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct Controls {
    pub switched_shunts: Adjust,
    pub taps: Adjust,
    pub phase_shifters: Adjust,
}

impl Default for PfOptions {
    fn default() -> Self {
        PfOptions {
            tolerance: 1e-8,
            max_iterations: 20,
            start: Start::Auto,
            q_limits: QLimits::Immediately,
            q_switching: Switching::All,
            controls: Controls::default(),
            step: Step::default(),
            slack: Slack::default(),
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Aux {
    Q,
    Hold { bus: u32, vs: f64 },
    Ref { va: f64, vs: f64 },
    Dead { va: f64, vm: f64 },
}

impl Aux {
    pub(crate) fn physical_rows(self) -> (bool, bool) {
        match self {
            Aux::Q => (true, true),
            Aux::Hold { .. } => (true, false),
            Aux::Ref { .. } | Aux::Dead { .. } => (false, false),
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct AcState {
    pub va: Vec<f64>,
    pub vm: Vec<f64>,
    pub aux: Vec<Aux>,
    pub gen_p: Vec<f64>,
    pub gen_on: Vec<bool>,
    pub pickup: f64,
    pub pg: Vec<f64>,
    pub qg: Vec<f64>,
    pub hold: Vec<Option<(u32, f64)>>,
    pub limit: Vec<QLimit>,
    pub flips: Vec<u8>,
    pub q_fixed: Vec<f64>,
    pub q_min: Vec<f64>,
    pub q_max: Vec<f64>,
    pub lead: Vec<u32>,
    pub assigned: Vec<f64>,
    pub zz: Vec<u32>,
    pub share_x: Vec<f64>,
    pub share_prev: Vec<Option<(f64, f64)>>,
    pub limits: bool,
    pub closed: Vec<bool>,
    pub tap: Vec<f64>,
    pub shift: Vec<f64>,
    pub gs: Vec<f64>,
    pub bs: Vec<f64>,
    pub g: Vec<f64>,
    pub b: Vec<f64>,
    pub shunt_b: Vec<f64>,
    pub shunt_on: Vec<bool>,
    pub regulator: Vec<u32>,
    pub last_move: Vec<i8>,
    pub reversals: Vec<u8>,
    pub last_miss: Vec<f64>,
    pub rest: Vec<f64>,
    pub p_change: Vec<f64>,
    pub q_change: Vec<f64>,
    pub p_zip_change: Vec<[f64; 2]>,
    pub q_zip_change: Vec<[f64; 2]>,
}

impl AcState {
    #[inline]
    pub(crate) fn p_load(&self, model: &AcModel, k: usize) -> [f64; 3] {
        with_zip_change(&model.buses.p_load[k], &self.p_zip_change[k])
    }

    #[inline]
    pub(crate) fn q_load(&self, model: &AcModel, k: usize) -> [f64; 3] {
        with_zip_change(&model.buses.q_load[k], &self.q_zip_change[k])
    }

    pub(crate) fn forget_device_records(&mut self) {
        self.last_move.fill(0);
        self.reversals.fill(0);
        self.last_miss.fill(0.0);
        self.rest.fill(0.0);
    }

    pub fn base(model: &AcModel, sys: &AcSystem, pg_gen: &[f64], start: Start) -> AcState {
        debug_assert_ne!(start, Start::Auto, "resolve the start first");
        let n = model.dc.n;
        let ref_va = match model.buses.role[model.dc.ref_bus] {
            BusRole::Ref { va, .. } => va,
            _ => 0.0,
        };
        let (mut va, mut vm) = match start {
            Start::Flat => (vec![ref_va; n], vec![1.0; n]),
            _ => (model.buses.va0.clone(), model.buses.vm0.clone()),
        };

        let at_setpoint = start != Start::Solved;
        let set = |vm: &mut [f64], bus: usize, v: f64| {
            vm[bus] = v;
            for &b in model.zero_z.buses(bus) {
                vm[b as usize] = v;
            }
        };
        let aux: Vec<Aux> = model
            .buses
            .role
            .iter()
            .map(|role| match *role {
                BusRole::Pq => Aux::Q,
                BusRole::Pv { bus, vs } => Aux::Hold { bus, vs },
                BusRole::Ref { vs, va } => Aux::Ref { va, vs },
                BusRole::Isolated => Aux::Dead { va: 0.0, vm: 0.0 },
            })
            .collect();
        let mut aux = aux;
        for (k, a) in aux.iter_mut().enumerate() {
            match *a {
                Aux::Hold { bus, vs } if at_setpoint => set(&mut vm, bus as usize, vs),
                Aux::Ref { va: angle, vs } if at_setpoint => {
                    va[k] = angle;
                    set(&mut vm, k, vs);
                }
                Aux::Hold { .. } | Aux::Ref { .. } => {}
                Aux::Dead { .. } => {
                    *a = Aux::Dead {
                        va: va[k],
                        vm: vm[k],
                    }
                }
                Aux::Q => {}
            }
        }
        let hold: Vec<Option<(u32, f64)>> = aux
            .iter()
            .map(|a| match *a {
                Aux::Hold { bus, vs } => Some((bus, vs)),
                _ => None,
            })
            .collect();
        let (g, b) = crate::contingency::ac::system::base_admittance(sys, model);
        let mut state = AcState {
            va,
            vm,
            aux,

            gen_p: pg_gen
                .iter()
                .copied()
                .chain(model.gens.pg[model.gens.online..].iter().copied())
                .collect(),
            gen_on: (0..model.gens.len())
                .map(|j| j < model.gens.online)
                .collect(),
            pickup: 0.0,
            pg: vec![0.0; n],
            qg: vec![0.0; n],
            hold,
            limit: vec![QLimit::Free; n],
            flips: vec![0; n],
            q_fixed: vec![0.0; n],
            q_min: vec![0.0; n],
            q_max: vec![0.0; n],
            lead: model.gens.lead.clone(),
            assigned: vec![0.0; model.gens.len()],
            zz: model.zero_z.label.clone(),
            share_x: vec![f64::NAN; n],
            share_prev: vec![None; n],
            limits: true,
            closed: vec![true; model.dc.m],
            tap: model.branches.tap.clone(),
            shift: model.branches.shift.clone(),
            gs: model.buses.gs.clone(),
            bs: model.buses.bs.clone(),
            g,
            b,
            shunt_b: model.switched_shunts.iter().map(|d| d.b0).collect(),
            shunt_on: vec![true; model.switched_shunts.len()],
            regulator: vec![NO_SHUNT; n],
            last_move: vec![0; model.switched_shunts.len() + model.tap_controls.len()],
            reversals: vec![0; model.switched_shunts.len() + model.tap_controls.len()],
            last_miss: vec![0.0; model.switched_shunts.len() + model.tap_controls.len()],
            rest: vec![0.0; model.switched_shunts.len()],
            p_change: vec![0.0; n],
            q_change: vec![0.0; n],
            p_zip_change: vec![[0.0; 2]; n],
            q_zip_change: vec![[0.0; 2]; n],
        };
        crate::contingency::ac::share::share_stated(model, &mut state);
        state.refresh_injections(model);
        state
    }

    pub fn initial(model: &AcModel, sys: &AcSystem, pg_gen: &[f64], opts: &PfOptions) -> AcState {
        let start = opts.start.resolve(model);
        let mut state = AcState::base(model, sys, pg_gen, start);
        if start == Start::Solved && opts.q_limits != QLimits::Ignore {
            state.limit_stated_outputs(model);
        }
        state
    }

    fn limit_stated_outputs(&mut self, model: &AcModel) {
        let gens = &model.gens;
        let n = self.pg.len();

        let (mut stated, mut lo, mut hi) = (vec![0.0f64; n], vec![0.0f64; n], vec![0.0f64; n]);
        for (l, members) in crate::contingency::ac::share::groups(model, self) {
            for j in members {
                stated[l] += gens.qg[j];
                lo[l] += gens.qmin[j];
                hi[l] += gens.qmax[j];
            }
        }
        let mut changed = false;
        for k in 0..n {
            let Some((bus, vs)) = self.hold[k] else {
                continue;
            };
            if self.regulator[k] != NO_SHUNT
                || self.limit[k] != QLimit::Free
                || hi[k] - lo[k] <= 1e-9
            {
                continue;
            }
            let v = self.vm[bus as usize];
            let limit = if stated[k] >= hi[k] - STATED_AT_LIMIT && v < vs {
                QLimit::Max
            } else if stated[k] <= lo[k] + STATED_AT_LIMIT && v > vs {
                QLimit::Min
            } else {
                continue;
            };
            self.limit[k] = limit;
            self.aux[k] = Aux::Q;
            crate::contingency::ac::share::pin_followers(model, self, k, limit);
            changed = true;
        }
        if changed {
            self.refresh_injections(model);
        }
    }

    pub fn refresh_injections(&mut self, model: &AcModel) {
        let gens = &model.gens;
        let n = self.pg.len();

        let mut own = vec![false; n];
        for (j, &bus) in model.gens.bus.iter().enumerate() {
            if self.gen_on[j] && self.lead[j] as usize == bus {
                own[bus] = true;
            }
        }
        for (k, &own) in own.iter().enumerate() {
            if self.hold[k].is_some() && !own && self.regulator[k] == NO_SHUNT {
                self.hold[k] = None;
                self.limit[k] = QLimit::Free;
                self.aux[k] = Aux::Q;
            }
        }
        self.elect_leaders(model);
        self.hold_first_setpoints(model);
        self.pg.fill(0.0);
        self.q_fixed.fill(0.0);
        self.q_min.fill(0.0);
        self.q_max.fill(0.0);
        for (j, &bus) in model.gens.bus.iter().enumerate() {
            if !self.gen_on[j] {
                continue;
            }
            self.pg[bus] += self.gen_p[j];
            let l = self.lead[j] as usize;
            if l < n && crate::contingency::ac::share::leads(self, l) {
                self.q_min[l] += gens.qmin[j];
                self.q_max[l] += gens.qmax[j];
                if bus != l {
                    self.q_fixed[bus] += self.assigned[j];
                    self.q_min[l] -= self.assigned[j];
                    self.q_max[l] -= self.assigned[j];
                }
            } else {
                self.q_fixed[bus] += gens.fixed_output(j);
            }
        }
        for k in 0..n {
            self.pg[k] += self.p_change[k];
            self.q_fixed[k] += self.q_change[k];
        }
        for k in 0..n {
            self.qg[k] = self.q_fixed[k]
                + match self.limit[k] {
                    QLimit::Max => self.q_max[k],
                    QLimit::Min => self.q_min[k],
                    QLimit::Free => 0.0,
                };
        }
    }

    fn hold_first_setpoints(&mut self, model: &AcModel) {
        if !model.share_by_rmpct {
            return;
        }
        let first = crate::contingency::ac::model::first_setpoints(
            &model.gens,
            &self.lead,
            self.hold.len(),
            |j| self.gen_on[j],
            |j| self.effective_target(model, j).1,
        );
        for (l, vs) in first.into_iter().enumerate() {
            let (Some(vs), Some((bus, held))) = (vs, self.hold[l]) else {
                continue;
            };
            if self.regulator[l] != NO_SHUNT || held == vs {
                continue;
            }
            self.hold[l] = Some((bus, vs));
            if let Aux::Hold { bus, .. } = self.aux[l] {
                self.aux[l] = Aux::Hold { bus, vs };
            }
        }
    }

    pub(crate) fn set_group_voltage(&mut self, model: &AcModel, bus: usize, v: f64) {
        self.vm[bus] = v;
        for &b in model.zero_z.buses(bus) {
            if self.zz[b as usize] == self.zz[bus] {
                self.vm[b as usize] = v;
            }
        }
    }

    fn effective_target(&self, model: &AcModel, j: usize) -> (u32, f64) {
        let (bus, vs) = model.gens.target[j];
        if matches!(self.aux[bus as usize], Aux::Dead { .. }) {
            let at = model.gens.bus[j];
            (at as u32, self.vm[at])
        } else {
            (bus, vs)
        }
    }

    pub(crate) fn regroup(&mut self, model: &AcModel) {
        use crate::contingency::ac::share::ORPHAN;
        self.zz = model
            .zero_z
            .labels_with(&model.dc.br_from, &model.dc.br_to, &self.closed);
        let n = self.zz.len();
        for j in 0..self.lead.len() {
            let l = self.lead[j] as usize;
            if l >= n || model.gens.target[j].0 == u32::MAX {
                continue;
            }
            let target = self.effective_target(model, j).0;
            let held = match (self.hold[l], self.aux[l]) {
                (Some((bus, _)), _) => bus as usize,
                (None, Aux::Ref { .. }) => l,
                _ => continue,
            };
            if self.zz[target as usize] != self.zz[held] {
                self.lead[j] = ORPHAN;
            }
        }
    }

    fn elect_leaders(&mut self, model: &AcModel) {
        use crate::contingency::ac::model::{elect, Plant};
        let gens = &model.gens;
        let n = self.zz.len();
        let mut orphans: std::collections::BTreeMap<u32, Vec<Plant>> = Default::default();
        let mut machines: std::collections::BTreeMap<u32, Vec<usize>> = Default::default();
        for (j, &bus) in model.gens.bus.iter().enumerate() {
            let l = self.lead[j];
            if !self.gen_on[j]
                || l == u32::MAX
                || ((l as usize) < n && crate::contingency::ac::share::leads(self, l as usize))
            {
                continue;
            }
            if !matches!(self.aux[bus], Aux::Q) || self.regulator[bus] != NO_SHUNT {
                continue;
            }
            let (target, vs) = self.effective_target(model, j);
            let key = self.zz[target as usize];
            machines.entry(key).or_default().push(j);
            let plants = orphans.entry(key).or_default();
            let weight = gens.weight(j, model.share_by_rmpct);
            match plants.iter_mut().find(|p| p.at as usize == bus) {
                Some(p) => p.add(weight, model.share_by_rmpct),
                None => plants.push(Plant {
                    at: bus as u32,
                    target,
                    vs,
                    weight,
                }),
            }
        }
        for (key, plants) in orphans {
            let free = |at: u32| self.hold[at as usize].is_none();
            let Some(p) = elect(&plants, model.share_by_rmpct, free) else {
                continue;
            };
            let at = p.at as usize;
            let (bus, vs) = (p.target, p.vs);
            self.hold[at] = Some((bus, vs));
            self.aux[at] = Aux::Hold { bus, vs };
            self.limit[at] = QLimit::Free;
            self.flips[at] = 0;
            for &j in &machines[&key] {
                self.lead[j] = p.at;
            }
        }
    }
}

pub(crate) struct AcWorkspace {
    values: Vec<f64>,
    lu: SimplicialLu<usize, f64>,
    row_perm: Vec<usize>,
    row_perm_inv: Vec<usize>,
    mem: MemBuffer,

    pub(crate) rhs: Mat<f64>,

    pub(crate) adj: Mat<f64>,
    pub f: Vec<f64>,
    pub s: Vec<C>,
}

impl AcWorkspace {
    pub fn new(sys: &AcSystem) -> AcWorkspace {
        let dim = 2 * sys.n;
        let req = StackReq::any_of(&[
            factorize_simplicial_numeric_lu_scratch::<usize, f64>(dim, dim),
            solve_in_place_scratch::<usize, f64>(dim, 2, Par::Seq),
        ]);
        AcWorkspace {
            values: vec![0.0; sys.symbolic.row_idx().len()],
            lu: SimplicialLu::new(),
            row_perm: vec![0; dim],
            row_perm_inv: vec![0; dim],
            mem: MemBuffer::new(req),
            rhs: Mat::zeros(dim, 1),
            adj: Mat::zeros(dim, 1),
            f: vec![0.0; dim],
            s: vec![(0.0, 0.0); sys.n],
        }
    }

    pub(crate) fn solve(&mut self, sys: &AcSystem, x: &mut Mat<f64>) -> bool {
        let (rows, inv) = (&self.row_perm, &self.row_perm_inv);
        lu_solve(sys, &self.lu, rows, inv, &mut self.mem, x, false)
    }

    pub(crate) fn solve_rhs(&mut self, sys: &AcSystem) -> bool {
        let (rows, inv) = (&self.row_perm, &self.row_perm_inv);
        lu_solve(
            sys,
            &self.lu,
            rows,
            inv,
            &mut self.mem,
            &mut self.rhs,
            false,
        )
    }
}

fn lu_solve(
    sys: &AcSystem,
    lu: &SimplicialLu<usize, f64>,
    row_perm: &[usize],
    row_perm_inv: &[usize],
    mem: &mut MemBuffer,
    x: &mut Mat<f64>,
    transpose: bool,
) -> bool {
    let dim = 2 * sys.n;
    let order = PermRef::new_checked(&sys.order, &sys.order_inv, dim);
    let rows = PermRef::new_checked(row_perm, row_perm_inv, dim);
    let stack = MemStack::new(mem);
    if transpose {
        lu.solve_transpose_in_place_with_conj(rows, order, Conj::No, x.as_mut(), Par::Seq, stack);
    } else {
        lu.solve_in_place_with_conj(rows, order, Conj::No, x.as_mut(), Par::Seq, stack);
    }
    (0..x.ncols()).all(|j| column(x, j).iter().all(|v| v.is_finite()))
}

pub(crate) fn injections(sys: &AcSystem, state: &AcState, va: &[f64], vm: &[f64], s: &mut [C]) {
    with_phasors(va, vm, |v| {
        for k in 0..sys.n {
            let (mut ir, mut ii) = (0.0, 0.0);
            for p in sys.ybus.row_ptr[k] as usize..sys.ybus.row_ptr[k + 1] as usize {
                let (vr, vi) = v[sys.ybus.col[p] as usize];
                let (g, b) = (state.g[p], state.b[p]);
                ir += g * vr - b * vi;
                ii += g * vi + b * vr;
            }
            let (vr, vi) = v[k];

            s[k] = (vr * ir + vi * ii, vi * ir - vr * ii);
        }
    });
}

thread_local! {
    static PHASORS: std::cell::RefCell<Vec<C>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn with_phasors<R>(va: &[f64], vm: &[f64], f: impl FnOnce(&[C]) -> R) -> R {
    PHASORS.with(|cell| {
        let mut v = cell.borrow_mut();
        v.clear();
        v.extend(va.iter().zip(vm).map(|(&a, &m)| {
            let (sin, cos) = a.sin_cos();
            (m * cos, m * sin)
        }));
        f(&v)
    })
}

fn load(c: &[f64; 3], v: f64) -> f64 {
    c[0] + c[1] * v + c[2] * v * v
}

#[inline]
fn with_zip_change(c: &[f64; 3], change: &[f64; 2]) -> [f64; 3] {
    [c[0], c[1] + change[0], c[2] + change[1]]
}

fn load_slope(c: &[f64; 3], v: f64) -> f64 {
    c[1] + 2.0 * c[2] * v
}

pub(crate) fn mismatch(
    sys: &AcSystem,
    model: &AcModel,
    state: &AcState,
    va: &[f64],
    vm: &[f64],
    s: &mut [C],
    f: &mut [f64],
) -> f64 {
    injections(sys, state, va, vm, s);
    let mut worst = 0.0f64;
    for k in 0..sys.n {
        let w = sys.w[k];
        let fp = s[k].0 - state.pg[k] + load(&state.p_load(model, k), vm[k]);
        let fq = s[k].1 - state.qg[k] + load(&state.q_load(model, k), vm[k]);
        match state.aux[k] {
            Aux::Q => {
                f[2 * k] = fp;
                f[2 * k + 1] = fq;
                worst = worst.max(fp.abs()).max(fq.abs());
            }
            Aux::Hold { bus, vs } => {
                f[2 * k] = fp;
                f[2 * k + 1] = w * (vm[bus as usize] - vs);
                worst = worst.max(fp.abs()).max((vm[bus as usize] - vs).abs());
            }
            Aux::Ref { va: a, vs } => {
                f[2 * k] = w * (va[k] - a);
                f[2 * k + 1] = w * (vm[k] - vs);
                worst = worst.max((va[k] - a).abs()).max((vm[k] - vs).abs());
            }
            Aux::Dead { va: a, vm: v } => {
                f[2 * k] = w * (va[k] - a);
                f[2 * k + 1] = w * (vm[k] - v);
                worst = worst.max((va[k] - a).abs()).max((vm[k] - v).abs());
            }
        }
        if !fp.is_finite() || !fq.is_finite() || !f[2 * k].is_finite() || !f[2 * k + 1].is_finite()
        {
            worst = f64::INFINITY;
        }
    }
    worst
}

pub(crate) fn jacobian(
    sys: &AcSystem,
    model: &AcModel,
    state: &AcState,
    s: &[C],
    values: &mut [f64],
) {
    jacobian_at(sys, model, state, &state.va, &state.vm, s, values);
}

pub(crate) fn jacobian_at(
    sys: &AcSystem,
    model: &AcModel,
    state: &AcState,
    va: &[f64],
    vm: &[f64],
    s: &[C],
    values: &mut [f64],
) {
    values.fill(0.0);
    with_phasors(va, vm, |v| {
        jacobian_fill(sys, model, state, vm, v, s, values)
    });
}

fn jacobian_fill(
    sys: &AcSystem,
    model: &AcModel,
    state: &AcState,
    vm: &[f64],
    v: &[C],
    s: &[C],
    values: &mut [f64],
) {
    for k in 0..sys.n {
        let (p_phys, q_phys) = state.aux[k].physical_rows();
        let (vr, vi) = v[k];
        if p_phys || q_phys {
            for p in sys.ybus.row_ptr[k] as usize..sys.ybus.row_ptr[k + 1] as usize {
                let m = sys.ybus.col[p] as usize;
                let (g, b) = (state.g[p], state.b[p]);
                if g == 0.0 && b == 0.0 {
                    continue;
                }
                let (wr, wi) = v[m];

                let (yr, yi) = (g * wr - b * wi, g * wi + b * wr);
                let (tr, ti) = (vr * yr + vi * yi, vi * yr - vr * yi);
                let [pp, qp, pv, qv] = sys.jac[p];
                if p_phys {
                    values[pp as usize] += ti;
                    values[pv as usize] += tr / vm[m];
                }
                if q_phys {
                    values[qp as usize] -= tr;
                    values[qv as usize] += ti / vm[m];
                }
            }
        }
        let d = sys.ybus.diag[k] as usize;
        let [pp, qp, pv, qv] = sys.jac[d];
        let w = sys.w[k];
        if p_phys {
            values[pp as usize] -= s[k].1;
            values[pv as usize] += s[k].0 / vm[k] + load_slope(&state.p_load(model, k), vm[k]);
        } else {
            values[pp as usize] = w;
        }
        if q_phys {
            values[qp as usize] += s[k].0;
            values[qv as usize] += s[k].1 / vm[k] + load_slope(&state.q_load(model, k), vm[k]);
        } else {
            match state.aux[k] {
                Aux::Hold { bus, .. } => {
                    values[sys.voltage_slot(k, bus as usize) as usize] = w;
                }
                _ => values[qv as usize] = w,
            }
        }
    }
}

fn factored_step(sys: &AcSystem, work: &mut AcWorkspace) -> bool {
    for (r, f) in column_mut(&mut work.rhs, 0).iter_mut().zip(&work.f) {
        *r = -f;
    }
    work.solve_rhs(sys)
}

fn factor(sys: &AcSystem, work: &mut AcWorkspace) -> bool {
    let dim = 2 * sys.n;
    let mat = SparseColMatRef::new(sys.symbolic.as_ref(), &work.values);
    let order = PermRef::new_checked(&sys.order, &sys.order_inv, dim);
    factorize_simplicial_numeric_lu(
        &mut work.row_perm,
        &mut work.row_perm_inv,
        &mut work.lu,
        mat,
        order,
        MemStack::new(&mut work.mem),
    )
    .is_ok()
}

pub(crate) fn factor_here(
    sys: &AcSystem,
    model: &AcModel,
    state: &AcState,
    work: &mut AcWorkspace,
) -> bool {
    jacobian(sys, model, state, &work.s, &mut work.values);
    factor(sys, work)
}

pub(crate) fn adjoint(sys: &AcSystem, work: &mut AcWorkspace) -> bool {
    let (rows, inv) = (&work.row_perm, &work.row_perm_inv);
    lu_solve(sys, &work.lu, rows, inv, &mut work.mem, &mut work.adj, true)
}

#[cfg(test)]
mod tests;
