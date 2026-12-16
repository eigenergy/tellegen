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

use crate::contingency::ac::chord::{BaseFactor, Chord};
use crate::contingency::ac::controls::{
    enforce_q_limits, fold_shunts, regulate_shunts, LimitCheck, Moves, QLimit, QLimits, Switching,
    NO_SHUNT,
};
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

impl PfOptions {
    /// Check stopping thresholds before building a solver or a screen.
    /// A zero iteration budget allows a residual check at the supplied state.
    pub fn validate(&self) -> Result<(), crate::EngineError> {
        use crate::contingency::error::invalid;
        if !self.tolerance.is_finite() || self.tolerance <= 0.0 {
            return Err(invalid("AC tolerance must be finite and positive"));
        }
        if let QLimits::AfterMismatch(threshold) = self.q_limits {
            if !threshold.is_finite() || threshold <= 0.0 {
                return Err(invalid(
                    "AC reactive switching threshold must be finite and positive",
                ));
            }
        }
        Ok(())
    }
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

const MAX_CONTROL_ROUNDS: u32 = 30;

const MAX_SETTLE_ROUNDS: u32 = 10;

const MAX_DEVICE_ROUNDS: u32 = 40;

const MAX_TAKEBACKS: u32 = 40;

const MAX_SHARE_ROUNDS: u32 = 30;

const MAX_HALVINGS: u32 = 4;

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
            closed: model.initial_closed.clone(),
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
    trial_va: Vec<f64>,
    trial_vm: Vec<f64>,
    f0: Vec<f64>,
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
            trial_va: vec![0.0; sys.n],
            trial_vm: vec![0.0; sys.n],
            f0: Vec::new(),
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

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum DeviceStop {
    RetryLimit,
    Stalled,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Outcome {
    pub status: PfStatus,
    pub iterations: u32,
    /// Whether the final segment still permits a Newton correction.
    pub(super) can_correct: bool,
    pub max_mismatch: f64,
    pub share_rounds: u32,
    pub unsettled: Unsettled,
    pub(super) device_stop: Option<DeviceStop>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum ControlCap {
    Shares,
    Limits,
    /// A device adjustment reached its round limit or could not be retried.
    Devices,
    /// A device stopped after a failed move or repeated reversals and
    /// still misses its control band at the final operating point.
    Frozen,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Unsettled {
    pub shares: bool,
    pub limits: bool,
    pub devices: bool,
    #[serde(default)]
    pub frozen: bool,
}

impl Unsettled {
    pub fn caps(self) -> Vec<ControlCap> {
        [
            (self.shares, ControlCap::Shares),
            (self.limits, ControlCap::Limits),
            (self.devices, ControlCap::Devices),
            (self.frozen, ControlCap::Frozen),
        ]
        .into_iter()
        .filter_map(|(hit, cap)| hit.then_some(cap))
        .collect()
    }

    pub fn capped(self) -> bool {
        self.shares || self.limits || self.devices
    }
}

impl ControlCap {
    pub fn is_cap(self) -> bool {
        self != ControlCap::Frozen
    }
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
    mismatch_from_power(sys, model, state, va, vm, s, f)
}

pub(super) fn mismatch_from_power(
    sys: &AcSystem,
    model: &AcModel,
    state: &AcState,
    va: &[f64],
    vm: &[f64],
    s: &[C],
    f: &mut [f64],
) -> f64 {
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

fn physical_norm(state: &AcState, f: &[f64]) -> f64 {
    physical_sum(state, f).sqrt()
}

fn physical_sum(state: &AcState, f: &[f64]) -> f64 {
    let mut sum = 0.0;
    for (k, aux) in state.aux.iter().enumerate() {
        match aux.physical_rows() {
            (true, true) => sum += f[2 * k] * f[2 * k] + f[2 * k + 1] * f[2 * k + 1],
            (true, false) => sum += f[2 * k] * f[2 * k],
            _ => {}
        }
    }
    sum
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

pub(super) fn factored_step(sys: &AcSystem, work: &mut AcWorkspace) -> bool {
    for (r, f) in column_mut(&mut work.rhs, 0).iter_mut().zip(&work.f) {
        *r = -f;
    }
    work.solve_rhs(sys)
}

fn pin_fixed_output(model: &AcModel, state: &mut AcState) {
    let mut pinned = false;
    for k in 0..state.hold.len() {
        if state.hold[k].is_some()
            && state.regulator[k] == NO_SHUNT
            && state.limit[k] == QLimit::Free
            && state.q_max[k] - state.q_min[k] <= 1e-9
        {
            state.limit[k] = QLimit::Max;
            state.aux[k] = Aux::Q;
            state.qg[k] = state.q_fixed[k] + state.q_max[k];
            state.flips[k] = crate::contingency::ac::controls::PINNED;

            crate::contingency::ac::share::pin_followers(model, state, k, QLimit::Max);
            pinned = true;
        }
    }
    if pinned {
        state.refresh_injections(model);
    }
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

const MAX_DTHETA: f64 = 0.5;
const MAX_DV: f64 = 0.3;

const DIVERGENCE: f64 = 1e4;

fn optimal_multiplier(
    state: &AcState,
    f0: &[f64],
    f1: &[f64],
    alpha: f64,
    border: Option<(f64, f64)>,
) -> f64 {
    let (mut ab, mut bb, mut ac, mut bc, mut cc) = (0.0, 0.0, 0.0, 0.0, 0.0);
    let mut add_row = |f0: f64, f1: f64| {
        let (a, b) = (f0, -alpha * f0);
        let c = f1 - a - b;
        ab += a * b;
        bb += b * b;
        ac += a * c;
        bc += b * c;
        cc += c * c;
    };
    let mut add = |i: usize| add_row(f0[i], f1[i]);
    for (k, aux) in state.aux.iter().enumerate() {
        let (p, q) = aux.physical_rows();
        if p {
            add(2 * k);
        }
        if q {
            add(2 * k + 1);
        }
    }

    if let Some((fr0, fr1)) = border {
        add_row(fr0, fr1);
    }
    multiplier([ab, bb, ac, bc, cc])
}

fn multiplier([ab, bb, ac, bc, cc]: [f64; 5]) -> f64 {
    let g = |mu: f64| {
        2.0 * mu * ab + mu * mu * (bb + 2.0 * ac) + 2.0 * mu.powi(3) * bc + mu.powi(4) * cc
    };
    let dg = |mu: f64| {
        2.0 * ab + 2.0 * mu * (bb + 2.0 * ac) + 6.0 * mu * mu * bc + 4.0 * mu.powi(3) * cc
    };
    const GRID: usize = 64;
    let (lo, hi) = (1e-3, 2.0);
    let mut candidates = vec![1.0];
    if dg(lo) >= 0.0 {
        candidates.push(lo);
    }
    if dg(hi) < 0.0 {
        candidates.push(hi);
    }
    let mut prev = (lo, dg(lo));
    for i in 1..=GRID {
        let mu = lo + (hi - lo) * i as f64 / GRID as f64;
        let d = dg(mu);
        if prev.1 < 0.0 && d >= 0.0 {
            let (mut a, mut b) = (prev.0, mu);
            for _ in 0..60 {
                let m = 0.5 * (a + b);
                if dg(m) < 0.0 {
                    a = m;
                } else {
                    b = m;
                }
            }
            candidates.push(0.5 * (a + b));
        }
        prev = (mu, d);
    }
    candidates
        .into_iter()
        .filter(|mu| g(*mu).is_finite())
        .min_by(|a, b| g(*a).total_cmp(&g(*b)))
        .unwrap_or(1.0)
}

pub(crate) fn solve(
    sys: &AcSystem,
    model: &AcModel,
    state: &mut AcState,
    work: &mut AcWorkspace,
    opts: &PfOptions,
) -> Outcome {
    solve_with(sys, model, state, work, opts, None)
}

const CHORD_CONTRACTION: f64 = 0.3;
const CHORD_STEPS: u32 = 12;

struct Retreat {
    state: AcState,
    counts: (u32, u32, u32, u32, u32),
    continuous: bool,
    devices: Vec<usize>,
}

pub(crate) fn solve_with(
    sys: &AcSystem,
    model: &AcModel,
    state: &mut AcState,
    work: &mut AcWorkspace,
    opts: &PfOptions,
    chord: Option<(&BaseFactor, &mut Chord)>,
) -> Outcome {
    if opts.slack != Slack::Distributed {
        return solve_controls(sys, model, state, work, opts, chord, None);
    }
    state.pickup = 0.0;
    let part = Participation::new(model, state);
    let reference = matches!(state.aux[model.dc.ref_bus], Aux::Ref { .. });
    if !reference || (part.total_up <= 0.0 && part.total_down <= 0.0) {
        let mut outcome = solve_controls(sys, model, state, work, opts, chord, None);
        if outcome.status == PfStatus::Converged
            && reference_balance(sys, model, state, work).abs() > opts.tolerance
        {
            outcome.status = PfStatus::SlackLimit;
        }
        return outcome;
    }
    let mut outcome = solve_controls(sys, model, state, work, opts, chord, Some(&part));
    if outcome.status == PfStatus::Converged && part.beyond(state.pickup) > opts.tolerance {
        outcome.status = PfStatus::SlackLimit;
    }
    outcome
}

// Unbounded schedule defaults would dominate finite headroom. Use
// machine rating and zero as the corresponding working limits.
const PLACEHOLDER_MW: f64 = 9999.0;

pub(crate) struct Participation {
    schedule: Vec<f64>,
    up: Vec<f64>,
    down: Vec<f64>,
    bus_up: Vec<f64>,
    bus_down: Vec<f64>,
    total_up: f64,
    total_down: f64,
}

impl Participation {
    fn new(model: &AcModel, state: &AcState) -> Participation {
        let dc = &model.dc;
        let net = &dc.network;

        let unit = if net.is_normalized() {
            1.0
        } else {
            dc.base_mva
        };
        let gens = &model.gens;
        let (mut up, mut down) = (vec![0.0; gens.len()], vec![0.0; gens.len()]);
        let (mut bus_up, mut bus_down) = (vec![0.0; dc.n], vec![0.0; dc.n]);
        for j in 0..gens.len() {
            let bus = gens.bus[j];
            if !state.gen_on[j] || gens.synthetic[j] || matches!(state.aux[bus], Aux::Dead { .. }) {
                continue;
            }
            let g = &net.generators()[gens.rows[j]];
            let mw = |limit: f64| limit * dc.base_mva / unit;
            let pmax = if mw(g.pmax) >= PLACEHOLDER_MW {
                model.gens.mbase[j] / dc.base_mva
            } else {
                g.pmax / unit
            };
            let pmin = if mw(g.pmin) <= -PLACEHOLDER_MW {
                0.0
            } else {
                g.pmin / unit
            };
            let room = |r: f64| if r.is_finite() { r.max(0.0) } else { 0.0 };
            up[j] = room(pmax - state.gen_p[j]);
            down[j] = room(state.gen_p[j] - pmin);
            bus_up[bus] += up[j];
            bus_down[bus] += down[j];
        }
        Participation {
            schedule: state.gen_p.clone(),
            total_up: up.iter().sum(),
            total_down: down.iter().sum(),
            up,
            down,
            bus_up,
            bus_down,
        }
    }

    fn side(&self, upward: bool) -> (&[f64], &[f64], f64) {
        if (upward && self.total_up > 0.0) || (!upward && self.total_down <= 0.0) {
            (&self.up, &self.bus_up, self.total_up)
        } else {
            (&self.down, &self.bus_down, self.total_down)
        }
    }

    fn beyond(&self, pickup: f64) -> f64 {
        let upward = pickup >= 0.0;
        let room = if upward {
            self.total_up
        } else {
            self.total_down
        };
        let moved = pickup.abs() * self.side(upward).2;
        moved - moved.min(room)
    }

    fn apply(&self, model: &AcModel, state: &mut AcState, pickup: f64) {
        let (room, _, _) = self.side(pickup >= 0.0);
        for ((p, &p0), &w) in state.gen_p.iter_mut().zip(&self.schedule).zip(room) {
            *p = if w > 0.0 { p0 + pickup * w } else { p0 };
        }
        state.pickup = pickup;
        state.pg.fill(0.0);
        for (j, &bus) in model.gens.bus.iter().enumerate() {
            if state.gen_on[j] {
                state.pg[bus] += state.gen_p[j];
            }
        }
        for (pg, &dp) in state.pg.iter_mut().zip(&state.p_change) {
            *pg += dp;
        }
    }
}

fn reference_balance(
    sys: &AcSystem,
    model: &AcModel,
    state: &AcState,
    work: &mut AcWorkspace,
) -> f64 {
    let r = model.dc.ref_bus;
    injections(sys, state, &state.va, &state.vm, &mut work.s);
    work.s[r].0 + load(&state.p_load(model, r), state.vm[r]) - state.pg[r]
}

// The extra reference active balance determines one pickup fraction.
// A Schur complement reuses the ordinary polar Jacobian factors.
struct Border<'p> {
    part: &'p Participation,
    r: usize,
    residual: f64,
    row: Vec<(usize, f64)>,
    b: Mat<f64>,
    neg_a: Vec<f64>,
    solved: Option<(bool, u64)>,
}

enum Solver<'s> {
    Factored,
    Chord(&'s BaseFactor, &'s mut Chord),
}

impl<'p> Border<'p> {
    fn new(sys: &AcSystem, model: &AcModel, part: &'p Participation) -> Border<'p> {
        Border {
            part,
            r: model.dc.ref_bus,
            residual: 0.0,
            row: Vec::new(),
            b: Mat::zeros(2 * sys.n, 1),
            neg_a: vec![0.0; 2 * sys.n],
            solved: None,
        }
    }

    fn extend(
        &mut self,
        sys: &AcSystem,
        model: &AcModel,
        state: &AcState,
        work: &mut AcWorkspace,
        solver: Solver<'_>,
        generation: u64,
    ) -> Option<f64> {
        let r = self.r;

        self.row.clear();
        let row = &mut self.row;
        with_phasors(&state.va, &state.vm, |v| {
            let (vr, vi) = v[r];
            for p in sys.ybus.row_ptr[r] as usize..sys.ybus.row_ptr[r + 1] as usize {
                let m = sys.ybus.col[p] as usize;
                let (g, b) = (state.g[p], state.b[p]);
                if g == 0.0 && b == 0.0 {
                    continue;
                }
                let (wr, wi) = v[m];
                let (yr, yi) = (g * wr - b * wi, g * wi + b * wr);
                let (tr, ti) = (vr * yr + vi * yi, vi * yr - vr * yi);
                row.push((2 * m, ti));
                row.push((2 * m + 1, tr / state.vm[m]));
            }
        });
        let (sr, vm) = (work.s[r], state.vm[r]);
        self.row.push((2 * r, -sr.1));
        self.row.push((
            2 * r + 1,
            sr.0 / vm + load_slope(&state.p_load(model, r), vm),
        ));
        let num = -self.residual - row_dot(&self.row, column(&work.rhs, 0));

        let upward = if state.pickup != 0.0 {
            state.pickup > 0.0
        } else {
            num <= 0.0
        };
        let (_, bus_room, _) = self.part.side(upward);
        if self.solved != Some((upward, generation)) {
            self.solved = None;
            let a = column_mut(&mut self.b, 0);
            a.fill(0.0);
            for (k, aux) in state.aux.iter().enumerate() {
                if aux.physical_rows().0 {
                    a[2 * k] = bus_room[k];
                }
            }
            let solved = match solver {
                Solver::Factored => work.solve(sys, &mut self.b),
                Solver::Chord(base, chord) => {
                    for (n, &v) in self.neg_a.iter_mut().zip(column(&self.b, 0)) {
                        *n = -v;
                    }
                    chord.step(sys, base, &self.neg_a, &mut self.b)
                }
            };
            if !solved {
                return None;
            }
            self.solved = Some((upward, generation));
        }
        let b = column(&self.b, 0);
        let dl = num / (row_dot(&self.row, b) - bus_room[r]);
        if !dl.is_finite() {
            return None;
        }
        for (x, &bv) in column_mut(&mut work.rhs, 0).iter_mut().zip(b) {
            *x += dl * bv;
        }
        Some(dl)
    }
}

fn row_dot(row: &[(usize, f64)], x: &[f64]) -> f64 {
    row.iter().map(|&(c, v)| v * x[c]).sum()
}

#[allow(clippy::too_many_arguments)]
fn evaluate(
    sys: &AcSystem,
    model: &AcModel,
    state: &AcState,
    border: Option<&mut Border<'_>>,
    va: &[f64],
    vm: &[f64],
    s: &mut [C],
    f: &mut [f64],
) -> (f64, f64) {
    let worst = mismatch(sys, model, state, va, vm, s, f);
    let Some(border) = border else {
        return (worst, physical_norm(state, f));
    };
    let r = border.r;
    let fr = s[r].0 - state.pg[r] + load(&state.p_load(model, r), vm[r]);
    border.residual = fr;
    let worst = if fr.is_finite() {
        worst.max(fr.abs())
    } else {
        f64::INFINITY
    };
    (worst, (physical_sum(state, f) + fr * fr).sqrt())
}

#[allow(clippy::too_many_arguments)]
fn chord_step(
    sys: &AcSystem,
    model: &AcModel,
    state: &AcState,
    work: &mut AcWorkspace,
    base: &BaseFactor,
    c: &mut Chord,
    mut border: Option<&mut Border<'_>>,
    generation: u64,
    dl: &mut f64,
) -> bool {
    let bordered = border.is_some();
    let mut plain = |c: &mut Chord, work: &mut AcWorkspace, dl: &mut f64| {
        if !c.step(sys, base, &work.f, &mut work.rhs) {
            return false;
        }
        match border.as_deref_mut() {
            None => true,
            Some(bd) => bd
                .extend(sys, model, state, work, Solver::Chord(base, c), generation)
                .map(|d| *dl = d)
                .is_some(),
        }
    };
    if !plain(c, work, dl) {
        return false;
    }
    let mut pick = [*dl];
    let tail: &mut [f64] = if bordered { &mut pick } else { &mut [] };
    if c.broyden(&mut work.rhs, tail) {
        if let Some(&d) = tail.first() {
            *dl = d;
        }
        return true;
    }

    plain(c, work, dl)
}

fn solve_controls(
    sys: &AcSystem,
    model: &AcModel,
    state: &mut AcState,
    work: &mut AcWorkspace,
    opts: &PfOptions,
    mut chord: Option<(&BaseFactor, &mut Chord)>,
    slack: Option<&Participation>,
) -> Outcome {
    let n = sys.n;
    let mut chord_steps = 0u32;

    let reuse = chord.is_some();
    let mut factored = false;

    let mut border = slack.map(|part| Border::new(sys, model, part));
    let mut generation = 0u64;
    let devices = crate::contingency::ac::controls::DeviceSet::new(model, &opts.controls);
    regulate_shunts(sys, model, state, &devices, opts.start.resolve(model));

    let shunt_held = state.regulator.iter().any(|&d| d != NO_SHUNT);
    let machines = opts.q_limits != QLimits::Ignore;
    if machines {
        pin_fixed_output(model, state);
    }

    state.share_prev.fill(None);
    state.limits = machines;
    let st: &AcState = state;
    let (mut worst, mut norm) = evaluate(
        sys,
        model,
        st,
        border.as_mut(),
        &st.va,
        &st.vm,
        &mut work.s,
        &mut work.f,
    );
    let start = worst.max(1.0);
    let mut iterations = 0u32;
    let mut rounds = 0u32;
    let mut control_rounds = 0u32;
    let mut settle_rounds = 0u32;
    let mut share_rounds = 0u32;

    let mut share_budget = 0u32;
    // Count every attempted update. Segment budgets restart when a
    // controller changes the equations or a trial setting is reversed.
    let mut segment = 0u32;
    let mut retreat: Option<Retreat> = None;
    let (mut scale, mut halvings) = (1.0f64, 0u32);
    let mut retaking = false;
    let mut device_stop = None;

    let (mut move_cap, mut check_steps) = (None::<usize>, false);

    let (mut worse, mut suspects) = (Vec::<usize>::new(), Vec::<usize>::new());
    let mut takebacks = 0u32;
    let mut failed: Option<PfStatus> = None;
    loop {
        if let Some(status) = failed.take() {
            let Some(back) = retreat.as_ref().filter(|_| device_stop.is_none()) else {
                return Outcome {
                    status,
                    iterations,
                    can_correct: false,
                    max_mismatch: worst,
                    share_rounds,
                    unsettled: Unsettled::default(),
                    device_stop,
                };
            };
            state.clone_from(&back.state);
            check_steps = false;
            (
                rounds,
                settle_rounds,
                share_rounds,
                share_budget,
                control_rounds,
            ) = back.counts;
            takebacks += 1;
            if takebacks > MAX_TAKEBACKS {
                device_stop = Some(DeviceStop::RetryLimit);
            } else if status == PfStatus::Converged {
                let worse = std::mem::take(&mut worse);
                if back.devices.len() == 1 {
                    crate::contingency::ac::controls::rest(model, state, back.devices[0]);
                    suspects.retain(|&s| s != back.devices[0]);
                } else if worse.len() < back.devices.len() {
                    for &d in &worse {
                        if !suspects.contains(&d) {
                            suspects.push(d);
                        }
                    }
                    retaking = true;
                } else {
                    move_cap = Some(back.devices.len() / 2);
                    retaking = true;
                }
            } else if back.devices.len() > 1 {
                move_cap = Some(back.devices.len() / 2);
                retaking = true;
            } else if back.continuous && halvings < MAX_HALVINGS {
                halvings += 1;
                scale *= 0.5;
                retaking = true;
            } else if let Some(&d) = back.devices.first() {
                crate::contingency::ac::controls::freeze(state, d);
            } else {
                device_stop = Some(DeviceStop::Stalled);
            }
            segment = iterations;
            factored = false;
            if let Some((_, c)) = chord.as_mut() {
                c.ready = false;
            }
            let st: &AcState = state;
            (worst, norm) = evaluate(
                sys,
                model,
                st,
                border.as_mut(),
                &st.va,
                &st.vm,
                &mut work.s,
                &mut work.f,
            );
            continue;
        }
        // A polar voltage magnitude must stay positive at an energized
        // bus. Even a vanishing power mismatch can have a negative root.
        if !worst.is_finite()
            || worst > DIVERGENCE * start
            || state
                .vm
                .iter()
                .zip(&state.aux)
                .any(|(&v, aux)| v <= 0.0 && !matches!(aux, Aux::Dead { .. }))
        {
            failed = Some(PfStatus::Diverged);
            continue;
        }
        let limits_now = match opts.q_limits {
            QLimits::Ignore => false,
            QLimits::Immediately => true,
            QLimits::AfterMismatch(threshold) => worst < threshold,
        };

        let check = LimitCheck {
            switching: opts.q_switching,
            tol: opts.tolerance,
            settling: false,
            machines: limits_now,
        };
        if (limits_now || shunt_held)
            && rounds < MAX_CONTROL_ROUNDS
            && enforce_q_limits(sys, model, state, &work.s, &check) > 0
        {
            rounds += 1;
            factored = false;
            if let Some((_, c)) = chord.as_mut() {
                c.ready = false;
            }
            let st: &AcState = state;
            (worst, norm) = evaluate(
                sys,
                model,
                st,
                border.as_mut(),
                &st.va,
                &st.vm,
                &mut work.s,
                &mut work.f,
            );
        }
        if worst <= opts.tolerance {
            let settle = LimitCheck {
                settling: true,
                machines,
                ..check
            };
            if (machines || shunt_held)
                && settle_rounds < MAX_SETTLE_ROUNDS
                && enforce_q_limits(sys, model, state, &work.s, &settle) > 0
            {
                settle_rounds += 1;
                segment = iterations;
                factored = false;
                if let Some((_, c)) = chord.as_mut() {
                    c.ready = false;
                }
                let st: &AcState = state;
                (worst, norm) = evaluate(
                    sys,
                    model,
                    st,
                    border.as_mut(),
                    &st.va,
                    &st.vm,
                    &mut work.s,
                    &mut work.f,
                );
                if worst > opts.tolerance {
                    continue;
                }
            }

            if share_budget < MAX_SHARE_ROUNDS
                && crate::contingency::ac::share::reshare(model, state, &work.s, opts.tolerance)
            {
                share_rounds += 1;
                share_budget += 1;
                segment = iterations;
                factored = false;
                if let Some((_, c)) = chord.as_mut() {
                    c.ready = false;
                }
                let st: &AcState = state;
                (worst, norm) = evaluate(
                    sys,
                    model,
                    st,
                    border.as_mut(),
                    &st.va,
                    &st.vm,
                    &mut work.s,
                    &mut work.f,
                );
                if worst > opts.tolerance {
                    continue;
                }
            }
            if std::mem::take(&mut check_steps) {
                if let Some(back) = retreat.as_ref() {
                    worse = crate::contingency::ac::controls::worsened(model, state, &back.devices);
                    if !worse.is_empty() {
                        failed = Some(PfStatus::Converged);
                        continue;
                    }
                    suspects.retain(|s| !back.devices.contains(s));
                }
            }
            if control_rounds < MAX_DEVICE_ROUNDS && device_stop.is_none() && {
                if !retaking {
                    (scale, halvings) = (1.0, 0);
                }
                let mut plan = crate::contingency::ac::controls::plan_devices(
                    sys, model, state, work, &devices, scale,
                );

                let mut again = plan.clone();
                again.without(&suspects);
                if let Some(cap) = move_cap.take() {
                    again.truncate(cap);
                }
                if retaking && again.round.moved > 0 {
                    plan = again;
                } else {
                    suspects.retain(|&d| plan.moves(d));
                    if let Some(&d) = suspects.first() {
                        plan.only(d);
                    }
                }
                let round = plan.round;

                if round.moved > 0 {
                    let counts = (
                        rounds,
                        settle_rounds,
                        share_rounds,
                        share_budget,
                        control_rounds,
                    );
                    if !retaking {
                        match retreat.as_mut() {
                            Some(back) => back.state.clone_from(state),
                            None => {
                                retreat = Some(Retreat {
                                    state: state.clone(),
                                    counts,
                                    continuous: false,
                                    devices: Vec::new(),
                                })
                            }
                        }
                    }
                    if let Some(back) = retreat.as_mut() {
                        back.counts = counts;
                        back.continuous = round.continuous > 0;
                        back.devices = plan.devices();
                    }
                    crate::contingency::ac::controls::apply_plan(sys, model, state, &plan);
                    check_steps = true;
                }

                if retaking && round.moved == 0 {
                    device_stop = Some(DeviceStop::Stalled);
                }
                retaking = false;
                round.moved > 0
            } {
                segment = iterations;
                // The device move changed the sharing equations.
                state.share_prev.fill(None);
                share_budget = 0;
                factored = false;
                if let Some((_, c)) = chord.as_mut() {
                    c.ready = false;
                }
                control_rounds += 1;
                let st: &AcState = state;
                (worst, norm) = evaluate(
                    sys,
                    model,
                    st,
                    border.as_mut(),
                    &st.va,
                    &st.vm,
                    &mut work.s,
                    &mut work.f,
                );
                if worst > opts.tolerance {
                    continue;
                }
            }
            if shunt_held && fold_shunts(sys, model, state, &work.s) {
                let st: &AcState = state;
                (worst, _) = evaluate(
                    sys,
                    model,
                    st,
                    border.as_mut(),
                    &st.va,
                    &st.vm,
                    &mut work.s,
                    &mut work.f,
                );
            }

            let unsettled = Unsettled {
                shares: share_budget >= MAX_SHARE_ROUNDS,
                limits: settle_rounds >= MAX_SETTLE_ROUNDS,
                devices: control_rounds >= MAX_DEVICE_ROUNDS || device_stop.is_some(),
                frozen: crate::contingency::ac::controls::frozen_outside(model, state),
            };
            return Outcome {
                status: if worst <= opts.tolerance {
                    PfStatus::Converged
                } else {
                    PfStatus::Diverged
                },
                iterations,
                can_correct: iterations < u32::MAX && iterations - segment < opts.max_iterations,
                max_mismatch: worst,
                share_rounds,
                unsettled,
                device_stop,
            };
        }
        if iterations - segment >= opts.max_iterations {
            failed = Some(PfStatus::IterationLimit);
            continue;
        }

        let mut chorded = false;
        let mut dl = 0.0f64;
        if let Some((base, c)) = chord.as_mut() {
            if !c.ready {
                generation += 1;
            }
            let ready = c.ready || c.setup(sys, model, base, state);
            if ready
                && chord_steps < CHORD_STEPS
                && chord_step(
                    sys,
                    model,
                    state,
                    work,
                    base,
                    c,
                    border.as_mut(),
                    generation,
                    &mut dl,
                )
            {
                chorded = true;
                chord_steps += 1;
            } else {
                chord = None;
                segment = iterations;
            }
        }
        if !chorded {
            if !(reuse && factored) {
                jacobian(sys, model, state, &work.s, &mut work.values);
                factored = factor(sys, work);
                generation += 1;
            }
            if !(factored && factored_step(sys, work)) {
                failed = Some(PfStatus::Singular);
                continue;
            }
            if let Some(border) = border.as_mut() {
                match border.extend(sys, model, state, work, Solver::Factored, generation) {
                    Some(d) => dl = d,
                    None => {
                        failed = Some(PfStatus::Singular);
                        continue;
                    }
                }
            }
        }
        let before = worst;
        iterations += 1;
        let (mut dth, mut dv) = (0.0f64, 0.0f64);
        for pair in column(&work.rhs, 0).as_chunks::<2>().0 {
            dth = dth.max(pair[0].abs());
            dv = dv.max(pair[1].abs());
        }
        let mut alpha = 1.0f64
            .min(MAX_DTHETA / dth.max(f64::MIN_POSITIVE))
            .min(MAX_DV / dv.max(f64::MIN_POSITIVE));

        let optimal = opts.step == Step::OptimalMultiplier && !chorded;
        if optimal {
            work.f0.clone_from(&work.f);
        }

        let (pick0, fr0) = (state.pickup, border.as_ref().map_or(0.0, |b| b.residual));

        for attempt in 0..4 {
            let step = column(&work.rhs, 0);
            for k in 0..n {
                work.trial_va[k] = state.va[k] + alpha * step[2 * k];
                work.trial_vm[k] = state.vm[k] + alpha * step[2 * k + 1];
            }
            let (tva, tvm) = (
                std::mem::take(&mut work.trial_va),
                std::mem::take(&mut work.trial_vm),
            );
            if let Some(part) = slack {
                part.apply(model, state, pick0 + alpha * dl);
            }
            let mut trial;
            (worst, trial) = evaluate(
                sys,
                model,
                state,
                border.as_mut(),
                &tva,
                &tvm,
                &mut work.s,
                &mut work.f,
            );
            work.trial_va = tva;
            work.trial_vm = tvm;
            if optimal && trial.is_finite() {
                let border_rows = border.as_ref().map(|b| (fr0, b.residual));
                let mu = optimal_multiplier(state, &work.f0, &work.f, alpha, border_rows);
                if mu != 1.0 {
                    let step = column(&work.rhs, 0);
                    for k in 0..n {
                        work.trial_va[k] = state.va[k] + mu * alpha * step[2 * k];
                        work.trial_vm[k] = state.vm[k] + mu * alpha * step[2 * k + 1];
                    }
                    let (tva, tvm) = (
                        std::mem::take(&mut work.trial_va),
                        std::mem::take(&mut work.trial_vm),
                    );
                    if let Some(part) = slack {
                        part.apply(model, state, pick0 + mu * alpha * dl);
                    }
                    (worst, trial) = evaluate(
                        sys,
                        model,
                        state,
                        border.as_mut(),
                        &tva,
                        &tvm,
                        &mut work.s,
                        &mut work.f,
                    );
                    work.trial_va = tva;
                    work.trial_vm = tvm;
                    alpha *= mu;
                }
                norm = trial;
                break;
            }
            if trial <= norm || attempt == 3 || !trial.is_finite() {
                norm = trial;
                break;
            }
            alpha *= 0.5;
        }
        std::mem::swap(&mut state.va, &mut work.trial_va);
        std::mem::swap(&mut state.vm, &mut work.trial_vm);
        if let Some((_, c)) = chord.as_mut() {
            if chorded && alpha == 1.0 {
                let pick = [dl];
                let tail: &[f64] = if border.is_some() { &pick } else { &[] };
                c.remember(column(&work.rhs, 0), tail);
            } else {
                c.forget();
            }
        }
        if worst > CHORD_CONTRACTION * before {
            if chorded {
                chord = None;
                segment = iterations;
            } else {
                factored = false;
            }
        }
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod sharing;

#[cfg(test)]
mod numerics;
