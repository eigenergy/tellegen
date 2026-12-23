//! Pump power: the wire-to-water efficiency model and the power terms the
//! energy objectives minimise.
//!
//! A pump at relative speed `s` (on top of the speed the snapshot already
//! applied) draws `P = ρ g q · gain / η`. With a constant efficiency the
//! objective uses that expression through the pump law, exactly. With an
//! efficiency curve `η(x)` (at nominal speed, linear between its points)
//! the power is not smooth; the objective then uses a least squares
//! polynomial in flow (WaterModels.jl fits a quadratic; a cubic is exact for
//! a constant efficiency on a quadratic head curve), carried to other speeds
//! by the affinity laws: with `σ` the total speed,
//!
//! ```text
//! P(q, σ) = σ³ P₁(q/σ) = p₁ σ² q + p₂ σ q² + p₃ q³,
//! P₁(x) = ρ g x h₁(x) / η(x) ≈ p₁ x + p₂ x² + p₃ x³,
//! ```
//!
//! fitted through the origin (no power at zero flow, as EPANET reports it).
//! A first solve fits it over the flows where the efficiency is at least
//! [`FIT_WINDOW`] of its best (the curve's useful range); each refit then
//! fits it within [`REFIT_SPAN`] of the homologous flow the previous solve
//! reached, until that flow settles. At the settled point the fit matches
//! the exact power's value and slope closely, so the point is close to a
//! stationary point of the exact power rather than of a global fit, which
//! a peaked efficiency curve can make many percent off. The reported power
//! is always the exact `ρ g q · gain / η(q/σ)`; the last fit's largest
//! error over its samples, relative to their peak, is reported beside it.

use powerio_water::hydraulics::{HydraulicSnapshot, LinkKind, LinkLaw, PumpEfficiency, GRAVITY};
use serde::{Deserialize, Serialize};

use super::{LinkVars, Term, WATER_DENSITY};
use crate::content::WaterFlowError;

/// Where pump efficiencies come from.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub enum EfficiencyModel {
    /// One wire-to-water efficiency for every pump, in `(0, 1]`.
    Constant(f64),
    /// Each pump's efficiency from the network's `[ENERGY]` section: its
    /// efficiency curve, else the global efficiency (EPANET's default 75 %).
    Network,
}

impl Default for EfficiencyModel {
    fn default() -> Self {
        Self::Constant(0.75)
    }
}

/// Samples of `P₁` over the head curve's flows.
const FIT_SAMPLES: usize = 400;

/// The fit uses the flows where the efficiency is at least this fraction of
/// its best: a pump curve's useful range. Near zero flow, where most curves
/// fall to zero efficiency, `P₁` is far from any low-degree polynomial.
pub(crate) const FIT_WINDOW: f64 = 0.5;

/// A refit samples homologous flows within this fraction of the last
/// solve's.
pub(crate) const REFIT_SPAN: f64 = 0.05;

/// Refits after the first solve, at most.
pub(crate) const MAX_REFITS: usize = 10;

/// A refit loop stops once every homologous flow moves by less than this
/// fraction.
pub(crate) const REFIT_TOLERANCE: f64 = 1e-6;

/// What a refit samples around: each link's homologous flow, m³/s at nominal
/// speed (none where the slice is empty), and the fraction either side of it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Centres<'a> {
    pub flows: &'a [Option<f64>],
    pub span: f64,
}

impl<'a> Centres<'a> {
    /// Within [`REFIT_SPAN`] of `flows`.
    pub(crate) fn near(flows: &'a [Option<f64>]) -> Self {
        Self {
            flows,
            span: REFIT_SPAN,
        }
    }
}

/// How one running pump's power enters a program.
#[derive(Clone, Debug)]
pub(crate) enum PowerLaw {
    /// `ρ g q · gain / η` through the pump law, exact.
    Constant { eta: f64 },
    /// `p₁ σ² q + p₂ σ q² + p₃ q³` with `σ = s₀ s`; `error` is the fit's
    /// largest error relative to the peak of `P₁`.
    Fitted {
        p: [f64; 3],
        error: f64,
        curve: Vec<(f64, f64)>,
        s0: f64,
        /// The homologous flows a refit sampled, m³/s.
        range: Option<(f64, f64)>,
    },
}

impl PowerLaw {
    /// The exact power, W, at flow `q`, gain `gain`, and relative speed `s`.
    pub(crate) fn power(&self, q: f64, gain: f64, s: f64) -> Result<f64, WaterFlowError> {
        if super::pump_flow(q) == 0.0 {
            return Ok(0.0);
        }
        let eta = match self {
            Self::Constant { eta } => *eta,
            Self::Fitted { curve, s0, .. } => PumpEfficiency::Curve(curve.clone()).at(q / (s0 * s)),
        };
        if !(eta > 0.0 && eta <= 1.0) {
            return Err(WaterFlowError::Solver(
                "pump efficiency at the solved flow must be in (0, 1]".into(),
            ));
        }
        let watts = WATER_DENSITY * GRAVITY * q * gain / eta;
        // Allow sub-microwatt roundoff at a zero-gain or idle pump.
        if !watts.is_finite() || watts < -1e-6 {
            return Err(WaterFlowError::Solver(
                "invalid pump power at the solved flow".into(),
            ));
        }
        Ok(watts.max(0.0))
    }
}

/// The power law of every running pump, by snapshot link.
pub(crate) fn power_laws(
    snapshot: &HydraulicSnapshot,
    model: &EfficiencyModel,
    centres: Centres<'_>,
) -> Result<Vec<Option<PowerLaw>>, WaterFlowError> {
    let mut laws = vec![None; snapshot.links.len()];
    for (li, l) in snapshot.links.iter().enumerate() {
        let LinkLaw::PumpCurve { a, b, c } = l.law else {
            continue;
        };
        let law = match model {
            EfficiencyModel::Constant(eta) => {
                if !(*eta > 0.0 && *eta <= 1.0) {
                    return Err(WaterFlowError::Solver(format!(
                        "pump efficiency {eta} is outside (0, 1]"
                    )));
                }
                PowerLaw::Constant { eta: *eta }
            }
            EfficiencyModel::Network => {
                let energy = snapshot
                    .pump_energy
                    .iter()
                    .find(|e| e.link == li)
                    .ok_or_else(|| {
                        WaterFlowError::Solver(format!("pump `{}` has no energy data", l.id))
                    })?;
                match &energy.efficiency {
                    PumpEfficiency::Constant(eta) => PowerLaw::Constant { eta: *eta },
                    PumpEfficiency::Curve(curve) => {
                        let centre = centres.flows.get(li).copied().flatten();
                        let around = centre.map(|x| (x, centres.span));
                        fit(&l.id, curve, energy.speed, (a, b, c), around)?
                    }
                    other => {
                        return Err(WaterFlowError::Solver(format!(
                            "pump `{}`: efficiency {other:?} is not supported",
                            l.id
                        )))
                    }
                }
            }
        };
        laws[li] = Some(law);
    }
    Ok(laws)
}

/// Least squares `P₁(x) ≈ p₁ x + p₂ x² + p₃ x³` of a pump whose snapshot
/// curve `a − b q^c` holds at speed `s0`: over its useful range, or within the
/// given fraction of `centre`.
fn fit(
    id: &str,
    curve: &[(f64, f64)],
    s0: f64,
    (a, b, c): (f64, f64, f64),
    centre: Option<(f64, f64)>,
) -> Result<PowerLaw, WaterFlowError> {
    // The nominal curve h₁(x) = a₁ − b₁ x^c.
    let a1 = a / (s0 * s0);
    let b1 = b / s0.powf(2.0 - c);
    let shutoff = (a1 / b1).powf(1.0 / c);
    let efficiency = PumpEfficiency::Curve(curve.to_vec());
    // A pump idling near zero flow has no operating point to fit around.
    let centre = centre.filter(|&(x, _)| x > 0.01 * shutoff);
    let (lo, hi) = match centre {
        Some((x, span)) => ((x * (1.0 - span)).max(0.0), (x * (1.0 + span)).min(shutoff)),
        None => (0.0, shutoff),
    };
    let grid: Vec<(f64, f64)> = (1..=FIT_SAMPLES)
        .map(|i| {
            let x = lo + (hi - lo) * i as f64 / FIT_SAMPLES as f64;
            (x, efficiency.at(x))
        })
        .collect();
    // Without a centre, the useful range: where the efficiency is at least
    // FIT_WINDOW of its best over the head curve's flows.
    let best = grid.iter().map(|g| g.1).fold(0.0, f64::max);
    let floor = if centre.is_some() {
        0.0
    } else {
        FIT_WINDOW * best
    };
    let samples: Vec<(f64, f64)> = grid
        .iter()
        .filter(|&&(_, eta)| eta > 0.0 && eta >= floor)
        .map(|&(x, eta)| (x, WATER_DENSITY * GRAVITY * x * (a1 - b1 * x.powf(c)) / eta))
        .collect();
    if samples.len() < 2 {
        return Err(WaterFlowError::Solver(format!(
            "pump `{id}`: its efficiency curve is zero over the head curve's flow range"
        )));
    }
    // Least squares in ξ = x / shutoff for conditioning: P ≈ Σ c_k ξ^k.
    let mut normal = [[0.0; 4]; 3];
    for &(x, p) in &samples {
        let xi = x / shutoff;
        let basis = [xi, xi * xi, xi * xi * xi];
        for (i, row) in normal.iter_mut().enumerate() {
            for j in 0..3 {
                row[j] += basis[i] * basis[j];
            }
            row[3] += basis[i] * p;
        }
    }
    let coef = solve3(normal)
        .ok_or_else(|| WaterFlowError::Solver(format!("pump `{id}`: the power fit is singular")))?;
    let p = [
        coef[0] / shutoff,
        coef[1] / shutoff.powi(2),
        coef[2] / shutoff.powi(3),
    ];
    let model = |x: f64| p[0] * x + p[1] * x * x + p[2] * x * x * x;
    let peak = samples.iter().map(|s| s.1.abs()).fold(0.0, f64::max);
    let error = samples
        .iter()
        .map(|&(x, v)| (model(x) - v).abs())
        .fold(0.0, f64::max)
        / peak.max(f64::MIN_POSITIVE);
    Ok(PowerLaw::Fitted {
        p,
        error,
        curve: curve.to_vec(),
        s0,
        range: centre.map(|_| (lo, hi)),
    })
}

/// Gaussian elimination with partial pivoting on an augmented 3×3 system.
fn solve3(mut m: [[f64; 4]; 3]) -> Option<[f64; 3]> {
    for col in 0..3 {
        let pivot = (col..3).max_by(|&i, &j| m[i][col].abs().total_cmp(&m[j][col].abs()))?;
        if m[pivot][col].abs() < 1e-300 {
            return None;
        }
        m.swap(col, pivot);
        for row in col + 1..3 {
            let f = m[row][col] / m[col][col];
            let pivot_row = m[col];
            for (target, source) in m[row].iter_mut().zip(pivot_row).skip(col) {
                *target -= f * source;
            }
        }
    }
    let mut x = [0.0; 3];
    for row in (0..3).rev() {
        let tail: f64 = (row + 1..3).map(|k| m[row][k] * x[k]).sum();
        x[row] = (m[row][3] - tail) / m[row][row];
    }
    Some(x)
}

/// Each running pump's power over `ρ g Q H`, per unit, as `(link, terms)`.
pub(crate) fn power_terms(
    snapshot: &HydraulicSnapshot,
    laws: &[Option<PowerLaw>],
    link_vars: &[LinkVars],
    speed_var: &[Option<usize>],
    q_base: f64,
    h_base: f64,
) -> Vec<(usize, Vec<Term>)> {
    let mut out = Vec::new();
    for (li, l) in snapshot.links.iter().enumerate() {
        let (LinkLaw::PumpCurve { a, b, c }, LinkVars::Signed(q), Some(law)) =
            (&l.law, link_vars[li], &laws[li])
        else {
            continue;
        };
        let sv = speed_var[li];
        let terms = match law {
            // q (a s² − b s^(2−c) q^c) / η.
            PowerLaw::Constant { eta } => vec![
                Term {
                    var: q,
                    coef: a / (h_base * eta),
                    p: 1.0,
                    scale: sv.map(|s| (s, 2.0)),
                },
                Term {
                    var: q,
                    coef: -b * q_base.powf(*c) / (h_base * eta),
                    p: c + 1.0,
                    scale: sv.map(|s| (s, 2.0 - c)),
                },
            ],
            // (p₁ s₀² q s² + p₂ s₀ q² s) / (ρ g Q H).
            // Σ_k p_k s₀^(3−k) q^k s^(3−k) / (ρ g Q H), k = 1, 2, 3.
            PowerLaw::Fitted { p, s0, .. } => {
                let unit = WATER_DENSITY * GRAVITY * h_base;
                (1..=3)
                    .map(|k| {
                        let kf = f64::from(k);
                        Term {
                            var: q,
                            coef: p[k as usize - 1] * s0.powf(3.0 - kf) * q_base.powf(kf - 1.0)
                                / unit,
                            p: kf,
                            scale: if k < 3 {
                                sv.map(|s| (s, 3.0 - kf))
                            } else {
                                None
                            },
                        }
                    })
                    .collect()
            }
        };
        out.push((li, terms));
    }
    out
}

/// The exact power of every pump, W, at relative speeds `speeds` (per
/// link). A closed pump draws none.
pub(crate) fn pump_powers(
    snapshot: &HydraulicSnapshot,
    laws: &[Option<PowerLaw>],
    flows: &[f64],
    heads: &[f64],
    speeds: &[f64],
) -> Result<Vec<(String, f64)>, WaterFlowError> {
    snapshot
        .links
        .iter()
        .enumerate()
        .filter(|(_, l)| l.kind == LinkKind::Pump)
        .map(|(li, l)| {
            let gain = heads[l.to] - heads[l.from];
            let p = laws[li]
                .as_ref()
                .map_or(Ok(0.0), |law| law.power(flows[li], gain, speeds[li]))?;
            Ok((l.id.clone(), p))
        })
        .collect()
}

/// The fit error of every pump with an efficiency curve.
/// Each fitted pump's homologous flow at `flows` and relative `speeds`
/// (per link): the centres of the next refit. `None` where a pump has no
/// fit or carries no flow.
pub(crate) fn homologous_flows(
    laws: &[Option<PowerLaw>],
    flows: &[f64],
    speeds: &[f64],
) -> Vec<Option<f64>> {
    laws.iter()
        .enumerate()
        .map(|(li, law)| match law {
            Some(PowerLaw::Fitted { s0, .. }) if flows[li] > crate::residuals::ZERO_FLOW => {
                Some(flows[li] / (s0 * speeds[li]))
            }
            _ => None,
        })
        .collect()
}

/// Whether two sets of refit centres agree to [`REFIT_TOLERANCE`].
pub(crate) fn settled(old: &[Option<f64>], new: &[Option<f64>]) -> bool {
    old.len() == new.len()
        && old.iter().zip(new).all(|(a, b)| match (a, b) {
            (Some(a), Some(b)) => (a - b).abs() <= REFIT_TOLERANCE * a.abs().max(b.abs()),
            (None, None) => true,
            _ => false,
        })
}

pub(crate) fn fit_errors(
    snapshot: &HydraulicSnapshot,
    laws: &[Option<PowerLaw>],
) -> Vec<(String, f64)> {
    snapshot
        .links
        .iter()
        .zip(laws)
        .filter_map(|(l, law)| match law {
            Some(PowerLaw::Fitted { error, .. }) => Some((l.id.clone(), *error)),
            _ => None,
        })
        .collect()
}
