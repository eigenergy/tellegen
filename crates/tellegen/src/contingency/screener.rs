//! Reuse a grounded sparse DC factor across dispatches.
//!
//! Direct solves use PowerIO. Screening also needs permuted, batched
//! right-hand sides with reusable workspace. Keep the factor in its
//! numerical order and map the analysis rows once.

mod factor;
mod island;
mod outage;
#[cfg(not(target_arch = "wasm32"))]
mod parallel;
mod scan;
#[cfg(test)]
mod tests;

use faer::dyn_stack::MemBuffer;
use faer::Mat;

use super::assembly::{check_solution, electrical_edges, failed, grounded_rhs, Edge};
use super::basis::{operating_point_using, OperatingPoint};
use super::error::Result;
use super::report::{enumerate, ScreenSet};
use super::{BaseFlows, Basis, DcModel};
use factor::Factor;
pub(crate) use factor::{column, column_mut};
pub use factor::{FactorKind, FactorStats};
pub(crate) use outage::{brute_force_after_trips, brute_force_case_flows};

/// A reusable sparse solve tied to an unchanged study model.
/// The borrow fixes its topology, slope and phase settings.
pub struct DcFactor<'a> {
    model: &'a DcModel,
    cache: FactorCache,
}

impl<'a> DcFactor<'a> {
    /// Factor the current electrical network after checking connectivity.
    pub fn new(model: &'a DcModel) -> Result<Self> {
        Ok(Self {
            model,
            cache: FactorCache::new(model)?,
        })
    }

    /// Report the accepted factorization and its storage.
    pub fn stats(&self) -> FactorStats {
        self.cache.stats()
    }

    /// Calculate active branch powers for new per-unit bus injections
    /// using the same convention as [`super::assembly::dc_pf`].
    pub fn flows(&self, injection: &[f64]) -> Result<Vec<f64>> {
        self.cache.dc_flows(self.model, injection)
    }

    /// Evaluate a schedule and base flow choice with the cached DC factor.
    pub fn operating_point(&self, basis: &Basis, base: BaseFlows) -> Result<OperatingPoint> {
        operating_point_using(self.model, basis, base, |p| self.flows(p))
    }
}

pub(crate) struct FactorCache {
    factor: Factor,
    lower_nnz: usize,
    edges: Vec<Edge>,
    pbus: Vec<u32>,
    pfrom: Vec<u32>,
    pto: Vec<u32>,
    pref: u32,
    w: Vec<f64>,
    from: Vec<usize>,
    to: Vec<usize>,
    closed: Vec<bool>,
    zero_slope: Vec<usize>,
    live: Vec<bool>,
    n_source: usize,
    pub(crate) set: ScreenSet,
    m: usize,
    n: usize,
    ref_bus: usize,
}

impl std::fmt::Debug for FactorCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FactorCache")
            .field("factor", &self.kind())
            .field("buses", &self.n)
            .finish_non_exhaustive()
    }
}

// Keep one row per analysis bus so a block of outage solves retains its
// fixed dimension. Constrain isolated rows and the reference to zero with
// unit pivots. The electrical edges already include the chosen tap policy.
fn grounded_triplets(model: &DcModel, edges: &[Edge]) -> Vec<(usize, usize, f64)> {
    let r = model.ref_bus;
    let mut triplets = Vec::with_capacity(4 * edges.len() + 1);
    for &(f, t, w) in edges {
        if f != r {
            triplets.push((f, f, w));
        }
        if t != r {
            triplets.push((t, t, w));
        }
        if f != r && t != r {
            triplets.push((f, t, -w));
            triplets.push((t, f, -w));
        }
    }
    for (i, &live) in model.live.iter().enumerate() {
        if !live || i == r {
            triplets.push((i, i, 1.));
        }
    }
    triplets
}

impl FactorCache {
    pub(crate) fn new(model: &DcModel) -> Result<Self> {
        let edges = electrical_edges(model)?;
        let triplets = grounded_triplets(model, &edges);
        let (factor, lower_nnz) = factor::factorize(model.n, &triplets)?;
        let pbus = factor.bus_order(model.n);
        Ok(Self {
            lower_nnz,
            edges,
            pfrom: model.br_from.iter().map(|&i| pbus[i]).collect(),
            pto: model.br_to.iter().map(|&i| pbus[i]).collect(),
            pref: pbus[model.ref_bus],
            pbus,
            w: model
                .b
                .iter()
                .zip(&model.sw)
                .map(|(&b, &s)| -b * s)
                .collect(),
            m: model.m,
            factor,
            from: model.br_from.clone(),
            to: model.br_to.clone(),
            closed: super::bridges::dc_closed(model),
            zero_slope: (0..model.m)
                .filter(|&e| model.sw[e] > 0. && model.b[e] == 0.)
                .collect(),
            live: model.live.clone(),
            n_source: model.n_source_buses,
            set: enumerate(model),
            n: model.n,
            ref_bus: model.ref_bus,
        })
    }

    pub(crate) fn kind(&self) -> FactorKind {
        self.factor.kind()
    }

    pub(crate) fn stats(&self) -> FactorStats {
        self.factor.stats(self.lower_nnz)
    }

    pub(crate) fn dc_flows(&self, model: &DcModel, injection: &[f64]) -> Result<Vec<f64>> {
        let rhs = grounded_rhs(model, injection)?;
        let mut x = Mat::zeros(self.n, 1);
        let mut mem =
            MemBuffer::try_new(self.factor.solve_scratch(1)).map_err(|e| failed(e.to_string()))?;
        for (i, &p) in rhs.iter().enumerate() {
            column_mut(&mut x, 0)[self.pbus[i] as usize] = p;
        }
        self.factor.solve_in_place(x.as_mut(), &mut mem);
        let mut va: Vec<_> = self
            .pbus
            .iter()
            .map(|&k| column(&x, 0)[k as usize])
            .collect();
        for _ in 0..2 {
            if check_solution(&self.edges, self.ref_bus, &rhs, &va).is_ok() {
                return model.branch_flows(&va);
            }
            let draw = powerio_matrix::calc_edge_laplacian_product(&self.edges, &va);
            for (i, &p) in rhs.iter().enumerate() {
                x[(self.pbus[i] as usize, 0)] = if i == self.ref_bus { 0. } else { p - draw[i] };
            }
            self.factor.solve_in_place(x.as_mut(), &mut mem);
            for (i, &k) in self.pbus.iter().enumerate() {
                va[i] += x[(k as usize, 0)];
            }
        }
        check_solution(&self.edges, self.ref_bus, &rhs, &va)?;
        model.branch_flows(&va)
    }
}
