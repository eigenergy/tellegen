//! A solved AC operating point: voltages, machine outputs, and branch flows,
//! and its JSON form in MW, MVAr, and degrees with source identities.

use serde::{Deserialize, Serialize};

use crate::contingency::ac::controls::{QLimit, NO_SHUNT};
use crate::contingency::ac::model::{AcModel, C};
use crate::contingency::ac::newton::{injections, AcState, Aux, ControlCap, Outcome, PfStatus};
use crate::contingency::ac::share;
use crate::contingency::ac::system::AcSystem;
use crate::contingency::error::{invalid, Result};

/// A solved (or abandoned) power flow in per unit and radians, dense order.
#[derive(Clone, Debug)]
pub struct AcSolution {
    study: std::sync::Arc<()>,
    pub status: PfStatus,
    pub iterations: u32,
    /// Largest physical mismatch at the last iterate, per unit.
    pub max_mismatch: f64,
    /// The outer loops that stopped at their cap: the iterate converged, but
    /// their controls may not have settled. Empty when every one settled.
    pub unsettled: Vec<ControlCap>,
    /// Times the converged iterate reopened to split groups' reactive output
    /// again.
    pub share_rounds: u32,
    pub vm: Vec<f64>,
    pub va: Vec<f64>,
    /// Active and reactive output per dense generator.
    pub pg: Vec<f64>,
    pub qg: Vec<f64>,
    /// Complex power entering each dense branch at its from and to end;
    /// zero on an open branch.
    pub s_from: Vec<C>,
    pub s_to: Vec<C>,
    /// Each bus against its regulating machines' reactive range.
    pub q_limit: Vec<QLimit>,
    /// Control positions at the end of the solve: every dense branch's tap
    /// and shift (radians), and every switched shunt's susceptance.
    pub tap: Vec<f64>,
    pub shift: Vec<f64>,
    pub shunt_b: Vec<f64>,
}

impl AcSolution {
    /// Read the solution out of a finished solve.
    pub(crate) fn from_state(
        sys: &AcSystem,
        model: &AcModel,
        state: &AcState,
        outcome: Outcome,
    ) -> AcSolution {
        let mut s = vec![(0.0, 0.0); sys.n];
        injections(sys, state, &state.va, &state.vm, &mut s);
        let (pg, qg) = machine_outputs(model, state, &s);
        let (s_from, s_to) = branch_flows(model, state);
        AcSolution {
            study: model.study.clone(),
            status: outcome.status,
            iterations: outcome.iterations,
            max_mismatch: outcome.max_mismatch,
            unsettled: outcome.unsettled.caps(),
            share_rounds: outcome.share_rounds,
            vm: state.vm.clone(),
            va: state.va.clone(),
            pg,
            qg,
            s_from,
            s_to,
            // A continuous shunt uses the same equation switch as a PV
            // machine. Report its stop separately from machine limits.
            q_limit: state
                .limit
                .iter()
                .zip(&state.regulator)
                .map(|(&limit, &regulator)| match regulator {
                    NO_SHUNT => limit,
                    _ => QLimit::Free,
                })
                .collect(),
            tap: state.tap.clone(),
            shift: state.shift.clone(),
            shunt_b: state.shunt_b.clone(),
        }
    }
}

/// The complex power entering every dense branch at both ends.
pub(crate) fn branch_flows(model: &AcModel, state: &AcState) -> (Vec<C>, Vec<C>) {
    // Use the same physical terminal blocks as the regulator residuals.
    // The final diagnostic iterate may be outside the voltage domain.
    (0..model.dc.m)
        .map(|e| {
            if state.closed[e] {
                super::controls::injection(model, state, e, state.tap[e], state.shift[e])
            } else {
                ((0., 0.), (0., 0.))
            }
        })
        .unzip()
}

/// Every machine's output at the solved injections `s`.
///
/// A machine that shares no group keeps its stated output, or its one
/// output when it regulates with no reactive range. A machine that
/// follows a group another bus leads gives its assignment, the output its
/// bus balances at ([`crate::contingency::ac::share`]). At a bus leading a group, or at
/// the reference bus, the bus's reactive generation `Q_k + Qd_k(V_k)` less
/// its fixed output is split among its own machines in the group by the
/// group's rule ([`crate::contingency::ac::share::allocate`]: `RMPCT` within each
/// machine's limits for a PSS/E source, the reactive ranges otherwise,
/// MATPOWER's rule); a group at a limit holds every machine at its own. The
/// reference bus's first machine takes the active power the others at that
/// bus do not schedule, net of a contingency's load or generation change
/// there ([`AcState::p_change`]; `q_change` is already in `q_fixed`).
pub(crate) fn machine_outputs(model: &AcModel, state: &AcState, s: &[C]) -> (Vec<f64>, Vec<f64>) {
    let dc = &model.dc;
    let gens = &model.gens;
    let k = gens.len();
    let n = dc.n;
    let mut pg = state.gen_p.clone();
    let mut qg: Vec<f64> = (0..k)
        .map(|j| {
            if state.gen_on[j] {
                gens.fixed_output(j)
            } else {
                0.0
            }
        })
        .collect();
    let mut at_bus: Vec<Vec<usize>> = vec![Vec::new(); n];
    for (j, &bus) in gens.bus.iter().enumerate() {
        if state.gen_on[j] {
            at_bus[bus].push(j);
        } else {
            pg[j] = 0.0;
        }
    }
    for (bus, machines) in at_bus.iter().enumerate() {
        if let (Aux::Ref { .. }, Some(&first)) = (state.aux[bus], machines.first()) {
            // A contingency's change at the bus is an injection apart from
            // the machines ([`AcState::p_change`]): a load change of `-dp`
            // is `dp` more for the machines to give.
            let p_gen =
                s[bus].0 + load_at(&state.p_load(model, bus), state.vm[bus]) - state.p_change[bus];
            let others: f64 = machines.iter().skip(1).map(|&j| pg[j]).sum();
            pg[first] = p_gen - others;
        }
    }
    for (l, members) in share::groups(model, state) {
        for &j in &members {
            if gens.bus[j] != l {
                qg[j] = state.assigned[j];
            }
        }
        let own: Vec<usize> = members.into_iter().filter(|&j| gens.bus[j] == l).collect();
        if own.is_empty() {
            continue;
        }
        let limit = if matches!(state.aux[l], Aux::Ref { .. }) {
            QLimit::Free
        } else {
            state.limit[l]
        };
        match limit {
            QLimit::Max => own.iter().for_each(|&j| qg[j] = gens.qmax[j]),
            QLimit::Min => own.iter().for_each(|&j| qg[j] = gens.qmin[j]),
            QLimit::Free => {
                let q_gen = s[l].1 + load_at(&state.q_load(model, l), state.vm[l]);
                let rest = q_gen - state.q_fixed[l];
                for (&j, q) in own.iter().zip(share::allocate(
                    model,
                    &own,
                    rest,
                    &state.gen_p,
                    state.limits,
                )) {
                    qg[j] = q;
                }
            }
        }
    }
    (pg, qg)
}

fn load_at(c: &[f64; 3], v: f64) -> f64 {
    c[0] + c[1] * v + c[2] * v * v
}

/// One bus of a power flow report.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[non_exhaustive]
pub struct BusVoltageRow {
    pub bus: usize,
    pub vm: f64,
    pub va_deg: f64,
}

/// One in-service generator's output, keyed by one based row.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[non_exhaustive]
pub struct GenOutputRow {
    pub gen: usize,
    pub bus: usize,
    pub pg_mw: f64,
    pub qg_mvar: f64,
}

/// One in-service branch's flow at both ends, keyed by one based row.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[non_exhaustive]
pub struct BranchFlowRow {
    pub branch: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uid: Option<String>,
    pub p_from_mw: f64,
    pub q_from_mvar: f64,
    pub p_to_mw: f64,
    pub q_to_mvar: f64,
    /// MVA limit. Zero forbids transfer and None means unlimited.
    pub rate_mva: Option<f64>,
    /// Largest rated terminal power divided by a finite positive rating.
    pub loading: Option<f64>,
}

/// One switched shunt under voltage control, keyed by its reported bus.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[non_exhaustive]
pub struct SwitchedShuntRow {
    pub bus: usize,
    /// Its susceptance at the solution, MVAr at one per unit voltage.
    pub b_mvar: f64,
}

/// A power flow result in MW, MVAr, and degrees with explicit bus numbering.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[non_exhaustive]
pub struct PowerFlowReport {
    /// Numbering of bus results; equipment identities retain file endpoints.
    #[serde(default = "crate::contingency::BusNumbering::missing")]
    pub bus_numbering: crate::contingency::BusNumbering,
    /// Always `"ac"`.
    pub basis: String,
    pub status: PfStatus,
    pub iterations: u32,
    /// Maximum per-unit or angle residual multiplied by the MVA base.
    pub max_mismatch_mva: f64,
    /// True only after convergence with no capped or frozen controls.
    #[serde(default)]
    pub controls_settled: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unsettled: Vec<ControlCap>,
    pub base_mva: f64,
    pub losses_mw: f64,
    pub losses_mvar: f64,
    pub buses: Vec<BusVoltageRow>,
    pub generators: Vec<GenOutputRow>,
    pub branches: Vec<BranchFlowRow>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub switched_shunts: Vec<SwitchedShuntRow>,
}

impl PowerFlowReport {
    /// Report `solution` against rating set `rating`. Dense rows must
    /// belong to the prepared model that produced the solution. An
    /// unrepresentable measurement fails before JSON can replace it with
    /// null. Loading is absent if the ratio is undefined or overflows.
    pub fn new(
        model: &AcModel,
        solution: &AcSolution,
        rating: crate::contingency::ac::model::Rating,
    ) -> Result<Self> {
        model.check_layout(solution)?;
        let dc = &model.dc;
        let base = dc.base_mva;
        let buses = (0..dc.n)
            .map(|k| BusVoltageRow {
                bus: dc.report_bus(k),
                vm: solution.vm[k],
                va_deg: solution.va[k].to_degrees(),
            })
            .collect();
        let generators = (0..dc.k)
            .filter(|&j| !dc.gen_synthetic[j])
            .map(|j| GenOutputRow {
                gen: dc.gen_ids[j],
                bus: dc.report_bus(dc.gen_bus[j]),
                pg_mw: solution.pg[j] * base,
                qg_mvar: solution.qg[j] * base,
            })
            .collect();
        let rates = &model.branches.rate[rating.index()];
        if rates.len() != dc.m || rates.iter().any(|&r| r.is_nan() || r < 0.) {
            return Err(invalid("invalid AC branch rating table"));
        }
        let (mut losses_mw, mut losses_mvar) = (0.0, 0.0);
        let branches = (0..dc.m)
            .map(|e| {
                let (sf, st) = (solution.s_from[e], solution.s_to[e]);
                losses_mw += (sf.0 + st.0) * base;
                losses_mvar += (sf.1 + st.1) * base;
                let worst = model.rated_flow(e, sf.0.hypot(sf.1), st.0.hypot(st.1));
                BranchFlowRow {
                    branch: dc.branch_ids[e],
                    uid: dc.branch_uids[e].clone(),
                    p_from_mw: sf.0 * base,
                    q_from_mvar: sf.1 * base,
                    p_to_mw: st.0 * base,
                    q_to_mvar: st.1 * base,
                    rate_mva: rates[e].is_finite().then_some(rates[e] * base),
                    loading: super::screen::ratio(worst, rates[e]),
                }
            })
            .collect();
        let switched_shunts = model
            .switched_shunts
            .iter()
            .zip(&solution.shunt_b)
            .map(|(shunt, &b)| SwitchedShuntRow {
                bus: dc.report_bus(shunt.bus as usize),
                b_mvar: b * base,
            })
            .collect();
        let report = PowerFlowReport {
            bus_numbering: dc.bus_numbering(),
            basis: "ac".into(),
            status: solution.status,
            iterations: solution.iterations,
            max_mismatch_mva: solution.max_mismatch * base,
            controls_settled: solution.status == PfStatus::Converged
                && solution.unsettled.is_empty(),
            unsettled: solution.unsettled.clone(),
            base_mva: base,
            losses_mw,
            losses_mvar,
            buses,
            generators,
            branches,
            switched_shunts,
        };
        report.validate_measurements()?;
        Ok(report)
    }

    fn validate_measurements(&self) -> Result<()> {
        let finite = [
            self.base_mva,
            self.max_mismatch_mva,
            self.losses_mw,
            self.losses_mvar,
        ]
        .into_iter()
        .chain(self.buses.iter().flat_map(|r| [r.vm, r.va_deg]))
        .chain(self.generators.iter().flat_map(|r| [r.pg_mw, r.qg_mvar]))
        .chain(self.branches.iter().flat_map(|r| {
            [r.p_from_mw, r.q_from_mvar, r.p_to_mw, r.q_to_mvar]
                .into_iter()
                .chain(r.rate_mva)
                .chain(r.loading)
        }))
        .chain(self.switched_shunts.iter().map(|r| r.b_mvar))
        .all(f64::is_finite);
        if !finite || self.base_mva <= 0. {
            return Err(invalid(
                "AC report needs a positive MVA base and finite measurements in physical units",
            ));
        }
        Ok(())
    }
}

impl AcModel {
    fn check_layout(&self, s: &AcSolution) -> Result<()> {
        self.check_switches()?;
        let (n, m, k) = (self.dc.n, self.dc.m, self.gens.len());
        if !std::sync::Arc::ptr_eq(&self.study, &s.study)
            || [s.vm.len(), s.va.len(), s.q_limit.len()] != [n; 3]
            || [s.pg.len(), s.qg.len()] != [k; 2]
            || [s.s_from.len(), s.s_to.len(), s.tap.len(), s.shift.len()] != [m; 4]
            || s.shunt_b.len() != self.switched_shunts.len()
        {
            return Err(invalid(
                "AC solution and prepared network have different rows",
            ));
        }
        Ok(())
    }

    /// Carry a settled solution into a later study of this prepared model.
    /// Preserve the dispatch and update the shunt admittance by its change
    /// so a subsequent locked solve sees the final device settings.
    pub fn start_from(&mut self, s: &AcSolution) -> Result<()> {
        self.check_layout(s)?;
        if s.status != PfStatus::Converged
            || s.unsettled.iter().any(|cap| cap.is_cap())
            || !s.max_mismatch.is_finite()
            || s.vm.iter().zip(&self.buses.role).any(|(&v, r)| {
                !v.is_finite() || (v <= 0. && !matches!(r, super::BusRole::Isolated))
            })
            || s.tap.iter().any(|&tap| !tap.is_finite() || tap <= 0.)
            || s.va
                .iter()
                .chain(&s.qg)
                .chain(&s.pg)
                .chain(&s.shift)
                .any(|v| !v.is_finite())
        {
            return Err(invalid(
                "AC starting state must be a settled, finite operating point",
            ));
        }
        let mut bs = self.buses.bs.clone();
        for (device, &setting) in self.switched_shunts.iter().zip(&s.shunt_b) {
            if !setting.is_finite() || !(device.bmin..=device.bmax).contains(&setting) {
                return Err(invalid("switched shunt setting exceeds its range"));
            }
            bs[device.bus as usize] += setting - device.b0;
        }
        if bs.iter().any(|v| !v.is_finite()) {
            return Err(invalid("invalid total shunt susceptance"));
        }
        self.buses.vm0.clone_from(&s.vm);
        self.buses.va0.clone_from(&s.va);
        self.gens.qg.clone_from(&s.qg);
        self.branches.tap.clone_from(&s.tap);
        self.branches.shift.clone_from(&s.shift);
        self.branches.bs.clone_from(&bs);
        self.buses.bs = bs;
        for (device, &setting) in self.switched_shunts.iter_mut().zip(&s.shunt_b) {
            device.b0 = setting;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
