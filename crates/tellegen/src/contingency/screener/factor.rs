//! Reuse the sparse ordering and scratch layouts for many right-hand sides.

use faer::dyn_stack::{MemBuffer, MemStack, StackReq};
use faer::linalg::solvers::Solve;
use faer::sparse::linalg::cholesky::{
    factorize_symbolic_cholesky, simplicial, supernodal, CholeskySymbolicParams, SymbolicCholesky,
    SymbolicCholeskyRaw, SymmetricOrdering,
};
use faer::sparse::linalg::solvers::Lu;
use faer::sparse::{SparseColMat, Triplet};
use faer::{Conj, Mat, MatMut, Par, Side};
use serde::{Deserialize, Serialize};

const BACKWARD_TOL: f64 = 1e-8;
const FORWARD_TOL: f64 = 1e-4;

/// Nonzero and storage counts for the selected grounded factor.
/// For LU, factor storage and fill are unavailable and reported as zero.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[non_exhaustive]
pub struct FactorStats {
    pub kind: FactorKind,
    /// Symmetric AMD or column AMD for the pivoted LU fallback.
    pub ordering: &'static str,
    pub supernodal: bool,
    /// Structural entries in the lower triangle including the diagonal.
    pub operator_nnz: usize,
    /// Numeric storage slots including supernode padding.
    pub factor_nnz: usize,
    /// Factor storage divided by the operator count.
    pub fill: f64,
}

fn symmetric_factor(
    mat: faer::sparse::SparseColMatRef<'_, usize, f64>,
    definite: bool,
) -> Result<Factor, String> {
    let params = CholeskySymbolicParams::default();
    let symbolic =
        factorize_symbolic_cholesky(mat.symbolic(), Side::Lower, SymmetricOrdering::Amd, params)
            .map_err(|e| format!("symbolic factorization failed: {e:?}"))?;
    let mut values = Vec::new();
    values
        .try_reserve_exact(symbolic.len_val())
        .map_err(|e| e.to_string())?;
    values.resize(symbolic.len_val(), 0.0);
    let req = if definite {
        symbolic.factorize_numeric_llt_scratch::<f64>(Par::Seq, Default::default())
    } else {
        symbolic.factorize_numeric_ldlt_scratch::<f64>(Par::Seq, Default::default())
    };
    let mut mem = MemBuffer::try_new(req)
        .map_err(|e| format!("factorization workspace allocation failed: {e:?}"))?;
    if definite {
        symbolic
            .factorize_numeric_llt::<f64>(
                &mut values,
                mat,
                Side::Lower,
                Default::default(),
                Par::Seq,
                MemStack::new(&mut mem),
                Default::default(),
            )
            .map_err(|e| format!("numeric Cholesky failed: {e:?}"))?;
    } else {
        symbolic
            .factorize_numeric_ldlt::<f64>(
                &mut values,
                mat,
                Side::Lower,
                Default::default(),
                Par::Seq,
                MemStack::new(&mut mem),
                Default::default(),
            )
            .map_err(|e| format!("numeric LDL' failed: {e:?}"))?;
    }
    Ok(Factor::Symmetric {
        symbolic: Box::new(symbolic),
        values,
        definite,
    })
}

/// Numerical path accepted after checking the grounded equations.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum FactorKind {
    /// Positive definite symmetric factor.
    Cholesky,

    /// Symmetric factor permitting negative pivots.
    Ldlt,

    /// General factor with row pivoting.
    Lu,
}

pub(super) enum Factor {
    Symmetric {
        symbolic: Box<SymbolicCholesky<usize>>,
        values: Vec<f64>,
        definite: bool,
    },

    Lu(Box<Lu<usize, f64>>),
}

impl Factor {
    // The caller permutes symmetric right-hand sides once. Solving
    // directly in that order also avoids a scatter for each outage.
    pub(super) fn solve_in_place(&self, rhs: MatMut<'_, f64>, mem: &mut MemBuffer) {
        let stack = MemStack::new(mem);
        match self {
            Factor::Symmetric {
                symbolic,
                values,
                definite,
            } => {
                match symbolic.raw() {
                    SymbolicCholeskyRaw::Simplicial(inner) => {
                        if *definite {
                            simplicial::SimplicialLltRef::new(inner, values)
                                .solve_in_place_with_conj(Conj::No, rhs, Par::Seq, stack)
                        } else {
                            simplicial::SimplicialLdltRef::new(inner, values)
                                .solve_in_place_with_conj(Conj::No, rhs, Par::Seq, stack)
                        }
                    }
                    SymbolicCholeskyRaw::Supernodal(inner) => {
                        if *definite {
                            supernodal::SupernodalLltRef::new(inner, values)
                                .solve_in_place_with_conj(Conj::No, rhs, Par::Seq, stack)
                        } else {
                            supernodal::SupernodalLdltRef::new(inner, values)
                                .solve_in_place_with_conj(Conj::No, rhs, Par::Seq, stack)
                        }
                    }
                }
            }

            Factor::Lu(f) => f.solve_in_place(rhs),
        }
    }

    pub(super) fn bus_order(&self, n: usize) -> Vec<u32> {
        match self {
            Factor::Symmetric { symbolic, .. } => match symbolic.perm() {
                Some(perm) => perm.arrays().1.iter().map(|&i| i as u32).collect(),
                None => (0..n as u32).collect(),
            },
            Factor::Lu(_) => (0..n as u32).collect(),
        }
    }

    pub(super) fn solve_scratch(&self, cols: usize) -> StackReq {
        match self {
            Factor::Symmetric { symbolic, .. } => match symbolic.raw() {
                SymbolicCholeskyRaw::Simplicial(inner) => inner.solve_in_place_scratch::<f64>(cols),
                SymbolicCholeskyRaw::Supernodal(inner) => {
                    inner.solve_in_place_scratch::<f64>(cols, Par::Seq)
                }
            },

            Factor::Lu(_) => StackReq::EMPTY,
        }
    }

    pub(super) fn kind(&self) -> FactorKind {
        match self {
            Factor::Symmetric { definite: true, .. } => FactorKind::Cholesky,
            Factor::Symmetric {
                definite: false, ..
            } => FactorKind::Ldlt,
            Factor::Lu(_) => FactorKind::Lu,
        }
    }

    fn nnz(&self) -> usize {
        match self {
            Factor::Symmetric { values, .. } => values.len(),
            Factor::Lu(_) => 0,
        }
    }

    fn supernodal(&self) -> bool {
        match self {
            Factor::Symmetric { symbolic, .. } => {
                matches!(symbolic.raw(), SymbolicCholeskyRaw::Supernodal(_))
            }
            Factor::Lu(_) => false,
        }
    }
}

pub(crate) fn column(buf: &Mat<f64>, col: usize) -> &[f64] {
    buf.as_ref()
        .col(col)
        .try_as_col_major()
        .expect("Mat columns are contiguous")
        .as_slice()
}

pub(crate) fn column_mut(buf: &mut Mat<f64>, col: usize) -> &mut [f64] {
    buf.as_mut()
        .col_mut(col)
        .try_as_col_major_mut()
        .expect("Mat columns are contiguous")
        .as_slice_mut()
}

impl Factor {
    pub(super) fn stats(&self, lower_nnz: usize) -> FactorStats {
        let factor_nnz = self.nnz();
        FactorStats {
            kind: self.kind(),
            ordering: if matches!(self, Self::Lu(_)) {
                "colamd"
            } else {
                "amd"
            },
            supernodal: self.supernodal(),
            operator_nnz: lower_nnz,
            factor_nnz,
            fill: factor_nnz as f64 / lower_nnz as f64,
        }
    }
}

pub(super) fn factorize(
    n: usize,
    triplets: &[(usize, usize, f64)],
) -> super::Result<(Factor, usize)> {
    let entries: Vec<_> = triplets
        .iter()
        .map(|&(r, c, v)| Triplet::new(r, c, v))
        .collect();
    let matrix = SparseColMat::<usize, f64>::try_new_from_triplets(n, n, &entries)
        .map_err(|err| super::failed(format!("sparse DC assembly failed. {err:?}")))?;
    let mat = matrix.as_ref();
    let lower_nnz = mat.triplet_iter().filter(|t| t.row >= t.col).count();
    if mat.triplet_iter().any(|t| !t.val.is_finite()) {
        return Err(super::failed("nonfinite grounded DC matrix"));
    }
    let checked = |f: Factor| trusted(&f, n, triplets).then_some(f);
    let selected = symmetric_factor(mat, true)
        .ok()
        .and_then(checked)
        .or_else(|| symmetric_factor(mat, false).ok().and_then(checked))
        .or_else(|| {
            mat.sp_lu()
                .ok()
                .map(|lu| Factor::Lu(Box::new(lu)))
                .and_then(checked)
        })
        .ok_or_else(|| {
            super::failed("the grounded DC matrix is singular or too ill-conditioned to solve")
        })?;
    Ok((selected, lower_nnz))
}

// Probe two independent right-hand sides. A nearly singular factor can
// satisfy its equations and still lose the angle differences that drive
// the flows. Recover a known angle vector as well as checking a residual.
fn trusted(factor: &Factor, n: usize, triplets: &[(usize, usize, f64)]) -> bool {
    let order = factor.bus_order(n);
    let mut x = Mat::<f64>::zeros(n, 2);
    let known = |i: usize| ((i as f64 + 1.) * 0.731).sin();
    let rhs = |i: usize| 1. + (i % 7) as f64;
    for i in 0..n {
        x[(order[i] as usize, 0)] = rhs(i);
    }
    for &(r, c, v) in triplets {
        x[(order[r] as usize, 1)] += v * known(c);
    }
    let Ok(mut mem) = MemBuffer::try_new(factor.solve_scratch(2)) else {
        return false;
    };
    factor.solve_in_place(x.as_mut(), &mut mem);
    let mut draw = vec![0.; n];
    let mut scale = vec![0.; n];
    for &(r, c, v) in triplets {
        let term = v * x[(order[c] as usize, 0)];
        draw[r] += term;
        scale[r] += term.abs();
    }
    (0..n).all(|i| {
        let forward = (x[(order[i] as usize, 1)] - known(i)).abs();
        let backward = (draw[i] - rhs(i)).abs() / (scale[i] + rhs(i).abs());
        scale[i].is_finite() && forward < FORWARD_TOL && backward < BACKWARD_TOL
    })
}

#[cfg(test)]
mod tests;
