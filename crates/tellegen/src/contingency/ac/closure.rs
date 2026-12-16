//! Match the stored voltages with explicit fixed injections.
//! Record each retained term on the prepared MVA base.

use serde::{Deserialize, Serialize};

use crate::contingency::ac::model::{AcModel, BusRole};
use crate::contingency::basis::Basis;
use crate::contingency::error::{invalid, Result};

/// Default imbalance threshold in MVA.
pub const CLOSURE_MVA: f64 = 0.5;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct HeldBus {
    /// Prepared bus identifier.
    pub bus: usize,
    /// Additional real and reactive injections in per unit.
    pub p: f64,
    pub q: f64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Closure {
    pub min_mva: f64,
    pub base_mva: f64,
    pub buses: Vec<HeldBus>,
}

impl Closure {
    pub fn held(&self) -> usize {
        self.buses.len()
    }

    /// Sum of absolute active balancing injections in MW.
    pub fn mw(&self) -> f64 {
        self.buses
            .iter()
            .fold(0.0, |total, b| total + b.p.abs() * self.base_mva)
    }

    /// Sum of absolute reactive balancing injections in MVAr.
    pub fn mvar(&self) -> f64 {
        self.buses
            .iter()
            .fold(0.0, |total, b| total + b.q.abs() * self.base_mva)
    }
}

impl AcModel {
    /// Estimate the extra injection needed to hold each stored voltage.
    /// Always include projected device buses even below the threshold.
    pub fn closure(&self, basis: &Basis, min_mva: f64) -> Result<Closure> {
        if !min_mva.is_finite() || min_mva < 0.0 {
            return Err(invalid("closure threshold must be finite and nonnegative"));
        }
        let mut devices = vec![false; self.dc.n];
        for (j, &k) in self.dc.gen_bus.iter().enumerate() {
            devices[k] |= self.dc.gen_synthetic[j];
        }
        let mismatch = crate::contingency::ac::stored_state_mismatch(self, basis)?;
        let mva = self.dc.base_mva;
        if mismatch
            .iter()
            .any(|&(p, q)| !(p.hypot(q) * mva).is_finite())
        {
            return Err(invalid("nonfinite imbalance at a stored voltage"));
        }
        let buses = mismatch
            .iter()
            .enumerate()
            .filter(|&(k, &(dp, dq))| {
                !matches!(self.buses.role[k], BusRole::Isolated)
                    && (devices[k] || dp.hypot(dq) * mva >= min_mva)
            })
            .map(|(k, &(p, q))| HeldBus {
                bus: self.dc.bus_ids[k],
                p,
                q,
            })
            .collect();
        Ok(Closure {
            min_mva,
            base_mva: mva,
            buses,
        })
    }

    /// Apply a closure once using the target model's per-unit base.
    /// A bad row leaves every load and the preparation record untouched.
    pub fn hold(&mut self, closure: &Closure) -> Result<usize> {
        self.check_switches()?;
        if self.dc.preparation.closure.is_some() {
            return Err(invalid("the study already has a stored-state closure"));
        }
        if !closure.min_mva.is_finite()
            || closure.min_mva < 0.
            || !(closure.base_mva.is_finite() && closure.base_mva > 0.)
        {
            return Err(invalid("invalid closure threshold or MVA base"));
        }
        let index: std::collections::HashMap<_, _> = self
            .dc
            .bus_ids
            .iter()
            .enumerate()
            .map(|(k, &id)| (id, k))
            .collect();
        let mut seen = std::collections::HashSet::new();
        let mut changes = Vec::with_capacity(closure.held());
        let scale = closure.base_mva / self.dc.base_mva;
        if !scale.is_finite() || scale <= 0. {
            return Err(invalid("closure bases cannot be converted"));
        }
        for row in &closure.buses {
            let id = row.bus;
            let Some(&k) = index.get(&id) else {
                return Err(invalid(format!("closure names absent bus {id}")));
            };
            if matches!(self.buses.role[k], BusRole::Isolated) || !seen.insert(id) {
                return Err(invalid(format!("closure bus {id} is inactive or repeated")));
            }
            let (p, q) = (row.p * scale, row.q * scale);
            let (load_p, load_q) = (self.buses.p_load[k][0] - p, self.buses.q_load[k][0] - q);
            if !load_p.is_finite()
                || !load_q.is_finite()
                || !(p.hypot(q) * self.dc.base_mva).is_finite()
            {
                return Err(invalid(format!("nonfinite closure at bus {id}")));
            }
            changes.push((k, load_p, load_q, HeldBus { bus: id, p, q }));
        }
        let mut held = Vec::with_capacity(changes.len());
        for (k, p, q, row) in changes {
            self.buses.p_load[k][0] = p;
            self.buses.q_load[k][0] = q;
            held.push(row);
        }
        self.dc.preparation.closure = Some(Closure {
            min_mva: closure.min_mva,
            base_mva: self.dc.base_mva,
            buses: held,
        });
        Ok(closure.held())
    }
}

#[cfg(test)]
mod tests;
