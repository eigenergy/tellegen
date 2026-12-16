//! Reuse a factored base Jacobian for small changes in network state.
//! Reject an unusable update so a fresh factorization can take over.

#[cfg(test)]
use faer::dyn_stack::StackReq;
use faer::dyn_stack::{MemBuffer, MemStack};
use faer::perm::PermRef;
use faer::sparse::linalg::lu::simplicial::SimplicialLu;
#[cfg(test)]
use faer::sparse::linalg::lu::simplicial::{
    factorize_simplicial_numeric_lu, factorize_simplicial_numeric_lu_scratch,
    solve_in_place_scratch,
};
#[cfg(test)]
use faer::sparse::SparseColMatRef;
use faer::{Conj, Mat, Par};

use crate::contingency::ac::model::{AcModel, C};
use crate::contingency::ac::newton::{injections, jacobian_at, AcState};
use crate::contingency::ac::system::AcSystem;
use crate::contingency::screener::{column, column_mut};

pub(crate) const MAX_RANK: usize = 64;

pub(crate) struct BaseFactor {
    lu: SimplicialLu<usize, f64>,
    row_perm: Vec<usize>,
    row_perm_inv: Vec<usize>,
    values: Vec<f64>,
    pub va: Vec<f64>,
    pub vm: Vec<f64>,
}

impl BaseFactor {
    #[cfg(test)]
    pub fn new(sys: &AcSystem, model: &AcModel, base: &AcState) -> Option<BaseFactor> {
        let dim = 2 * sys.n;
        let mut s = vec![(0.0, 0.0); sys.n];
        injections(sys, base, &base.va, &base.vm, &mut s);
        let mut values = vec![0.0; sys.symbolic.row_idx().len()];
        jacobian_at(sys, model, base, &base.va, &base.vm, &s, &mut values);
        let mut lu = SimplicialLu::new();
        let mut row_perm = vec![0; dim];
        let mut row_perm_inv = vec![0; dim];
        let mut mem = MemBuffer::new(factorize_simplicial_numeric_lu_scratch::<usize, f64>(
            dim, dim,
        ));
        let order = PermRef::new_checked(&sys.order, &sys.order_inv, dim);
        factorize_simplicial_numeric_lu(
            &mut row_perm,
            &mut row_perm_inv,
            &mut lu,
            SparseColMatRef::new(sys.symbolic.as_ref(), &values),
            order,
            MemStack::new(&mut mem),
        )
        .ok()?;
        Some(BaseFactor {
            lu,
            row_perm,
            row_perm_inv,
            values,
            va: base.va.clone(),
            vm: base.vm.clone(),
        })
    }

    fn solve_cols(&self, sys: &AcSystem, rhs: faer::MatMut<'_, f64>, mem: &mut MemBuffer) {
        let dim = 2 * sys.n;
        let rows = PermRef::new_checked(&self.row_perm, &self.row_perm_inv, dim);
        let order = PermRef::new_checked(&sys.order, &sys.order_inv, dim);
        self.lu
            .solve_in_place_with_conj(rows, order, Conj::No, rhs, Par::Seq, MemStack::new(mem));
    }

    fn solve(&self, sys: &AcSystem, rhs: &mut Mat<f64>, mem: &mut MemBuffer) {
        let dim = 2 * sys.n;
        let rows = PermRef::new_checked(&self.row_perm, &self.row_perm_inv, dim);
        let order = PermRef::new_checked(&sys.order, &sys.order_inv, dim);
        self.lu.solve_in_place_with_conj(
            rows,
            order,
            Conj::No,
            rhs.as_mut(),
            Par::Seq,
            MemStack::new(mem),
        );
    }
}

pub(crate) struct Chord {
    values: Vec<f64>,
    s0: Vec<C>,
    rows: Vec<usize>,
    row_at: Vec<u32>,
    d: Vec<(u32, u32, f64)>,
    z: Mat<f64>,
    cap: Vec<f64>,
    piv: Vec<usize>,
    y: Mat<f64>,
    w: Vec<f64>,
    mem: MemBuffer,
    pub ready: bool,
    pub carry: bool,
    history: Vec<Vec<f64>>,
    norms: Vec<f64>,
}

impl Chord {
    #[cfg(test)]
    pub fn new(sys: &AcSystem) -> Chord {
        let dim = 2 * sys.n;
        Chord {
            values: vec![0.0; sys.symbolic.row_idx().len()],
            s0: vec![(0.0, 0.0); sys.n],
            rows: Vec::new(),
            row_at: vec![u32::MAX; dim],
            d: Vec::new(),
            z: Mat::zeros(dim, 0),
            cap: Vec::new(),
            piv: Vec::new(),
            y: Mat::zeros(dim, 1),
            w: Vec::new(),
            mem: MemBuffer::new(StackReq::any_of(&[solve_in_place_scratch::<usize, f64>(
                dim,
                MAX_RANK,
                Par::Seq,
            )])),
            ready: false,
            carry: false,
            history: Vec::new(),
            norms: Vec::new(),
        }
    }

    pub fn setup(
        &mut self,
        sys: &AcSystem,
        model: &AcModel,
        base: &BaseFactor,
        state: &AcState,
    ) -> bool {
        self.ready = false;
        self.forget();
        injections(sys, state, &base.va, &base.vm, &mut self.s0);
        jacobian_at(
            sys,
            model,
            state,
            &base.va,
            &base.vm,
            &self.s0,
            &mut self.values,
        );

        if !self.carry {
            for &r in &self.rows {
                self.row_at[r] = u32::MAX;
            }
            self.rows.clear();
        }
        let kept = self.rows.len();
        self.d.clear();
        let col_ptr = sys.symbolic.col_ptr();
        let row_idx = sys.symbolic.row_idx();
        for c in 0..2 * sys.n {
            let span = col_ptr[c]..col_ptr[c + 1];
            for (p, &r) in span.clone().zip(&row_idx[span]) {
                let delta = self.values[p] - base.values[p];
                if delta == 0.0 {
                    continue;
                }
                if self.row_at[r] == u32::MAX {
                    if self.rows.len() == MAX_RANK {
                        return false;
                    }
                    self.row_at[r] = self.rows.len() as u32;
                    self.rows.push(r);
                }
                self.d.push((self.row_at[r], c as u32, delta));
            }
        }
        let k = self.rows.len();
        self.carry = true;
        if k == 0 {
            self.ready = true;
            return true;
        }

        if self.z.ncols() != MAX_RANK {
            self.z = Mat::zeros(2 * sys.n, MAX_RANK);
        }
        if k > kept {
            let mut fresh = self.z.as_mut().subcols_mut(kept, k - kept);
            fresh.fill(0.0);
            for (j, &r) in self.rows[kept..].iter().enumerate() {
                fresh[(r, j)] = 1.0;
            }
            base.solve_cols(sys, fresh, &mut self.mem);
        }

        self.cap.clear();
        self.cap.resize(k * k, 0.0);
        for i in 0..k {
            self.cap[i * k + i] = 1.0;
        }
        for &(i, c, v) in &self.d {
            let i = i as usize;
            for j in 0..k {
                self.cap[i * k + j] += v * self.z[(c as usize, j)];
            }
        }
        self.piv.resize(k, 0);
        if !dense_lu(&mut self.cap, k, &mut self.piv) {
            return false;
        }
        self.w.resize(k, 0.0);
        self.ready = true;
        true
    }

    pub fn step(
        &mut self,
        sys: &AcSystem,
        base: &BaseFactor,
        f: &[f64],
        step: &mut Mat<f64>,
    ) -> bool {
        for (y, f) in column_mut(&mut self.y, 0).iter_mut().zip(f) {
            *y = -f;
        }
        base.solve(sys, &mut self.y, &mut self.mem);
        let k = self.rows.len();
        let y = column(&self.y, 0);
        let out = column_mut(step, 0);
        out.copy_from_slice(y);
        if k > 0 {
            self.w.fill(0.0);
            for &(i, c, v) in &self.d {
                self.w[i as usize] += v * y[c as usize];
            }
            dense_solve(&self.cap, k, &self.piv, &mut self.w);
            for (j, &w) in self.w.iter().enumerate() {
                let z = column(&self.z, j);
                for (value, &zr) in out.iter_mut().zip(z) {
                    *value -= w * zr;
                }
            }
        }
        out.iter().all(|v| v.is_finite())
    }
}

impl Chord {
    pub fn broyden(&mut self, step: &mut Mat<f64>, tail: &mut [f64]) -> bool {
        let n = self.history.len();
        if n == 0 {
            return true;
        }
        let z = column_mut(step, 0);
        for j in 0..n - 1 {
            let coef = dot_with(&self.history[j], z, tail) / self.norms[j];
            let next = &self.history[j + 1];
            for (zr, &sr) in z.iter_mut().zip(next) {
                *zr += coef * sr;
            }
            for (t, &sr) in tail.iter_mut().zip(&next[z.len()..]) {
                *t += coef * sr;
            }
        }
        let den = 1.0 - dot_with(&self.history[n - 1], z, tail) / self.norms[n - 1];
        if !den.is_finite() || den.abs() < 1e-8 {
            self.forget();
            return false;
        }
        for zr in z.iter_mut().chain(tail.iter_mut()) {
            *zr /= den;
        }
        true
    }

    pub fn remember(&mut self, step: &[f64], tail: &[f64]) {
        let norm = if tail.is_empty() {
            dot(step, step)
        } else {
            dot(step, step) + dot(tail, tail)
        };
        if !(norm > 0.0 && norm.is_finite()) {
            self.forget();
            return;
        }
        let at = self.norms.len();
        let len = step.len() + tail.len();
        if at < self.history.len() && self.history[at].len() == len {
            self.history[at][..step.len()].copy_from_slice(step);
            self.history[at][step.len()..].copy_from_slice(tail);
        } else {
            self.history.truncate(at);
            let mut stored = Vec::with_capacity(len);
            stored.extend_from_slice(step);
            stored.extend_from_slice(tail);
            self.history.push(stored);
        }
        self.norms.push(norm);
        self.history.truncate(self.norms.len());
    }

    pub fn forget(&mut self) {
        self.norms.clear();
        self.history.clear();
    }
}

fn dot_with(s: &[f64], z: &[f64], tail: &[f64]) -> f64 {
    let voltages = dot(s, z);
    if tail.is_empty() {
        voltages
    } else {
        voltages + dot(&s[z.len()..], tail)
    }
}

fn dot(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

fn dense_lu(a: &mut [f64], n: usize, piv: &mut [usize]) -> bool {
    for c in 0..n {
        let p = (c..n)
            .max_by(|&i, &j| {
                a[i * n + c]
                    .abs()
                    .partial_cmp(&a[j * n + c].abs())
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .unwrap_or(c);
        piv[c] = p;
        if !a[p * n + c].is_finite() || a[p * n + c] == 0.0 {
            return false;
        }
        if p != c {
            for j in 0..n {
                a.swap(c * n + j, p * n + j);
            }
        }
        let pivot = a[c * n + c];
        for i in c + 1..n {
            let l = a[i * n + c] / pivot;
            a[i * n + c] = l;
            for j in c + 1..n {
                a[i * n + j] -= l * a[c * n + j];
            }
        }
    }
    true
}

fn dense_solve(lu: &[f64], n: usize, piv: &[usize], b: &mut [f64]) {
    for (c, &p) in piv.iter().enumerate().take(n) {
        b.swap(c, p);
    }
    for i in 0..n {
        for j in 0..i {
            b[i] -= lu[i * n + j] * b[j];
        }
    }
    for i in (0..n).rev() {
        for j in i + 1..n {
            b[i] -= lu[i * n + j] * b[j];
        }
        b[i] /= lu[i * n + i];
    }
}
