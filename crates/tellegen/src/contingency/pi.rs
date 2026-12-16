//! Evaluate the branch pi models at fixed or trial transformer settings.
//! PowerIO assembles the AC columns, folds self-loops into the bus shunts
//! and computes both terminal powers. The study retains the DC bus order.

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::Arc;

use powerio::network::{ImpedanceCorrection, ImpedanceCorrectionVariable};
use powerio::{BalancedNetwork, BusId, MagnetizingConnection};
use powerio_matrix::{build_ac_pf_preparation, AcBranchData, AcBranchFlows, AcPfAssemblyOptions};
use powerio_prob::{AcBusSpecification, AcPfInstance};
use powerio_tx::PiModel;

use super::error::{invalid, Result};
use super::{equipment, impedance, DcModel};

/// Real and imaginary parts, in per unit.
pub type C = (f64, f64);

/// Convert a stored angle to radians once.
pub fn radians(net: &BalancedNetwork, angle: f64) -> f64 {
    if net.is_normalized() {
        angle
    } else {
        angle.to_radians()
    }
}

/// Dense branch settings and bus shunts, in the same order as [`DcModel`].
/// A from-terminal shunt marked in `shunt_at_from_bus` stays fixed when
/// its transformer tap moves. Other charging moves with the tap.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct AcBranches {
    columns: AcBranchData,
    /// From-side conductance, on the physical terminal for fixed shunts.
    pub g_fr: Vec<f64>,
    /// From-side susceptance, on the physical terminal for fixed shunts.
    pub b_fr: Vec<f64>,
    /// From-side tap magnitude, one for a line.
    pub tap: Vec<f64>,
    /// Phase shift in radians.
    pub shift: Vec<f64>,
    /// Per-unit apparent-power limits A, B and C shared by both ends.
    /// Zero is a binding limit. Positive infinity means unbounded.
    pub rate: [Vec<f64>; 3],
    pub transformer: Vec<bool>,
    pub correction: Vec<Option<Correction>>,
    pub shunt_at_from_bus: Vec<bool>,
    /// Conductance to ground per bus, including self-loops.
    pub gs: Vec<f64>,
    /// Susceptance to ground per bus, including self-loops.
    pub bs: Vec<f64>,
}

/// A table applied to nominal impedance. Coupled legs share the same
/// physical transformer even when only two windings remain in service.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum Correction {
    Branch {
        table: ImpedanceCorrection,
        nominal: C,
    },
    Pairwise {
        group: Arc<PairwiseCorrection>,
        winding: usize,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct PairwiseCorrection {
    nominal: [C; 3],
    tables: [Option<ImpedanceCorrection>; 3],
    branches: [Option<usize>; 3],
    /// A single control sets all three pairwise factors. Independent
    /// winding factors can also share a two-terminal series midpoint.
    control: Option<usize>,
    settings: [(f64, f64); 3],
    midpoint: Option<usize>,
}

fn star_impedances(pairs: [C; 3]) -> [C; 3] {
    let windings = std::array::from_fn(|i| powerio::Winding::new(BusId(i + 1)));
    let z = pairs.map(|(r, x)| powerio::Impedance::new(r, x, 1.));
    powerio::Transformer3W::new(windings, z).calc_star_impedances()
}

fn corrected(nominal: C, table: &ImpedanceCorrection, (tap, shift): C) -> C {
    let at = match table.variable {
        ImpedanceCorrectionVariable::Angle => shift.to_degrees(),
        ImpedanceCorrectionVariable::Ratio => tap,
        _ => return (f64::NAN, f64::NAN),
    };
    let (re, im) = table.calc_factor(at).unwrap_or((f64::NAN, f64::NAN));
    (
        nominal.0 * re - nominal.1 * im,
        nominal.0 * im + nominal.1 * re,
    )
}

impl PairwiseCorrection {
    fn impedance(&self, winding: usize, setting: impl Fn(usize) -> C) -> C {
        let z: [C; 3] = std::array::from_fn(|i| match &self.tables[i] {
            Some(table) => {
                let at = self.control.unwrap_or(i);
                let position = self.branches[at].map(&setting).unwrap_or(self.settings[at]);
                corrected(self.nominal[i], table, position)
            }
            None => self.nominal[i],
        });
        let Some(pair) = self.midpoint else {
            return star_impedances(z)[winding];
        };
        let (r, x) = if self.control.is_some() {
            z[pair]
        } else {
            let next = (pair + 1) % 3;
            (z[pair].0 + z[next].0, z[pair].1 + z[next].1)
        };
        (r / 2., x / 2.)
    }
}

impl AcBranches {
    /// PowerIO columns at the initial settings, with terminal indices in
    /// [`DcModel`] order. Use [`Self::flows`] for a new set of controls.
    pub fn columns(&self) -> &AcBranchData {
        &self.columns
    }

    /// Move correction groups into a subset or permutation of the analysis
    /// rows. An open controlling winding keeps its last solved setting.
    /// Both lists use the one-based row ids in [`DcModel::branch_ids`].
    pub fn remap_corrections(
        &self,
        old_rows: &[usize],
        new_rows: &[usize],
        taps: &[f64],
        shifts: &[f64],
    ) -> Result<Vec<Option<Correction>>> {
        let m = self.columns.len();
        if !self
            .columns
            .analysis_rows
            .iter()
            .map(|row| row + 1)
            .eq(old_rows.iter().copied())
            || taps.len() != m
            || shifts.len() != m
        {
            return Err(invalid("correction settings must cover every old branch"));
        }
        // A dropped controlling winding can still set the impedances of
        // the surviving legs through its last tap and phase.
        if taps
            .iter()
            .zip(shifts)
            .any(|(&tap, &shift)| tap <= 0. || !tap.is_finite() || !shift.is_finite())
        {
            return Err(invalid(
                "correction settings require finite phases and positive finite taps",
            ));
        }
        let dense: HashMap<_, _> = new_rows
            .iter()
            .enumerate()
            .map(|(e, &row)| (row, e))
            .collect();
        if dense.len() != new_rows.len() {
            return Err(invalid("duplicate branch row in correction remap"));
        }
        if old_rows
            .iter()
            .filter(|row| dense.contains_key(row))
            .count()
            != new_rows.len()
        {
            return Err(invalid("correction remap names an unknown branch row"));
        }
        let remap = |e: usize| dense.get(&old_rows[e]).copied();
        let mut result = vec![None; new_rows.len()];
        let mut groups = HashMap::new();
        for (old, correction) in self.correction.iter().enumerate() {
            let Some(new) = remap(old) else { continue };
            result[new] = correction.as_ref().map(|correction| match correction {
                Correction::Branch { .. } => correction.clone(),
                Correction::Pairwise { group, winding } => {
                    let mapped = groups.entry(Arc::as_ptr(group)).or_insert_with(|| {
                        let mut mapped = (**group).clone();
                        for (i, branch) in group.branches.iter().enumerate() {
                            if let Some(e) = *branch {
                                mapped.settings[i] = (taps[e], shifts[e]);
                            }
                        }
                        mapped.branches = group.branches.map(|e| e.and_then(remap));
                        Arc::new(mapped)
                    });
                    Correction::Pairwise {
                        group: Arc::clone(mapped),
                        winding: *winding,
                    }
                }
            });
        }
        Ok(result)
    }

    /// Branch blocks to refresh after moving the control at column `e`.
    pub fn affected(&self, e: usize) -> [Option<usize>; 3] {
        match &self.correction[e] {
            Some(Correction::Pairwise { group, .. })
                if group.control.is_none_or(|i| group.branches[i] == Some(e)) =>
            {
                group.branches
            }
            _ => [Some(e), None, None],
        }
    }

    /// The nodal block `[Yff, Yft, Ytf, Ytt]` at the given settings.
    /// A singular trial yields nonfinite entries so a solver can reject it.
    /// Supply one tap and phase in radians per dense branch.
    pub fn block(&self, e: usize, taps: &[f64], shifts: &[f64]) -> [C; 4] {
        self.block_at(e, taps, shifts, None)
    }

    /// Override one `(column, tap, shift)` without copying the setting arrays.
    /// A coupled table may read a different column from the one evaluated.
    pub fn block_at(
        &self,
        e: usize,
        taps: &[f64],
        shifts: &[f64],
        trial: Option<(usize, f64, f64)>,
    ) -> [C; 4] {
        self.model(e, taps, shifts, trial)
            .calc_block()
            .map(|y| (y.re, y.im))
    }

    pub(super) fn model(
        &self,
        e: usize,
        taps: &[f64],
        shifts: &[f64],
        trial: Option<(usize, f64, f64)>,
    ) -> PiModel {
        let setting = |k| match trial {
            Some((at, tap, shift)) if at == k => (tap, shift),
            _ => (taps[k], shifts[k]),
        };
        let (tap, shift) = setting(e);
        let z = match &self.correction[e] {
            Some(Correction::Branch { table, nominal }) => {
                Some(corrected(*nominal, table, (tap, shift)))
            }
            Some(Correction::Pairwise { group, winding }) => {
                Some(group.impedance(*winding, setting))
            }
            None => None,
        };
        let columns = &self.columns;
        let (g, b) = z.map_or((columns.g[e], columns.b[e]), |(r, x)| {
            powerio_tx::calc_series_admittance_of(r, x, e)
                .ok()
                .flatten()
                .unwrap_or((f64::NAN, f64::NAN))
        });
        let referral = if self.shunt_at_from_bus[e] {
            tap * tap
        } else {
            1.
        };
        let mut model = PiModel::new(
            g.into(),
            (self.g_fr[e] * referral).into(),
            columns.g_to[e].into(),
            tap,
            shift,
        );
        model.series.im = b;
        model.from_charging.im = self.b_fr[e] * referral;
        model.to_charging.im = columns.b_to[e];
        model
    }

    /// Complex power entering each end in per unit. Use bus angles and
    /// phase shifts in radians. Open columns carry zero at both ends.
    pub fn flows(
        &self,
        vm: &[f64],
        va: &[f64],
        taps: &[f64],
        shifts: &[f64],
        closed: impl Fn(usize) -> bool,
    ) -> Result<AcBranchFlows> {
        let m = self.columns.len();
        if vm.len() != self.gs.len() || va.len() != vm.len() || taps.len() != m || shifts.len() != m
        {
            return Err(invalid(
                "voltage and control arrays must match the bus and branch counts",
            ));
        }
        let mut columns = Cow::Borrowed(&self.columns);
        let mut opened = Vec::new();
        for e in 0..m {
            if !closed(e) {
                opened.push(e);
                continue;
            }
            for k in [self.columns.from_bus[e], self.columns.to_bus[e]] {
                if vm[k] < 0. || !vm[k].is_finite() || !va[k].is_finite() {
                    return Err(invalid(format!("invalid voltage at bus index {k}")));
                }
            }
            if taps[e] <= 0. || !taps[e].is_finite() || !shifts[e].is_finite() {
                return Err(invalid(format!("invalid tap or phase at column {e}")));
            }
            let model = self.model(e, taps, shifts, None);
            if model.tap != columns.tap[e]
                || model.shift != columns.shift[e]
                || model.series.re != columns.g[e]
                || model.series.im != columns.b[e]
                || model.from_charging.re != columns.g_fr[e]
                || model.from_charging.im != columns.b_fr[e]
            {
                let c = columns.to_mut();
                (c.tap[e], c.shift[e]) = (model.tap, model.shift);
                (c.g[e], c.b[e]) = (model.series.re, model.series.im);
                (c.g_fr[e], c.b_fr[e]) = (model.from_charging.re, model.from_charging.im);
            }
        }
        let mut out = columns.calc_branch_flows(vm, va);
        for e in opened {
            (out.pf[e], out.qf[e], out.pt[e], out.qt[e]) = (0., 0., 0., 0.);
        }
        if let Some(e) = (0..m).find(|&e| {
            ![out.pf[e], out.qf[e], out.pt[e], out.qt[e]]
                .into_iter()
                .all(f64::is_finite)
        }) {
            return Err(invalid(format!("nonfinite terminal power at column {e}")));
        }
        Ok(out)
    }
}

/// Assemble branch and shunt admittances on the DC analysis rows.
pub fn pi_branches(dc: &DcModel) -> Result<AcBranches> {
    // Only the topology and admittance columns are needed. Explicit bus
    // roles keep generator voltage regulation out of this projection.
    let roles = dc
        .live
        .iter()
        .enumerate()
        .map(|(i, &live)| {
            if !live {
                AcBusSpecification::Isolated
            } else if i == dc.ref_bus {
                AcBusSpecification::Reference { vm: 1., va: 0. }
            } else {
                AcBusSpecification::Pq { p: 0., q: 0. }
            }
        })
        .collect();
    let instance = AcPfInstance::new(dc.network.clone(), roles).map_err(invalid)?;
    let prep =
        build_ac_pf_preparation(&instance, &AcPfAssemblyOptions::default()).map_err(invalid)?;
    let mut columns = prep.branches;
    let mut gs = vec![0.; dc.n];
    let mut bs = vec![0.; dc.n];
    for (i, &row) in prep.bus_analysis_rows.iter().enumerate() {
        gs[row] = prep.buses.g_s[i];
        bs[row] = prep.buses.b_s[i];
        if !gs[row].is_finite() || !bs[row].is_finite() {
            return Err(invalid(format!(
                "nonfinite shunt at bus {}",
                dc.bus_ids[row]
            )));
        }
    }
    // The AC preparation omits isolated buses. Scatter the endpoints
    // back to the analysis rows used by the dense DC columns.
    for e in 0..columns.len() {
        columns.from_bus[e] = prep.bus_analysis_rows[columns.from_bus[e]];
        columns.to_bus[e] = prep.bus_analysis_rows[columns.to_bus[e]];
    }
    if columns.from_bus != dc.br_from
        || columns.to_bus != dc.br_to
        || !columns
            .analysis_rows
            .iter()
            .map(|row| row + 1)
            .eq(dc.branch_ids.iter().copied())
    {
        return Err(invalid("the AC and DC branch columns differ"));
    }
    let mut br = AcBranches {
        g_fr: columns.g_fr.clone(),
        b_fr: columns.b_fr.clone(),
        tap: columns.tap.clone(),
        shift: columns.shift.clone(),
        columns,
        rate: dc.rate.clone(),
        transformer: Vec::with_capacity(dc.m),
        correction: Vec::with_capacity(dc.m),
        shunt_at_from_bus: vec![false; dc.m],
        gs,
        bs,
    };
    for (e, &id) in dc.branch_ids.iter().enumerate() {
        let branch = &dc.network.branches()[id - 1];
        br.transformer.push(branch.is_transformer());
        let table = match (
            impedance::branch_nominal(branch)?,
            branch.impedance_correction(),
        ) {
            (Some([r, x]), Some(table)) => Some(Correction::Branch {
                table,
                nominal: (r, x),
            }),
            _ => None,
        };
        br.correction.push(table);
        // The recorded referral is the squared tap in force when the
        // physical terminal admittance was moved behind the tap.
        if let Some(value) = branch.extras.get("psse_magnetizing_referral") {
            let factor = value
                .as_f64()
                .filter(|v| v.is_finite() && *v > 0.)
                .ok_or_else(|| invalid(format!("invalid magnetizing referral at column {e}")))?;
            br.g_fr[e] /= factor;
            br.b_fr[e] /= factor;
            br.shunt_at_from_bus[e] = true;
        }
    }
    for (row, transformer) in dc.source().transformers_3w().iter().enumerate() {
        let branches: [Option<usize>; 3] =
            std::array::from_fn(|i| dc.winding_index(row, i).map(|e| e as usize));
        // The input to the AC builder already contains the lowered legs.
        // Keep their physical positions on the typed source map.
        for (winding, branch) in branches.into_iter().enumerate() {
            if let Some(e) = branch {
                br.columns.analysis_sources[e] =
                    powerio_matrix::AnalysisBranchSource::ThreeWindingTransformerWinding {
                        transformer_row: row,
                        winding,
                    };
            }
        }
        if transformer.magnetizing_connection == MagnetizingConnection::Winding1Terminal {
            if let Some(e) = branches[0] {
                br.g_fr[e] = transformer.mag_g;
                br.b_fr[e] = transformer.mag_b;
                br.shunt_at_from_bus[e] = true;
            }
        }
        let Some(nominal) = impedance::transformer_nominal(transformer)? else {
            continue;
        };
        let nominal = nominal.map(|[r, x]| (r, x));
        let midpoint = equipment::midpoint_pair(transformer);
        let pairwise = impedance::pairwise(transformer);
        if !pairwise && midpoint.is_none() {
            // PowerIO carries independent winding tables onto the star legs.
            continue;
        }
        let control = if pairwise {
            Some(
                transformer
                    .impedance_correction_control_winding()
                    .ok_or_else(|| {
                        invalid(format!(
                            "transformer row {row} has no unique controlling winding"
                        ))
                    })?,
            )
        } else {
            None
        };
        let group = Arc::new(PairwiseCorrection {
            nominal: if pairwise {
                nominal
            } else {
                star_impedances(nominal)
            },
            tables: std::array::from_fn(|i| transformer.winding_impedance_correction(i)),
            branches,
            control,
            settings: transformer
                .windings
                .each_ref()
                .map(|w| (w.tap, radians(dc.source(), w.shift))),
            midpoint,
        });
        for (winding, branch) in branches.into_iter().enumerate() {
            if let Some(e) = branch {
                br.correction[e] = Some(Correction::Pairwise {
                    group: Arc::clone(&group),
                    winding,
                });
            }
        }
    }
    for e in 0..dc.m {
        let model = br.model(e, &br.tap, &br.shift, None);
        if model.tap <= 0. || !model.calc_block().iter().all(|y| y.is_finite()) {
            return Err(invalid(format!("invalid pi model at column {e}")));
        }
        (br.columns.g[e], br.columns.b[e]) = (model.series.re, model.series.im);
        (br.columns.g_fr[e], br.columns.b_fr[e]) = (model.from_charging.re, model.from_charging.im);
    }
    Ok(br)
}

/// Mark retained ties for regulator groups and stated flows. A PSS/E case
/// without a threshold uses 0.0001 pu. Explicit zero disables this rule.
/// Selecting buses to merge is a separate preparation option.
pub fn zero_z_lines(dc: &DcModel) -> Vec<bool> {
    let threshold = equipment::threshold(&dc.network);
    let rows = dc.network.branches();
    dc.branch_ids
        .iter()
        .map(|&id| equipment::zero_line(&rows[id - 1], threshold))
        .collect()
}

/// Default starting voltage for each analysis bus. A missing magnitude
/// becomes one per unit and a missing angle becomes zero radians.
pub fn case_voltages(net: &BalancedNetwork) -> (Vec<f64>, Vec<f64>) {
    net.buses()
        .iter()
        .map(|b| {
            let vm = if b.vm.is_finite() && b.vm > 0. {
                b.vm
            } else {
                1.
            };
            let va = if b.va.is_finite() {
                radians(net, b.va)
            } else {
                0.
            };
            (vm, va)
        })
        .unzip()
}

#[cfg(test)]
mod tests;
