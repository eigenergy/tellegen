//! Solve a switched DC power flow with PowerIO's sparse grounded Laplacian.
//! The reference balances the net injection and fixes the angle origin.

use powerio_matrix::{calc_edge_laplacian_product, GroundedLaplacianFactor};

use super::bridges::connected_columns;
use super::error::{invalid, Result};
use super::DcModel;
use crate::{EngineError, ErrorCode};

/// Results in the analysis rows of the model.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct DcPfSolution {
    /// Bus angles in radians. Reference and isolated angles are zero.
    pub va: Vec<f64>,
    /// Per-unit active powers from the first terminal to the second.
    /// Corrections are applied before rounding the updated bus angles.
    pub f: Vec<f64>,
    /// Net injection needed at the reference, including its shunt, in per unit.
    pub reference_injection: f64,
}

/// Solve for bus angles and active powers using one net injection per
/// analysis bus, in per unit. Include generation, demand and DC links in
/// `injection`. The solve adds conductance withdrawals and phase shifts.
/// A finite reference entry is required and is replaced by the balancing
/// injection. Every isolated entry must be zero.
pub fn dc_pf(model: &DcModel, injection: &[f64]) -> Result<DcPfSolution> {
    let edges = electrical_edges(model)?;
    let rhs = grounded_rhs(model, injection)?;
    let factor = GroundedLaplacianFactor::from_edges(model.n, &edges, &[model.ref_bus])
        .map_err(|err| failed(format!("cannot factor the grounded DC network. {err}")))?;
    let mut va = factor.solve(&rhs);
    let f = checked_flows(model, injection, &mut va, Some(rhs), |delta| {
        delta.copy_from_slice(&factor.solve(delta));
    })?;
    let r = model.ref_bus;
    let mut reference_injection = model.shunt_conductance[r];
    for (e, &p) in f.iter().enumerate() {
        if model.br_from[e] == model.br_to[e] {
            continue;
        }
        if model.br_from[e] == r {
            reference_injection += p;
        } else if model.br_to[e] == r {
            reference_injection -= p;
        }
    }
    if !reference_injection.is_finite() {
        return Err(failed("nonfinite DC reference injection"));
    }
    Ok(DcPfSolution {
        va,
        f,
        reference_injection,
    })
}

// Check terminal powers in per unit. A caller returning angles supplies
// the spent right-hand side as scratch. Otherwise we can reuse the angles
// themselves once branch powers are known.
pub(super) fn checked_flows(
    model: &DcModel,
    injection: &[f64],
    va: &mut [f64],
    mut scratch: Option<Vec<f64>>,
    mut solve: impl FnMut(&mut [f64]),
) -> Result<Vec<f64>> {
    if va[model.ref_bus] != 0. || va.iter().any(|a| !a.is_finite()) {
        return Err(failed("invalid voltage angles in the grounded DC solution"));
    }
    let mut flow = model.branch_flows(va)?;
    let (mut angles, balance) = match scratch.as_deref_mut() {
        Some(rhs) => (Some(va), rhs),
        None => (None, va),
    };
    let mut remaining = 2;
    loop {
        for (i, value) in balance.iter_mut().enumerate() {
            *value = injection[i] - model.shunt_conductance[i];
        }
        for (e, &p) in flow.iter().enumerate() {
            let (f, t) = (model.br_from[e], model.br_to[e]);
            if f != t {
                balance[f] -= p;
                balance[t] += p;
            }
        }
        balance[model.ref_bus] = 0.;
        let Some(i) = balance
            .iter()
            .position(|p| !p.is_finite() || p.abs() > 1e-9)
        else {
            return Ok(flow);
        };
        if remaining == 0 || balance.iter().any(|p| !p.is_finite()) {
            return Err(failed(format!(
                "DC residual at bus index {i} is {:.3e} per unit",
                balance[i]
            )));
        }
        remaining -= 1;
        solve(balance);
        if balance[model.ref_bus] != 0. || balance.iter().any(|d| !d.is_finite()) {
            return Err(failed("invalid DC correction"));
        }
        // Retain the small angle difference across a stiff link even if
        // adding the correction to two large bus angles would lose it.
        for (e, p) in flow.iter_mut().enumerate() {
            let delta = balance[model.br_from[e]] - balance[model.br_to[e]];
            *p -= model.sw[e] * model.b[e] * delta;
            if !p.is_finite() {
                return Err(failed("nonfinite corrected DC flow"));
            }
        }
        if let Some(va) = angles.as_deref_mut() {
            for (a, &delta) in va.iter_mut().zip(balance.iter()) {
                *a += delta;
                if !a.is_finite() {
                    return Err(failed("invalid corrected DC voltage angle"));
                }
            }
        }
    }
}

pub(crate) type Edge = (usize, usize, f64);

pub(crate) fn electrical_edges(dc: &DcModel) -> Result<Vec<Edge>> {
    let closed = connected_columns(dc)?;
    Ok((0..dc.m)
        .filter(|&e| closed[e] && dc.br_from[e] != dc.br_to[e])
        .map(|e| (dc.br_from[e], dc.br_to[e], -dc.b[e]))
        .collect())
}

// Branch powers contain an additive phase term. Its signed sum is
// withdrawn at each bus before applying the symmetric Laplacian.
pub(crate) fn grounded_rhs(model: &DcModel, injection: &[f64]) -> Result<Vec<f64>> {
    if injection.len() != model.n
        || model.shunt_conductance.len() != model.n
        || model.flow_offset.len() != model.m
    {
        return Err(invalid(format!(
            "expected {} net injections and shunts and {} phase terms",
            model.n, model.m
        )));
    }
    let mut rhs = Vec::with_capacity(model.n);
    for (i, &p) in injection.iter().enumerate() {
        if !p.is_finite() || !model.shunt_conductance[i].is_finite() {
            return Err(invalid(format!(
                "nonfinite injection or shunt at bus {}",
                model.bus_ids[i]
            )));
        }
        if !model.live[i] && (p != 0. || model.shunt_conductance[i] != 0.) {
            return Err(invalid(format!(
                "isolated bus {} has a nonzero injection or shunt",
                model.bus_ids[i]
            )));
        }
        rhs.push(p - model.shunt_conductance[i]);
    }
    for (e, &shift) in model.flow_offset.iter().enumerate() {
        if !shift.is_finite() {
            return Err(invalid(format!("nonfinite phase term at column {e}")));
        }
        let (f, t) = (model.br_from[e], model.br_to[e]);
        if model.sw[e] > 0. && f != t {
            rhs[f] -= shift;
            rhs[t] += shift;
        }
    }
    rhs[model.ref_bus] = 0.;
    if rhs.iter().any(|p| !p.is_finite()) {
        return Err(invalid("DC withdrawals exceed the per-unit range"));
    }
    Ok(rhs)
}

pub(crate) fn failed(message: impl Into<String>) -> EngineError {
    EngineError::new(ErrorCode::NotConverged, message)
}

// Check the equations in bus order. The reference row has been replaced
// by its zero angle and therefore carries no injection equation.
pub(crate) fn check_solution(
    edges: &[Edge],
    reference: usize,
    rhs: &[f64],
    va: &[f64],
) -> Result<()> {
    if va.iter().any(|v| !v.is_finite()) || va[reference] != 0. {
        return Err(failed("invalid voltage angles in the grounded DC solution"));
    }
    let mut draw = calc_edge_laplacian_product(edges, va);
    draw[reference] = 0.;
    let scale = rhs.iter().fold(1_f64, |m, p| m.max(p.abs()));
    for (i, (&a, &p)) in draw.iter().zip(rhs).enumerate() {
        let residual = (a - p).abs();
        if !residual.is_finite() || residual > 1e-7 * scale {
            return Err(failed(format!(
                "DC residual at bus index {i} is {residual:.3e} per unit"
            )));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
