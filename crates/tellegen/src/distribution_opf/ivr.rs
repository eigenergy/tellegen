//! Dispatch through the existing nonlinear IVR solver. Starts only affect
//! numerical guesses. A stopped point can be inspected but never priced.
use super::*;
use crate::{McOpfOptions, McOpfOutcome, McOpfResult, SolveControl, SolverSettings, StopReason};
use num_complex::Complex64 as C;
use powerio_matrix::McOpfDeviceKind;
use powerio_prob::MulticonductorOperatingPointBuilder;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum NonlinearStart {
    #[default]
    Case,
    Baseline,
    Refine,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct NonlinearOptions {
    pub start: NonlinearStart,
    /// Used only for refinement. The same feeder and dispatch choices are
    /// passed to the linear optimizer and the nonlinear optimizer.
    pub linear: Option<LinearOptions>,
    pub solver: SolverSettings,
    pub options: McOpfOptions,
}

#[derive(Debug)]
pub struct NonlinearStudy {
    pub baseline: Result<Point>,
    pub start: NonlinearStart,
    pub point: Point,
    pub dispatch: Vec<Injection>,
    pub stopped: Option<StopReason>,
    pub checked: Result<Point>,
    pub result: Box<McOpfResult>,
}

// IVR seeds use terminal powers, not the per-coil decision variables. The
// measured AC phasors determine the current and both endpoint contributions.
fn warm(plan: &DispatchPlan, point: &Point, powers: &[Injection]) -> Result<McAcOpfInstance> {
    let net = plan.instance.network();
    let voltage: BTreeMap<_, _> = point
        .nodes
        .iter()
        .map(|n| {
            let phase = n
                .angle_rad
                .ok_or_else(|| invalid("A nonlinear start requires checked AC phasors"))?;
            Ok(((&n.bus, &n.terminal), C::from_polar(n.voltage_v, phase)))
        })
        .collect::<Result<_>>()?;
    let mut vm = vec![];
    let mut va = vec![];
    for bus in net.buses() {
        for term in &bus.terminals {
            let v = voltage
                .get(&(&bus.id, term))
                .ok_or_else(|| invalid("Missing AC starting voltage"))?;
            vm.push(v.norm());
            va.push(v.arg());
        }
    }
    let values: BTreeMap<_, _> = powers
        .iter()
        .map(|p| (&p.target, C::new(p.active_w, p.reactive_var)))
        .collect();
    let mut pg = vec![];
    let mut qg = vec![];
    for g in net.generators() {
        let mut currents = vec![C::default(); g.terminal_map.len()];
        let volts = g
            .terminal_map
            .iter()
            .map(|term| {
                voltage
                    .get(&(&g.bus, term))
                    .copied()
                    .ok_or_else(|| invalid(format!("Missing voltage on generator {}", g.name)))
            })
            .collect::<Result<Vec<_>>>()?;
        let coils = powerio_dist::calc_element_connection(
            net,
            &g.bus,
            &g.terminal_map,
            g.configuration,
            Some(g.p_nom.len()),
        )
        .map_err(invalid)?;
        for (channel, c) in coils.iter().enumerate() {
            let key = ChannelId {
                kind: DeviceKind::Generator,
                device: g.name.clone(),
                channel,
            };
            let power = values
                .get(&key)
                .ok_or_else(|| invalid("Missing generator power in start"))?;
            let v = volts[c.from] - c.to.map(|i| volts[i]).unwrap_or_default();
            if v.norm_sqr() == 0. {
                return Err(invalid("Cannot seed a de-energized generator coil"));
            }
            let i = (*power / v).conj();
            currents[c.from] += i;
            if let Some(to) = c.to {
                currents[to] -= i;
            }
        }
        for (v, i) in volts.iter().zip(currents) {
            let s = v * i.conj();
            pg.push(s.re);
            qg.push(s.im);
        }
    }
    let mut builder = MulticonductorOperatingPointBuilder::for_point(net.clone())
        .terminal_voltage_magnitudes(vm)
        .terminal_voltage_angles(va);
    if !pg.is_empty() {
        builder = builder
            .generator_active_powers(pg)
            .generator_reactive_powers(qg);
    }
    let initial = builder.build_point().map_err(|e| invalid(e.to_string()))?;
    Ok(plan.instance.clone().with_initial_point(initial))
}

fn injections(result: &McOpfResult) -> Vec<Injection> {
    let mut values = vec![];
    for g in &result.devices {
        let kind = match g.kind {
            McOpfDeviceKind::Generator => DeviceKind::Generator,
            McOpfDeviceKind::Ibr => DeviceKind::Inverter,
            _ => continue,
        };
        for (channel, &[active_w, reactive_var]) in g.coil_power_va.iter().enumerate() {
            values.push(Injection {
                target: ChannelId {
                    kind,
                    device: g.identity.clone(),
                    channel,
                },
                active_w,
                reactive_var,
            });
        }
    }
    values
}

impl DispatchPlan {
    pub fn nonlinear(
        &self,
        settings: &NonlinearOptions,
        control: SolveControl,
    ) -> Result<NonlinearStudy> {
        check_control(&control)?;
        settings.solver.validate_for_mc_or_ots()?;
        if settings.start != NonlinearStart::Refine && settings.linear.is_some() {
            return Err(EngineError::new(
                ErrorCode::InvalidRequest,
                "Linear initialization settings require refinement",
            ));
        }
        // Start the wall clock before any preliminary solve. Every phase
        // inherits the same deadline and observer.
        let (control, solver) = control.apply_time_limit(settings.solver.clone());
        let shared = control.into_shared();
        let (baseline, prepared) = if settings.start == NonlinearStart::Refine {
            let initial = self.linear(
                &settings.linear.clone().unwrap_or_default(),
                shared.child("Refine"),
            )?;
            let seed = initial.checked.map_err(|e| {
                EngineError::new(
                    e.code,
                    format!("Linear setpoints could not be verified for refinement. {e}"),
                )
            })?;
            let prepared = warm(self, &seed, &initial.dispatch)?;
            (initial.baseline, prepared)
        } else {
            let measured = self.baseline();
            let baseline = self.ac_check(&measured, shared.child("Baseline"));
            check_stop(shared.should_stop())?;
            let instance = if settings.start == NonlinearStart::Baseline {
                warm(self, baseline.as_ref().map_err(Clone::clone)?, &measured)?
            } else {
                self.instance.clone()
            };
            (baseline, instance)
        };
        check_stop(shared.should_stop())?;
        let outcome = crate::solve_mc_ac_opf_instance_controlled(
            Arc::new(prepared),
            &settings.options,
            shared.child("IVR"),
            &solver,
        )
        .map_err(ivr_error)?;
        let (result, stopped) = match outcome {
            McOpfOutcome::Solved(point) => (point, None),
            McOpfOutcome::Stopped(last) => (Box::new(last.result), Some(last.reason)),
        };
        let point = Point::from_ivr(&result, Method::Ivr)?;
        let dispatch = injections(&result);
        let checked = if stopped.is_some() {
            Err(failed("No verification of an unaccepted nonlinear iterate"))
        } else if result.transformers.iter().any(|t| t.tap.is_some()) {
            Err(unsupported(
                "The replay has fixed transformer taps and cannot verify an optimized tap",
            ))
        } else {
            let check = self.ac_check(&dispatch, shared.child("AC check"));
            check_stop(shared.should_stop())?;
            check
        };
        Ok(NonlinearStudy {
            baseline,
            start: settings.start,
            point,
            dispatch,
            stopped,
            checked,
            result,
        })
    }
}
