//! A single forward solve gives all three responses to an active demand edit.
//! Qualify this column for an interactive preview only. Exact solves and the
//! general sensitivity API retain their existing behavior.
use super::{
    DcKkt, DcNetwork, DcOpfSolution, Differentiable, End, Operand, Parameter, Power, SensError,
    SNAP_TOL,
};
use crate::model::csr_row;
use crate::sens::{served_units_label, solve_refined};
use crate::study::{DemandResponse, DemandSensitivity, PreviewColumn, PreviewValue};

const DEMAND: Parameter = Parameter::Demand(Power::Active);
// Reject a column that loses a material fraction of the demand step to
// regularization. Measured in MW per MW, independent of the power base.
const BALANCE_TOL: f64 = 1e-4;
// A binding network constraint can amplify a small flow residual into
// several times that error in the dispatch slope. Reserve 0.1% of the
// predicted distance to the next change of active set in this case.
const NETWORK_STEP_MARGIN: f64 = 1e-3;

/// Signed changes in per-unit demand that keep every constraint in its
/// current state. Only the intersection is needed, never a second solve.
struct Interval {
    lower: f64,
    upper: f64,
}

impl Interval {
    /// Require gap + step * slope > 0.
    fn positive(&mut self, gap: f64, slope: f64) -> Option<()> {
        if !gap.is_finite() || gap <= 0. || !slope.is_finite() {
            return None;
        }
        if slope < 0. {
            self.upper = self.upper.min(-gap / slope);
        } else if slope > 0. {
            self.lower = self.lower.max(-gap / slope);
        }
        Some(())
    }

    /// A slack bound can be reached. A binding one may release when its
    /// multiplier reaches zero. Reject ambiguous or non-tangent columns.
    fn bound(
        &mut self,
        gap: f64,
        slope: f64,
        dual: f64,
        d_dual: f64,
        dual_tol: f64,
    ) -> Option<bool> {
        if !gap.is_finite() || !dual.is_finite() {
            return None;
        }
        if gap > SNAP_TOL {
            // For an inactive bound both its multiplier and its derivative
            // should be zero. A small gap can magnify the residual multiplier
            // in the differentiated complementarity equation by 1 / gap.
            if dual.abs() > dual_tol * gap.min(1.) || d_dual.abs() > dual_tol {
                return None;
            }
            // Keep the predicted point outside the same tolerance band.
            self.positive(gap - SNAP_TOL, slope)?;
            return Some(false);
        }
        if gap < -SNAP_TOL || slope.abs() > BALANCE_TOL {
            return None;
        }
        self.positive(dual - dual_tol, d_dual)?;
        Some(true)
    }
}

impl<'a> DcKkt<'a> {
    pub(crate) fn demand_sensitivity(
        dc: &'a DcNetwork,
        sol: &DcOpfSolution,
        bus: usize,
    ) -> Result<Option<DemandSensitivity>, SensError> {
        let Some(b) = dc.bus_ids.iter().position(|&id| id == bus) else {
            return Ok(None);
        };
        if dc.bus_source_rows[b].is_none() {
            return Ok(None);
        }

        let sys = Self::new(dc, sol)?;
        let spec = sys.solve_spec();
        let rhs = sys.parameter_jacobian(DEMAND, &[b])?;
        let x = solve_refined(
            sys.dim(),
            &sys.jacobian(),
            rhs,
            spec.eps,
            spec.refine_iters,
            spec.tol_factor,
        )
        .map_err(SensError::Solve)?;
        // dz/dd = -K^-1 dK/dd, in the same convention as sensitivity().
        let dz: Vec<_> = (0..sys.dim()).map(|i| -x[(i, 0)]).collect();
        if !dz.iter().all(|v| v.is_finite()) {
            return Ok(None);
        }
        let column = |operand| -> Result<PreviewColumn, SensError> {
            let selector = sys.operand_selector(operand)?;
            let scale = selector.sign * sys.unit_scale(operand, DEMAND);
            let values = selector
                .elements
                .into_iter()
                .zip(selector.map)
                .map(|(index, rows)| PreviewValue {
                    element: sys.element_id(operand.axis(), index),
                    index,
                    value: scale * rows.into_iter().map(|(r, w)| w * dz[r]).sum::<f64>(),
                })
                .collect();
            Ok(PreviewColumn {
                operand,
                values,
                units: served_units_label(operand, DEMAND),
            })
        };

        let response = if let Some(range) = sys.demand_interval(sol, b, &dz) {
            let scale = dc.base_mva;
            Some(DemandResponse {
                minimum_step_mw: range.lower * scale,
                maximum_step_mw: range.upper * scale,
                flows: column(Operand::Flow {
                    power: Power::Active,
                    end: End::From,
                })?,
                dispatch: column(Operand::Dispatch(Power::Active))?,
            })
        } else {
            None
        };
        Ok(Some(DemandSensitivity {
            bus,
            prices: column(Operand::Price(Power::Active))?,
            response,
        }))
    }

    // Inspect the original multipliers. The KKT assembly zeroes some
    // multipliers on the assumption that their constraints are inactive.
    fn demand_interval(&self, sol: &DcOpfSolution, bus: usize, dz: &[f64]) -> Option<Interval> {
        let (dc, i) = (self.dc, &self.idx);
        if !sol.optimal || dc.allow_shed {
            return None;
        }
        let pg = &dz[i.pg..i.pg + dc.k];
        let flow = &dz[i.f..i.f + dc.m];
        let va = &dz[i.va..i.va + dc.n];

        // The solver regularizes the KKT matrix. Check the physical response
        // independently, including balance at buses with no generation.
        if (pg.iter().sum::<f64>() - 1.).abs() > BALANCE_TOL {
            return None;
        }
        let mut net = vec![0.; dc.n];
        net[bus] = -1.;
        for (&b, &mw) in dc.gen_bus.iter().zip(pg) {
            net[b] += mw;
        }
        for (b, injection) in net.iter().enumerate() {
            let out: f64 = csr_row(&dc.incidence, b)
                .map(|(e, sign)| sign * flow[e])
                .sum();
            if (injection - out).abs() > BALANCE_TOL {
                return None;
            }
        }

        let mut range = Interval {
            lower: f64::NEG_INFINITY,
            upper: f64::INFINITY,
        };
        // Compare with the local price change per unit of demand. A high
        // price level or steep response elsewhere can hide an ambiguous
        // constraint. A branch must pass at both terminals.
        let bus_tol = |bus: usize| (dz[i.nu_bal + bus].abs() * BALANCE_TOL).max(SNAP_TOL);
        let branch_tol = |e| {
            csr_row(&dc.branch_incidence, e)
                .map(|(bus, _)| bus_tol(bus))
                .reduce(f64::min)
                .unwrap_or(SNAP_TOL)
        };
        let mut linear_prices = Vec::new();
        for (g, &slope) in pg.iter().enumerate() {
            let mut pinned = false;
            if dc.generator_capability_active[g] {
                if dc.gmin[g] == dc.gmax[g] {
                    if slope.abs() > BALANCE_TOL {
                        return None;
                    }
                    continue;
                }
                let tol = bus_tol(dc.gen_bus[g]);
                pinned |= range.bound(
                    sol.pg[g] - dc.gmin[g],
                    slope,
                    sol.rho_lb[g],
                    dz[i.rho_lb + g],
                    tol,
                )?;
                pinned |= range.bound(
                    dc.gmax[g] - sol.pg[g],
                    -slope,
                    sol.rho_ub[g],
                    dz[i.rho_ub + g],
                    tol,
                )?;
            }

            let marginal = if let Some(cost) = &dc.piecewise_costs[g] {
                // At a kink two segments attain the maximum together. In
                // a segment's interior keep its line above every other one.
                let value = cost.evaluate(sol.pg[g]);
                let mut slopes = cost
                    .slopes
                    .iter()
                    .zip(&cost.intercepts)
                    .filter(|&(&a, &b)| (a * sol.pg[g] + b - value).abs() <= SNAP_TOL)
                    .map(|(&a, _)| a);
                let active = slopes.next()?;
                if slopes.any(|a| a != active) {
                    return None;
                }
                let duals = sol.cost_segment_duals[g].as_ref()?;
                for ((&a, &b), &dual) in cost.slopes.iter().zip(&cost.intercepts).zip(duals) {
                    if a != active {
                        // Segment multipliers are weights that sum to one.
                        if dual.abs() > BALANCE_TOL {
                            return None;
                        }
                        range.positive(value - a * sol.pg[g] - b, slope * (active - a))?;
                    }
                }
                active
            } else {
                dc.cl[g] + 2. * dc.cq[g] * sol.pg[g]
            };

            // Strict convexity fixes the other free outputs. For two
            // linear units, balance and equal total cost fix both outputs
            // only if their marginal costs differ. This allows congestion
            // to separate two marginal units. Do not infer uniqueness from
            // a balanced regularized column or numerically flat curvature.
            if pinned {
                continue;
            }
            if dc.cq[g] == 0. {
                linear_prices.push(marginal);
                if linear_prices.len() > 2 {
                    return None;
                }
            } else if dc.cq[g] / dc.base_mva <= SNAP_TOL * marginal.abs().max(1.) {
                // The cost curvature over a 1 MW step is too small to
                // reliably distinguish nearby dispatches in an exact solve.
                return None;
            }
        }
        if let [a, b] = linear_prices.as_slice() {
            if (a - b).abs() <= SNAP_TOL * a.abs().max(b.abs()).max(1.) {
                return None;
            }
        }
        let mut constrained = false;
        for (e, &slope) in flow.iter().enumerate() {
            let tol = branch_tol(e);
            if dc.thermal_limit_active[e] {
                constrained |= range.bound(
                    dc.fmax[e] + sol.f[e],
                    slope,
                    sol.lam_lb[e],
                    dz[i.lam_lb + e],
                    tol,
                )?;
                constrained |= range.bound(
                    dc.fmax[e] - sol.f[e],
                    -slope,
                    sol.lam_ub[e],
                    dz[i.lam_ub + e],
                    tol,
                )?;
            }
            if dc.angle_bound_active[e] {
                let angle = dc.angle_difference(&sol.va, e);
                let da = dc.angle_difference(va, e);
                let lower = range.bound(
                    angle - dc.angmin[e],
                    da,
                    sol.gamma_lb[e],
                    dz[i.gamma_lb + e],
                    tol,
                )?;
                let upper = range.bound(
                    dc.angmax[e] - angle,
                    -da,
                    sol.gamma_ub[e],
                    dz[i.gamma_ub + e],
                    tol,
                )?;
                // At fixed susceptance and phase shift a binding angle also
                // fixes the flow. A small angle error on a low-reactance
                // line can imply a large MW error.
                constrained |= lower || upper;
                if (lower || upper) && slope.abs() > BALANCE_TOL {
                    return None;
                }
            }
        }
        for ((row, idx), &dual) in dc.linear_rows.iter().zip(&i.linear).zip(&sol.linear_duals) {
            let value = row.evaluate(&sol.f, &sol.pg);
            let slope = row.evaluate(flow, pg);
            let tol = row
                .flow
                .iter()
                .map(|&(e, _)| branch_tol(e))
                .chain(row.generation.iter().map(|&(g, _)| bus_tol(dc.gen_bus[g])))
                .reduce(f64::min)
                .unwrap_or(SNAP_TOL);
            constrained |= idx.equality.is_some();
            if idx.equality.is_some() && slope.abs() > BALANCE_TOL {
                return None;
            }
            if let (Some(bound), Some(r)) = (row.lower_mw, idx.lower) {
                constrained |= range.bound(
                    value - bound / dc.base_mva,
                    slope,
                    (-dual).max(0.),
                    dz[r],
                    tol,
                )?;
            }
            if let (Some(bound), Some(r)) = (row.upper_mw, idx.upper) {
                constrained |= range.bound(
                    bound / dc.base_mva - value,
                    -slope,
                    dual.max(0.),
                    dz[r],
                    tol,
                )?;
            }
        }
        // Neither endpoint is an operating point for the preview.
        let margin = if constrained {
            NETWORK_STEP_MARGIN
        } else {
            BALANCE_TOL
        };
        range.lower *= 1. - margin;
        range.upper *= 1. - margin;
        (range.lower.is_finite() && range.upper.is_finite() && range.lower < 0. && range.upper > 0.)
            .then_some(range)
    }
}
