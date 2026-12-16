//! The symbolic Y-bus and polar Jacobian of a prepared island.
//! Each row of the admittance matrix owns four scatter slots in the
//! Jacobian. Extra slots hold the voltage constraints at remote buses.

use faer::dyn_stack::{MemBuffer, MemStack};
use faer::sparse::linalg::amd;
use faer::sparse::SymbolicSparseColMat;

use crate::contingency::ac::model::{AcModel, BusRole};
use crate::contingency::assembly::failed;
use crate::contingency::error::{invalid, Result};

#[derive(Clone, Debug)]
pub(crate) struct YbusPattern {
    pub row_ptr: Vec<u32>,
    pub col: Vec<u32>,
    pub diag: Vec<u32>,
    pub branch: Vec<[u32; 4]>,
    #[cfg(test)]
    pub parallel: Vec<bool>,
}

#[cfg(test)]
impl YbusPattern {
    pub fn alone(&self, e: usize, i: usize) -> bool {
        (i == 1 || i == 2) && !self.parallel[e]
    }
}

pub(crate) struct AcSystem {
    pub n: usize,
    pub ybus: YbusPattern,
    pub jac: Vec<[u32; 4]>,
    pub remote: Vec<(u32, u32, u32)>,
    pub symbolic: SymbolicSparseColMat<usize>,
    pub order: Vec<usize>,
    pub order_inv: Vec<usize>,
    pub w: Vec<f64>,
}

impl AcSystem {
    pub fn voltage_slot(&self, k: usize, r: usize) -> u32 {
        if k == r {
            let d = self.ybus.diag[k] as usize;
            return self.jac[d][3];
        }
        let at = self
            .remote
            .binary_search_by(|&(a, b, _)| (a as usize, b as usize).cmp(&(k, r)))
            .expect("every remote voltage pair is in the pattern");
        self.remote[at].2
    }

    pub fn new(model: &AcModel, remote_pairs: &[(u32, u32)]) -> Result<AcSystem> {
        model.check_switches()?;
        let n = model.dc.n;
        let m = model.dc.m;
        let (from, to) = (&model.dc.br_from, &model.dc.br_to);

        if n > (u32::MAX as usize) / 2 || m > u32::MAX as usize {
            return Err(invalid("AC study exceeds the sparse index range"));
        }
        let mut entries: Vec<(u32, u32)> = (0..n as u32).map(|k| (k, k)).collect();
        for e in 0..m {
            let (f, t) = (from[e] as u32, to[e] as u32);
            entries.push((f, t));
            entries.push((t, f));
        }
        entries.sort_unstable();
        entries.dedup();
        if entries.len() > (u32::MAX as usize) / 4 {
            return Err(invalid("AC Jacobian exceeds the sparse index range"));
        }
        let mut row_ptr = vec![0u32; n + 1];
        for &(k, _) in &entries {
            row_ptr[k as usize + 1] += 1;
        }
        for k in 0..n {
            row_ptr[k + 1] += row_ptr[k];
        }
        let col: Vec<u32> = entries.iter().map(|&(_, c)| c).collect();
        let find = |k: usize, c: usize| -> u32 {
            let lo = row_ptr[k] as usize;
            let hi = row_ptr[k + 1] as usize;
            let at = col[lo..hi]
                .binary_search(&(c as u32))
                .expect("admittance entry present");
            (lo + at) as u32
        };
        let diag: Vec<u32> = (0..n).map(|k| find(k, k)).collect();
        let branch: Vec<[u32; 4]> = (0..m)
            .map(|e| {
                let (f, t) = (from[e], to[e]);
                [find(f, f), find(f, t), find(t, f), find(t, t)]
            })
            .collect();
        #[cfg(test)]
        let mut per_slot = vec![0u32; col.len()];

        #[cfg(test)]
        for slots in &branch {
            per_slot[slots[1] as usize] += 1;
            per_slot[slots[2] as usize] += 1;
        }
        #[cfg(test)]
        let parallel: Vec<bool> = branch.iter().map(|s| per_slot[s[1] as usize] > 1).collect();
        let ybus = YbusPattern {
            row_ptr,
            col,
            diag,
            branch,
            #[cfg(test)]
            parallel,
        };

        let mut remote_pairs: Vec<(u32, u32)> = remote_pairs.to_vec();
        for (k, role) in model.buses.role.iter().enumerate() {
            if let BusRole::Pv { bus, .. } = *role {
                if bus as usize != k {
                    remote_pairs.push((k as u32, bus));
                }
            }
        }

        for (j, &(target, _)) in model.gens.target.iter().enumerate() {
            if model.gens.lead[j] != u32::MAX && target != u32::MAX {
                remote_pairs.push((model.gens.bus[j] as u32, target));
            }
        }

        for shunt in model.switched_shunts.iter().filter(|s| s.continuous) {
            remote_pairs.push((shunt.bus, shunt.control_bus));
        }
        remote_pairs.sort_unstable();
        remote_pairs.dedup();

        if remote_pairs
            .iter()
            .any(|&(i, j)| i as usize >= n || j as usize >= n)
        {
            return Err(invalid("a voltage control names a missing bus"));
        }
        remote_pairs.retain(|&(k, r)| k != r);
        let nnz = (4 * ybus.col.len())
            .checked_add(remote_pairs.len())
            .filter(|&nnz| nnz <= u32::MAX as usize)
            .ok_or_else(|| invalid("AC Jacobian exceeds the sparse index range"))?;
        let mut cells: Vec<(u32, u32)> = Vec::with_capacity(nnz);
        for k in 0..n {
            for p in ybus.row_ptr[k] as usize..ybus.row_ptr[k + 1] as usize {
                let c = ybus.col[p];
                let (r0, c0) = (2 * k as u32, 2 * c);
                cells.extend_from_slice(&[(r0, c0), (r0 + 1, c0), (r0, c0 + 1), (r0 + 1, c0 + 1)]);
            }
        }
        for &(k, r) in &remote_pairs {
            cells.push((2 * k + 1, 2 * r + 1));
        }

        let mut order: Vec<(u32, u32)> = cells.iter().map(|&(r, c)| (c, r)).collect();
        order.sort_unstable();
        order.dedup();
        let dim = 2 * n;
        let mut col_ptr = vec![0usize; dim + 1];
        for &(c, _) in &order {
            col_ptr[c as usize + 1] += 1;
        }
        for c in 0..dim {
            col_ptr[c + 1] += col_ptr[c];
        }
        let row_idx: Vec<usize> = order.iter().map(|&(_, r)| r as usize).collect();
        let locate = |r: u32, c: u32| -> u32 {
            let lo = col_ptr[c as usize];
            let hi = col_ptr[c as usize + 1];
            let at = row_idx[lo..hi]
                .binary_search(&(r as usize))
                .expect("Jacobian entry present");
            (lo + at) as u32
        };
        let mut jac = Vec::with_capacity(ybus.col.len());
        for k in 0..n {
            for p in ybus.row_ptr[k] as usize..ybus.row_ptr[k + 1] as usize {
                let c = ybus.col[p];
                let (r0, c0) = (2 * k as u32, 2 * c);
                jac.push([
                    locate(r0, c0),
                    locate(r0 + 1, c0),
                    locate(r0, c0 + 1),
                    locate(r0 + 1, c0 + 1),
                ]);
            }
        }
        let remote: Vec<(u32, u32, u32)> = remote_pairs
            .iter()
            .map(|&(k, r)| (k, r, locate(2 * k + 1, 2 * r + 1)))
            .collect();
        let symbolic = SymbolicSparseColMat::new_checked(dim, dim, col_ptr, None, row_idx);
        let (order, order_inv) = block_order(&ybus, n)?;

        let mut sys = AcSystem {
            n,
            ybus,
            jac,
            remote,
            symbolic,
            order,
            order_inv,
            w: vec![1.0; n],
        };
        let (g, b) = base_admittance(&sys, model);
        for k in 0..n {
            let d = sys.ybus.diag[k] as usize;
            sys.w[k] = 1e3 * g[d].hypot(b[d]).max(1.0);
        }
        Ok(sys)
    }
}

fn block_order(ybus: &YbusPattern, n: usize) -> Result<(Vec<usize>, Vec<usize>)> {
    let col_ptr: Vec<usize> = ybus.row_ptr.iter().map(|&p| p as usize).collect();
    let row_idx: Vec<usize> = ybus.col.iter().map(|&c| c as usize).collect();
    let nnz = row_idx.len();
    let graph = SymbolicSparseColMat::new_checked(n, n, col_ptr, None, row_idx);
    let mut perm = vec![0usize; n];
    let mut perm_inv = vec![0usize; n];
    let mut mem = MemBuffer::try_new(amd::order_scratch::<usize>(n, nnz))
        .map_err(|e| failed(format!("ordering workspace allocation failed: {e:?}")))?;
    amd::order(
        &mut perm,
        &mut perm_inv,
        graph.as_ref(),
        amd::Control::default(),
        MemStack::new(&mut mem),
    )
    .map_err(|e| failed(format!("ordering the AC Jacobian failed: {e:?}")))?;
    let order: Vec<usize> = perm.iter().flat_map(|&b| [2 * b, 2 * b + 1]).collect();
    let mut order_inv = vec![0usize; 2 * n];
    for (i, &c) in order.iter().enumerate() {
        order_inv[c] = i;
    }
    Ok((order, order_inv))
}

pub(crate) fn base_admittance(sys: &AcSystem, model: &AcModel) -> (Vec<f64>, Vec<f64>) {
    let br = &model.branches;
    let (gs, bs) = (&model.buses.gs, &model.buses.bs);
    admittance(
        sys,
        model,
        &model.initial_closed,
        &br.tap,
        &br.shift,
        gs,
        bs,
    )
}

pub(crate) fn admittance(
    sys: &AcSystem,
    model: &AcModel,
    closed: &[bool],
    tap: &[f64],
    shift: &[f64],
    gs: &[f64],
    bs: &[f64],
) -> (Vec<f64>, Vec<f64>) {
    let len = sys.ybus.col.len();
    let mut g = vec![0.0; len];
    let mut b = vec![0.0; len];
    for (k, (&gs, &bs)) in gs.iter().zip(bs).enumerate() {
        let d = sys.ybus.diag[k] as usize;
        g[d] += gs;
        b[d] += bs;
    }
    for (e, &is_closed) in closed.iter().enumerate() {
        if !is_closed {
            continue;
        }
        let y = model.branches.block(e, tap, shift);
        for (slot, value) in sys.ybus.branch[e].iter().zip(y) {
            g[*slot as usize] += value.0;
            b[*slot as usize] += value.1;
        }
    }
    (g, b)
}
