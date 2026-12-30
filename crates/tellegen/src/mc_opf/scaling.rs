//! Solver coordinates for the IVR model.
//!
//! The model is always written at the working bases of the preparation. A
//! scaling mode hands the solver one factor for each column and each row, so
//! the solver iterates in other coordinates while every evaluation, bound,
//! result and multiplier stays in the working ones.
use super::bases::{calc_mc_opf_zone_table, McOpfAmpacityBases, McOpfPowerBaseRule};
use super::model::{Model, Quantity};
use pounce_nl::nl_quadratic::recognize_expr;
use pounce_nl::nl_reader::grad_expr;
use powerio::MulticonductorNetwork;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The coordinates the solver iterates in.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
#[non_exhaustive]
pub enum McOpfScaling {
    /// The working bases of the options, one pair for the whole network, and
    /// no solver scaling.
    #[default]
    Global,
    /// Per unit: each galvanic zone's own voltage base and one power base.
    PerUnit { power_base_va: f64 },
    /// Each galvanic zone's own voltage base, and a power base read from the
    /// zone's conductor ratings ([`calc_mc_opf_zone_table`]).
    ZonalAmpacity(McOpfAmpacityBases),
}

/// The bases a scaling mode gave one galvanic zone.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct McOpfScalingZone {
    /// The zone's buses, in bus table order.
    pub buses: Vec<String>,
    /// Phase to neutral voltage base, volts.
    pub voltage_base_v: f64,
    pub power_base_va: f64,
    /// The rule that set the power base, under [`McOpfScaling::ZonalAmpacity`].
    #[serde(default)]
    pub power_rule: Option<McOpfPowerBaseRule>,
}
impl McOpfScalingZone {
    /// A zone of two or more buses whose power base is a transformer rating
    /// or the fallback: the base says little about the zone's currents.
    #[must_use]
    pub fn weakly_based(&self) -> bool {
        self.buses.len() > 1
            && matches!(
                self.power_rule,
                Some(McOpfPowerBaseRule::TransformerRating | McOpfPowerBaseRule::Fallback)
            )
    }
}
impl McOpfScaling {
    pub(super) fn invalid(&self) -> Option<(&'static str, &'static str)> {
        match self {
            Self::PerUnit { power_base_va }
                if !(power_base_va.is_finite() && *power_base_va > 0.0) =>
            {
                Some((
                    "scaling/per_unit/power_base_va",
                    "must be finite and positive",
                ))
            }
            Self::ZonalAmpacity(parameters) => [
                (
                    "scaling/zonal_ampacity/fixed_power_base_va",
                    parameters.fixed_power_base_va,
                ),
                (
                    "scaling/zonal_ampacity/fallback_power_base_va",
                    parameters.fallback_power_base_va,
                ),
                (
                    "scaling/zonal_ampacity/low_voltage_threshold_v",
                    parameters.low_voltage_threshold_v,
                ),
            ]
            .into_iter()
            .find(|(_, value)| !(value.is_finite() && *value > 0.0))
            .map(|(name, _)| (name, "must be finite and positive")),
            _ => None,
        }
    }
}

/// The factors POUNCE's user scaling takes: it iterates on `x ⊙ columns` and
/// on rows `g ⊙ rows`.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Factors {
    pub columns: Vec<f64>,
    pub rows: Vec<f64>,
}

/// What a scaling mode resolves to on one network.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Resolved {
    pub factors: Factors,
    pub zones: Vec<McOpfScalingZone>,
}

/// The factors and zone bases of `scaling` for `model`, or `None` for
/// [`McOpfScaling::Global`].
pub(super) fn resolve(
    model: &Model,
    network: &MulticonductorNetwork,
    scaling: &McOpfScaling,
) -> Result<Option<Resolved>, String> {
    let working_voltage = model.prep.bases.voltage_base_v;
    let working_power = model.prep.bases.power_base_va;
    let table = |parameters: &McOpfAmpacityBases| calc_mc_opf_zone_table(network, parameters);
    let zones: Vec<McOpfScalingZone> = match scaling {
        McOpfScaling::Global => return Ok(None),
        McOpfScaling::PerUnit { power_base_va } => table(&McOpfAmpacityBases::default())?
            .zones
            .into_iter()
            .map(|zone| McOpfScalingZone {
                buses: zone.buses,
                voltage_base_v: zone.voltage_base_v,
                power_base_va: *power_base_va,
                power_rule: None,
            })
            .collect(),
        McOpfScaling::ZonalAmpacity(parameters) => table(parameters)?
            .zones
            .into_iter()
            .map(|zone| McOpfScalingZone {
                buses: zone.buses,
                voltage_base_v: zone.voltage_base_v,
                power_base_va: zone.ampacity_power_base_va,
                power_rule: Some(zone.ampacity_rule),
            })
            .collect(),
    };
    // The target voltage and power base of each bus.
    let base_of_bus: BTreeMap<String, (f64, f64)> = zones
        .iter()
        .flat_map(|zone| {
            zone.buses.iter().map(|bus| {
                (
                    bus.to_ascii_lowercase(),
                    (zone.voltage_base_v, zone.power_base_va),
                )
            })
        })
        .collect();
    let targets: Vec<(f64, f64)> = model
        .prep
        .terminals
        .iter()
        .map(|terminal| {
            base_of_bus
                .get(&terminal.bus.to_ascii_lowercase())
                .copied()
                .ok_or_else(|| format!("bus {} is in no voltage zone", terminal.bus))
        })
        .collect::<Result<_, String>>()?;
    let columns: Vec<f64> = model
        .units
        .iter()
        .enumerate()
        .map(|(column, unit)| {
            if unit.quantity == Quantity::Pure {
                return Ok(1.0);
            }
            let &(voltage, power) = targets.get(unit.terminal).ok_or_else(|| {
                format!(
                    "column {} is at terminal {}, which the network does not have",
                    model.problem.var_names[column], unit.terminal
                )
            })?;
            Ok(match unit.quantity {
                Quantity::Voltage => working_voltage / voltage,
                Quantity::Current => (working_power / working_voltage) / (power / voltage),
                Quantity::Power => working_power / power,
                Quantity::Pure => 1.0,
            })
        })
        .collect::<Result<_, String>>()?;
    Ok(Some(Resolved {
        factors: Factors {
            rows: calc_row_factors(model, &columns),
            columns,
        },
        zones,
    }))
}

/// One factor for each row, from the row's own terms in the scaled columns.
///
/// A normalised limit, `(a / cap)² + (b / cap)² ≤ 1` or the same with a floor,
/// has a value that does not move with the columns: it keeps factor one. So
/// does a voltage unbalance cap, divided by its bus's voltage base. The
/// compiler marks these rows with their divisor. Any other row with linear
/// terms is divided by its largest linear coefficient, so a balance of
/// currents is measured in the target current and a power link in the target
/// power. A row of products only, such as an angle limit, is divided by its
/// largest product coefficient. A row the quadratic reader does not recognise
/// is divided by its largest gradient entry at the starting point.
///
/// POUNCE can fill in row factors itself (`nlp_scaling_untagged_constr
/// gradient-based`), from the Jacobian at the starting point. That needed as
/// many iterations on the benchmark networks but depends on the start, and
/// one transformer fixture stopped infeasible with it, so the factors come
/// from the row's coefficients here.
pub(super) fn calc_row_factors(model: &Model, columns: &[f64]) -> Vec<f64> {
    let problem = &model.problem;
    let largest = |terms: &mut dyn Iterator<Item = f64>| terms.fold(0.0_f64, f64::max);
    let mut gradient = vec![0.0; problem.n];
    (0..problem.m)
        .map(|row| {
            let origin = &model.dual_map.origins[model.dual_map.rows[row]];
            if origin.norm_divisor_pu.is_some() {
                return 1.0;
            }
            let split = &problem.con_linear[row];
            let body = problem.con_expr(row);
            let mut linear = largest(&mut split.iter().map(|&(j, c)| (c / columns[j]).abs()));
            let magnitude = match recognize_expr(&body).filter(|q| !q.lost_terms()) {
                Some(q) => {
                    linear = linear.max(largest(
                        &mut q.linear().iter().map(|(&j, &c)| (c / columns[j]).abs()),
                    ));
                    if linear > 0.0 {
                        linear
                    } else {
                        largest(
                            &mut q
                                .quadratic()
                                .iter()
                                .map(|(&(j, k), &c)| (c / (columns[j] * columns[k])).abs()),
                        )
                    }
                }
                None => {
                    gradient.fill(0.0);
                    grad_expr(&body, &problem.x0, 1.0, &mut gradient);
                    for &(j, c) in split {
                        gradient[j] += c;
                    }
                    largest(
                        &mut gradient
                            .iter()
                            .zip(columns)
                            .map(|(value, column)| (value / column).abs()),
                    )
                }
            };
            if magnitude.is_finite() && magnitude > 0.0 {
                1.0 / magnitude
            } else {
                1.0
            }
        })
        .collect()
}
