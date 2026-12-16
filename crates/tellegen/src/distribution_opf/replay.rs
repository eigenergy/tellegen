//! Re-evaluate a dispatch on the original feeder. A prescribed injection
//! is the negative of a constant-power withdrawal on the same coil.
use super::*;
use crate::{McOpfOptions, McOpfOutcome, McPfOptions, SolveControl};
use powerio_dist::{Configuration, DistLoad, MulticonductorNetwork};
use powerio_prob::{ConstraintSelection, McAcPfInstance};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Injection {
    pub target: ChannelId,
    pub active_w: f64,
    pub reactive_var: f64,
}

impl DispatchPlan {
    pub fn baseline(&self) -> Vec<Injection> {
        self.channels
            .iter()
            .map(|c| Injection {
                target: c.target.clone(),
                active_w: c.baseline_w,
                reactive_var: c.baseline_var,
            })
            .collect()
    }

    /// Hold P and Q at every device and solve the original network with its
    /// original load laws. No numeric limits clip the resulting measurements.
    /// A repeated, missing or stale channel is an error.
    pub fn ac_check(&self, dispatch: &[Injection], control: SolveControl) -> Result<Point> {
        check_control(&control)?;
        let mut values = BTreeMap::new();
        for row in dispatch {
            if !row.active_w.is_finite()
                || !row.reactive_var.is_finite()
                || values.insert(&row.target, row).is_some()
            {
                return Err(invalid(
                    "AC verification needs one finite P,Q pair per channel",
                ));
            }
        }
        let mut network = self.instance.network().clone();
        let mut names: BTreeSet<_> = network
            .loads()
            .iter()
            .map(|l| l.name.to_lowercase())
            .collect();
        let mut add = |kind,
                       name: &str,
                       bus: &str,
                       map: &[String],
                       connection: Configuration,
                       n: usize|
         -> Result<()> {
            let mut p = Vec::with_capacity(n);
            let mut q = Vec::with_capacity(n);
            for channel in 0..n {
                let key = ChannelId {
                    kind,
                    device: name.into(),
                    channel,
                };
                let row = values.remove(&key).ok_or_else(|| {
                    invalid(format!(
                        "Missing AC verification power for {name} channel {channel}"
                    ))
                })?;
                p.push(-row.active_w);
                q.push(-row.reactive_var);
            }
            let mut id = format!("dispatch-{}", names.len());
            while !names.insert(id.clone()) {
                id.push('_');
            }
            // A one-terminal single-phase injection returns through ground,
            // represented by the PF load primitive as one grounded wye coil.
            let connection = if connection == Configuration::SinglePhase && map.len() == 1 && n == 1
            {
                Configuration::Wye
            } else {
                connection
            };
            network
                .loads_mut()
                .push(DistLoad::new(id, bus, map.to_vec(), connection, p, q));
            Ok(())
        };
        for g in self.instance.network().generators() {
            add(
                DeviceKind::Generator,
                &g.name,
                &g.bus,
                &g.terminal_map,
                g.configuration,
                g.p_nom.len(),
            )?;
        }
        for g in self.instance.network().ibrs() {
            add(
                DeviceKind::Inverter,
                &g.name,
                &g.bus,
                &g.terminal_map,
                g.topology.configuration(),
                g.s_max.len(),
            )?;
        }
        if !values.is_empty() {
            return Err(invalid("Unknown AC verification device or channel"));
        }
        network.generators_mut().clear();
        network.ibrs_mut().clear();

        if network.switches().iter().any(|s| !s.open) {
            return verify_switched(network, control);
        }
        let pf = McAcPfInstance::from_network(network).map_err(|e| invalid(e.to_string()))?;
        // Envelope regularization must never change a prescribed injection.
        let options = McPfOptions {
            voltage_envelope: false,
            tolerance: 1e-9,
            ..Default::default()
        };
        let solved =
            crate::mc_pf::solve_mc_ac_pf_instance_cancellable(&pf, &options, control.stop_flag())
                .map_err(|message| {
                    EngineError::new(
                        ErrorCode::from_message(&message).unwrap_or(ErrorCode::NotConverged),
                        message,
                    )
                });
        check_control(&control)?;
        let result = solved?;
        if result
            .load_model
            .as_ref()
            .is_none_or(|a| a.status != crate::McLoadModelStatus::Original)
        {
            return Err(failed(
                "Could not verify the original load laws for this AC point",
            ));
        }
        Point::from_pf(pf.network(), &result)
    }
}

// The ordinary fixed-point solver cannot represent an ideal closed switch.
// Remove optional bounds and use the full current-voltage equations as a
// feasibility system. Keep every switch and all original load laws.
fn verify_switched(network: MulticonductorNetwork, control: SolveControl) -> Result<Point> {
    let source = McAcOpfInstance::from_network(network).map_err(|e| invalid(e.to_string()))?;
    let mut constraints = source.constraints().clone();
    constraints.terminal_voltage_bounds = ConstraintSelection::None;
    constraints.conductor_limits = ConstraintSelection::None;
    constraints.generator_capability = ConstraintSelection::None;
    let instance = source
        .with_constraints(constraints)
        .with_objective(powerio_prob::Objective::none());
    let answer = crate::solve_mc_ac_opf_instance_controlled(
        Arc::new(instance),
        &McOpfOptions::default(),
        control,
        &crate::SolverSettings::default(),
    )
    .map_err(ivr_error)?;
    match answer {
        McOpfOutcome::Solved(result) => {
            if result.transformers.iter().any(|t| t.tap.is_some()) {
                return Err(unsupported("Fixed replay cannot choose a transformer tap"));
            }
            Point::from_ivr(&result, Method::FixedIvr)
        }
        McOpfOutcome::Stopped(point) => Err(ivr_error(point.to_error())),
    }
}
