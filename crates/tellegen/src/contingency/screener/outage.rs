//! Reuse a grounded factor for simultaneous branch and injection changes.

use faer::dyn_stack::MemBuffer;
use faer::linalg::solvers::Solve;
use faer::Mat;

use super::{column, column_mut, failed, DcFactor, FactorCache, Result};
use crate::contingency::assembly::dc_pf;
use crate::contingency::bridges::{components, dc_closed};
use crate::contingency::error::invalid;
use crate::contingency::DcModel;

// Outages with little transfer capacity left on parallel paths amplify
// errors. Refine these transfer columns and refuse unstable divisions.
pub(super) const SINGULAR_TOL: f64 = 1e-6;
const REFINE_DEN: f64 = 1e-2;

// Keep a worker's dense block below 64 MiB whenever a column itself fits.
// For a very large simultaneous opening, refactoring the sparse network
// avoids a quadratic dense update.
const BLOCK_VALUES: usize = 8 * 1024 * 1024;

impl DcFactor<'_> {
    /// Solve one connected outage without changing the model. Opened
    /// columns and injection bus positions are dense, zero based. Changes
    /// add to the specified net injections, in per unit. An opened column
    /// carries zero power. A split network returns an error.
    pub fn post_flows(
        &self,
        injection: &[f64],
        opened: &[u32],
        changes: &[(u32, f64)],
    ) -> Result<Vec<f64>> {
        let dc = self.model;
        let base = self.flows(injection)?;
        let mut removed = vec![false; dc.m];
        let mut closed = dc_closed(dc);
        for &k in opened {
            let e = k as usize;
            if e >= dc.m || dc.sw[e] == 0. || removed[e] {
                return Err(invalid(format!("column {k} is absent, open or repeated")));
            }
            closed[e] = false;
            removed[e] = true;
        }
        for &(i, p) in changes {
            if dc.live.get(i as usize) != Some(&true) || !p.is_finite() {
                return Err(invalid(format!("invalid change at bus index {i}")));
            }
        }
        let labels = components(dc.n, &dc.br_from, &dc.br_to, &closed);
        if (0..dc.n).any(|i| dc.live[i] && labels[i] != labels[dc.ref_bus]) {
            return Err(invalid("the requested openings split the DC network"));
        }
        let cache = &self.cache;
        let cols = opened.len() + usize::from(!changes.is_empty());
        if !cache.fits_update(cols) {
            let mut flow = super::brute_force_case_flows(dc, injection, opened, changes)?;
            for &k in opened {
                flow[k as usize] = 0.;
            }
            return Ok(flow);
        }
        let mut work = cache.workspace(cols);
        cache.set_case_rhs(&mut work.rhs, 0, opened, changes);
        cache.solve_block(&mut work, cols);
        let (angle, scale) = cache
            .direction(&base, opened, !changes.is_empty(), &mut work, 0)
            .ok_or_else(|| failed("the DC outage update is nearly singular"))?;
        let mut flow = base;
        for (e, p) in flow.iter_mut().enumerate() {
            *p = if removed[e] {
                0.
            } else {
                *p + scale * cache.change(angle, e)
            };
            if !p.is_finite() {
                return Err(failed(format!("nonfinite post-outage power at column {e}")));
            }
        }
        Ok(flow)
    }
}

pub(crate) struct Workspace {
    pub(super) rhs: Mat<f64>,
    refine: Mat<f64>,
    z: Vec<f64>,
    mem: MemBuffer,
}

impl Workspace {
    pub(super) fn block(&self) -> usize {
        self.rhs.ncols()
    }
}

impl FactorCache {
    pub(super) fn fits_update(&self, cols: usize) -> bool {
        cols <= BLOCK_VALUES / self.n.max(cols)
    }

    pub(crate) fn workspace(&self, block: usize) -> Workspace {
        let block = block
            .max(1)
            .min(self.m + 1)
            .min((BLOCK_VALUES / self.n).max(1));
        Workspace {
            rhs: Mat::zeros(self.n, block),
            refine: Mat::zeros(self.n, 1),
            z: Vec::new(),
            mem: MemBuffer::new(self.factor.solve_scratch(block)),
        }
    }

    pub(super) fn solve_block(&self, work: &mut Workspace, cols: usize) {
        debug_assert!(cols <= work.block());
        if cols > 0 {
            self.factor
                .solve_in_place(work.rhs.as_mut().subcols_mut(0, cols), &mut work.mem);
        }
    }

    pub(super) fn set_rhs(&self, buf: &mut Mat<f64>, col: usize, k: usize) {
        let x = column_mut(buf, col);
        x.fill(0.);
        for (index, delta) in [(self.pfrom[k], 1.), (self.pto[k], -1.)] {
            if index != self.pref {
                x[index as usize] += delta;
            }
        }
    }

    pub(super) fn set_injection_rhs(&self, buf: &mut Mat<f64>, col: usize, changes: &[(u32, f64)]) {
        let x = column_mut(buf, col);
        x.fill(0.);
        for &(bus, delta) in changes {
            let at = self.pbus[bus as usize];
            if at != self.pref {
                x[at as usize] += delta;
            }
        }
    }

    pub(super) fn set_case_rhs(
        &self,
        buf: &mut Mat<f64>,
        col: usize,
        opened: &[u32],
        changes: &[(u32, f64)],
    ) {
        for (i, &k) in opened.iter().enumerate() {
            self.set_rhs(buf, col + i, k as usize);
        }
        if !changes.is_empty() {
            self.set_injection_rhs(buf, col + opened.len(), changes);
        }
    }

    #[inline]
    pub(super) fn change(&self, x: &[f64], e: usize) -> f64 {
        self.w[e] * (x[self.pfrom[e] as usize] - x[self.pto[e] as usize])
    }

    fn refine_if_needed(&self, work: &mut Workspace, col: usize, k: usize) {
        let x = column(&work.rhs, col);
        let den = 1. - self.change(x, k);
        if !den.is_finite() || den.abs() >= REFINE_DEN {
            return;
        }
        self.set_rhs(&mut work.refine, 0, k);
        let residual = column_mut(&mut work.refine, 0);
        for &(f, t, w) in &self.edges {
            let (i, j) = (self.pbus[f] as usize, self.pbus[t] as usize);
            let p = w * (x[i] - x[j]);
            residual[i] -= p;
            residual[j] += p;
        }
        residual[self.pref as usize] = 0.;
        self.factor
            .solve_in_place(work.refine.as_mut(), &mut work.mem);
        for (v, &d) in column_mut(&mut work.rhs, col)
            .iter_mut()
            .zip(column(&work.refine, 0))
        {
            *v += d;
        }
    }

    // For each removed edge, solve one unit transfer. The unknown edge
    // transfers y cancel those flows in the intact network. Their small
    // system is (I - H) y = base + H_injection, where H measures the
    // flow on each removed edge from every solved transfer.
    pub(super) fn direction<'w>(
        &self,
        base: &[f64],
        opened: &[u32],
        has_injection: bool,
        work: &'w mut Workspace,
        col: usize,
    ) -> Option<(&'w [f64], f64)> {
        for (j, &k) in opened.iter().enumerate() {
            self.refine_if_needed(work, col + j, k as usize);
        }
        let n = opened.len();
        let injection = has_injection.then(|| column(&work.rhs, col + n));
        if n == 0 {
            if let Some(x) = injection {
                return x.iter().all(|p| p.is_finite()).then_some((x, 1.));
            }
            work.z.clear();
            work.z.resize(self.n, 0.);
            return Some((&work.z, 0.));
        }
        if n == 1 && !has_injection {
            let k = opened[0] as usize;
            let x = column(&work.rhs, col);
            let den = 1. - self.change(x, k);
            if !den.is_finite() || den.abs() < SINGULAR_TOL {
                return None;
            }
            let scale = base[k] / den;
            return scale.is_finite().then_some((x, scale));
        }
        let m = Mat::from_fn(n, n, |i, j| {
            f64::from(i == j) - self.change(column(&work.rhs, col + j), opened[i] as usize)
        });
        let mut y = Mat::from_fn(n, 1, |i, _| {
            let k = opened[i] as usize;
            base[k] + injection.map_or(0., |x| self.change(x, k))
        });
        if !(0..n).all(|i| column(&m, i).iter().all(|v| v.is_finite())) {
            return None;
        }
        let lu = m.partial_piv_lu();
        if (0..n).any(|i| {
            let pivot = lu.U()[(i, i)];
            !pivot.is_finite() || pivot.abs() < SINGULAR_TOL
        }) {
            return None;
        }
        lu.solve_in_place(y.as_mut());
        work.z.clear();
        work.z.resize(self.n, 0.);
        if let Some(x) = injection {
            work.z.copy_from_slice(x);
        }
        for (j, &scale) in column(&y, 0).iter().enumerate() {
            for (z, &x) in work.z.iter_mut().zip(column(&work.rhs, col + j)) {
                *z += scale * x;
            }
        }
        work.z
            .iter()
            .all(|z| z.is_finite())
            .then_some((&work.z, 1.))
    }
}

// Independent check for a simultaneous opening. Keep the original row
// axes while removing every bus disconnected from the reference. Missing
// entries are reserved for open or disconnected branches in internal reports.
pub(crate) fn brute_force_case_flows(
    net: &DcModel,
    injection: &[f64],
    opened: &[u32],
    changes: &[(u32, f64)],
) -> Result<Vec<f64>> {
    brute_force_after_trips(net, injection, opened, changes, &[])
}

pub(crate) fn brute_force_after_trips(
    net: &DcModel,
    injection: &[f64],
    opened: &[u32],
    changes: &[(u32, f64)],
    tripped: &[u32],
) -> Result<Vec<f64>> {
    if injection.len() != net.n {
        return Err(invalid("incorrect DC injection count"));
    }
    let mut post = net.clone();
    for &k in opened {
        let s = post
            .sw
            .get_mut(k as usize)
            .ok_or_else(|| invalid(format!("unknown branch index {k}")))?;
        *s = 0.;
    }
    let mut p = injection.to_vec();
    for &(bus, delta) in changes {
        let entry = p
            .get_mut(bus as usize)
            .ok_or_else(|| invalid(format!("unknown bus index {bus}")))?;
        *entry += delta;
        if !entry.is_finite() {
            return Err(invalid("nonfinite change to bus injections"));
        }
    }
    let labels = components(post.n, &post.br_from, &post.br_to, &dc_closed(&post));
    let main = labels[post.ref_bus];
    for j in net.cut_terminals(|b| labels[b] != main) {
        let bus = net.gen_bus[j as usize];
        if labels[bus] == main && !tripped.contains(&j) {
            p[bus] -= net.gen_pg[j as usize];
        }
    }
    for (i, &label) in labels.iter().enumerate() {
        if label != main {
            post.live[i] = false;
            post.shunt_conductance[i] = 0.;
            p[i] = 0.;
        }
    }
    for (e, s) in post.sw.iter_mut().enumerate() {
        if !post.live[post.br_from[e]] || !post.live[post.br_to[e]] {
            *s = 0.;
        }
    }
    let mut f = dc_pf(&post, &p)?.f;
    for (e, v) in f.iter_mut().enumerate() {
        if !post.live[post.br_from[e]] || !post.live[post.br_to[e]] {
            *v = f64::NAN;
        }
    }
    for &k in opened {
        f[k as usize] = f64::NAN;
    }
    Ok(f)
}
