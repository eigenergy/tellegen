//! Run PowerIO's sparse standard form on Clarabel and preserve solver row
//! identity and scaling for physical limit readout.
use super::*;
use crate::{control::SharedControl, Flow, SolveControl, SolveEvent};
use clarabel::algebra::CscMatrix;
use clarabel::solver::{
    DefaultInfo, DefaultSettings, DefaultSolver, IPSolver, SolverStatus, SupportedConeT,
};
use powerio_matrix::{
    build_lindist3flow_standard_form_with_options as assemble,
    lindist3flow_values_from_standard_primal as decode, LinDist3FlowStandardCone as Cone,
    LinDist3FlowStandardForm as Program, LinDist3FlowStandardFormOptions, SparseMatrix,
};
use powerio_prob::{
    solution::Termination, LinDist3FlowBuildOptions, LinDist3FlowOpfInstance as Model,
    LinDist3FlowOpfSolution, LinDist3FlowPreparationActionKind as Action,
    LinDist3FlowReferencePolicy as Reference, LinDist3FlowUnsupported as Policy,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Instant;

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum LinearReference {
    /// Prefer a fresh baseline PF. Fall back to the case policy when unavailable.
    #[default]
    Baseline,
    /// A failed baseline is an error.
    Explicit,
    Auto,
    SourcePropagated,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct LinearOptions {
    pub preparation: Policy,
    pub reference: LinearReference,
    pub require_neutral_provenance: bool,
    pub tolerance: f64,
    pub max_iterations: u32,
}

impl Default for LinearOptions {
    fn default() -> Self {
        Self {
            preparation: Policy::Lower,
            reference: LinearReference::Baseline,
            require_neutral_provenance: false,
            tolerance: 1e-9,
            max_iterations: 200,
        }
    }
}

/// A linear optimum is an estimate. Separate errors explain unavailable AC
/// points and never substitute the linear point for either of them.
#[derive(Debug)]
pub struct LinearStudy {
    pub baseline: Result<Point>,
    pub estimate: Point,
    pub dispatch: Vec<Injection>,
    pub checked: Result<Point>,
    pub solution: LinDist3FlowOpfSolution,
    pub primal_residual: f64,
    pub dual_residual: f64,
    pub scaled_violation: f64,
    program: Program,
    multipliers: Vec<f64>,
}

impl LinearStudy {
    /// Solver rows in PowerIO's documented standard-form order.
    pub fn program(&self) -> &Program {
        &self.program
    }
    /// Conic duals converted to the unscaled standard-form row coordinates.
    pub fn row_multipliers(&self) -> &[f64] {
        &self.multipliers
    }
}

fn phase(control: &SharedControl, label: &str) -> Result<()> {
    check_stop(control.should_stop())?;
    control.emit(&SolveEvent::Phase {
        label: label.to_owned(),
    });
    check_stop(control.should_stop())
}

// The IVR selector identifies branches by equipment kind and name. Linear
// preparation checks the names of the lines it actually created, including
// synthetic lines representing closed switches.
fn linear_selection(instance: McAcOpfInstance, policy: Policy) -> Result<McAcOpfInstance> {
    use powerio_prob::ConstraintSelection::{All, Only};
    let mut selected = instance.constraints().clone();
    let net = instance.network();
    if let Only(ids) = &selected.conductor_limits {
        let (_, changes) = powerio_dist::prepare_lindist3flow_network(net, policy)
            .map_err(|e| unsupported(e.to_string()))?
            .into_parts();
        let mut names = BTreeMap::new();
        for line in net.lines() {
            names.insert(format!("line:{}", line.name), Some(&line.name[..]));
        }
        for action in &changes.actions {
            if matches!(
                action.kind,
                Action::ClosedSwitchLowered | Action::OpenSwitchOmitted
            ) {
                let Some(sw) = action.source.strip_prefix("switch.") else {
                    return Err(invalid("Missing switch identity"));
                };
                let target = action
                    .target
                    .as_deref()
                    .and_then(|t| t.strip_prefix("line."));
                if target.is_none() && action.kind == Action::ClosedSwitchLowered {
                    return Err(invalid("Missing prepared contact identity"));
                }
                names.insert(format!("switch:{sw}"), target);
            }
        }
        let mut chosen = vec![];
        for id in ids {
            if let Some(name) = names.get(id).ok_or_else(|| {
                invalid(format!(
                    "Expected a line or switch identity in the conductor selection. Received {id}"
                ))
            })? {
                chosen.push((*name).to_owned());
            }
        }
        selected.conductor_limits = Only(chosen);
    }
    // The dispatch plan checks that every generator and inverter is selected.
    // Reapply these limits to every output channel, even after a rename.
    selected.generator_capability = All;
    Ok(instance.with_constraints(selected))
}

fn prepare(
    plan: &DispatchPlan,
    baseline: &Result<Point>,
    options: &LinearOptions,
) -> Result<Model> {
    let mut instance = plan.instance.clone();
    let policy = match options.reference {
        LinearReference::Explicit | LinearReference::Baseline if baseline.is_ok() => {
            instance = baseline
                .as_ref()
                .map_err(Clone::clone)?
                .as_start(&instance)?;
            Reference::Explicit
        }
        LinearReference::Explicit => {
            return Err(invalid(
                "Explicit reference requires a converged baseline power flow",
            ))
        }
        LinearReference::Auto | LinearReference::Baseline => Reference::Auto,
        LinearReference::SourcePropagated => Reference::SourcePropagated,
    };
    if plan.objective == Objective::DispatchCost
        && instance
            .network()
            .ibrs()
            .iter()
            .any(|i| i.extras.contains_key("energy_cost_rate") || i.extras.contains_key("cost"))
    {
        return Err(unsupported("The linear inverter approximation cannot retain inverter costs. Use source import or IVR."));
    }
    let build = LinDist3FlowBuildOptions::default()
        .with_reference_policy(policy)
        .with_unsupported(options.preparation)
        .with_required_neutral_provenance(options.require_neutral_provenance);
    Model::from_mc_ac(linear_selection(instance, options.preparation)?, build)
        .map_err(|e| unsupported(e.to_string()))
}

fn sparse(matrix: &SparseMatrix) -> CscMatrix<f64> {
    CscMatrix::new(
        matrix.rows(),
        matrix.cols(),
        matrix.indptr().to_owned().into_raw_storage(),
        matrix.indices().to_vec(),
        matrix.data().to_vec(),
    )
}

fn cones(form: &Program) -> Result<Vec<SupportedConeT<f64>>> {
    use SupportedConeT::{NonnegativeConeT, SecondOrderConeT, ZeroConeT};
    form.cones
        .iter()
        .map(|cone| {
            Ok(match *cone {
                Cone::Zero { dimension } => ZeroConeT(dimension),
                Cone::Nonnegative { dimension } => NonnegativeConeT(dimension),
                Cone::SecondOrder { dimension } => SecondOrderConeT(dimension),
                _ => return Err(unsupported("Unknown LinDist3Flow cone")),
            })
        })
        .collect()
}

// Check b - A x against each physical row block independently of the solver's
// reported residual. Row and column coordinates are per unit.
fn residual(program: &Program, x: &[f64]) -> Result<f64> {
    let mut slack = program.b.clone();
    for (col, value) in program.a.outer_iterator().zip(x) {
        for (row, a) in col.iter() {
            slack[row] -= a * value;
        }
    }
    if slack.iter().any(|s| !s.is_finite()) {
        return Err(failed("Nonfinite LinDist3Flow residual"));
    }
    let mut offset = 0;
    let mut worst = 0_f64;
    for cone in &program.cones {
        let s = &slack[offset..offset + cone.dimension()];
        let violation = match cone {
            Cone::Zero { .. } => s.iter().fold(0_f64, |m, v| m.max(v.abs())),
            Cone::Nonnegative { .. } => s.iter().fold(0_f64, |m, v| m.max(-v)),
            Cone::SecondOrder { .. } => s[1..].iter().fold(0_f64, |m, v| m.hypot(*v)) - s[0],
            _ => return Err(unsupported("Unknown LinDist3Flow cone")),
        };
        worst = worst.max(violation);
        offset += s.len();
    }
    Ok(worst)
}

fn solve(
    program: &Program,
    control: &Arc<SharedControl>,
    options: &LinearOptions,
) -> Result<clarabel::solver::DefaultSolution<f64>> {
    let settings = DefaultSettings {
        verbose: false,
        tol_gap_abs: options.tolerance,
        tol_gap_rel: options.tolerance,
        tol_feas: options.tolerance,
        max_iter: options.max_iterations,
        ..Default::default()
    };
    let mut solver = DefaultSolver::new(
        &sparse(&program.p),
        &program.q,
        &sparse(&program.a),
        &program.b,
        &cones(program)?,
        settings,
    )
    .map_err(|e| {
        invalid(format!(
            "Clarabel could not prepare this linear program. {e}"
        ))
    })?;
    let watcher = Arc::clone(control);
    let start = Instant::now();
    let interval = control.child("").min_interval();
    let mut last = None;
    solver.set_termination_callback(move |info: &DefaultInfo<f64>| {
        if watcher.should_stop().is_some() {
            return true;
        }
        let elapsed = start.elapsed();
        if last.is_some_and(|t| elapsed.saturating_sub(t) < interval) {
            return false;
        }
        last = Some(elapsed);
        watcher.emit(&SolveEvent::Iteration {
            iteration: info.iterations as usize,
            objective: info.cost_primal,
            primal_infeasibility: info.res_primal,
            dual_infeasibility: info.res_dual,
            barrier: info.mu,
            restoration: false,
            elapsed_s: elapsed.as_secs_f64(),
        }) == Flow::Stop
    });
    solver.solve();
    check_stop(control.should_stop())?;
    let output = solver.solution;
    let status = output.status;
    if status != SolverStatus::Solved {
        let code = match status {
            SolverStatus::PrimalInfeasible => ErrorCode::Infeasible,
            SolverStatus::DualInfeasible => ErrorCode::Unbounded,
            SolverStatus::CallbackTerminated => ErrorCode::Cancelled,
            _ => ErrorCode::NotConverged,
        };
        return Err(EngineError::new(
            code,
            format!(
                "Clarabel ended with {status:?} after {} iterations",
                output.iterations
            ),
        ));
    }
    if !output.obj_val.is_finite()
        || !output.r_prim.is_finite()
        || !output.r_dual.is_finite()
        || output.x.iter().chain(&output.z).any(|v| !v.is_finite())
    {
        return Err(failed("Clarabel returned nonfinite values"));
    }
    Ok(output)
}

fn labels(model: &Model, kind: Action) -> BTreeMap<&str, &str> {
    model
        .preparation()
        .actions
        .iter()
        .filter(|a| a.kind == kind)
        .filter_map(|a| {
            let (_, target) = a.target.as_deref()?.split_once('.')?;
            let (_, source) = a.source.split_once('.')?;
            Some((target, source))
        })
        .collect()
}

/// Match the prepared generator channels to their original typed owners.
/// An approximation may rename an inverter, but may never relax a requested bound.
fn owners(plan: &DispatchPlan, model: &Model, program: &Program) -> Result<Vec<ChannelId>> {
    let inverters = labels(model, Action::IbrApproximated);
    let mut expected: BTreeMap<_, _> = plan.bounds.iter().map(|b| (&b.target, b)).collect();
    let mut rows = vec![];
    for g in &program.canonical.preparation.devices.generators {
        let (kind, name) = match inverters.get(g.generator.as_str()) {
            Some(name) => (DeviceKind::Inverter, *name),
            None => (DeviceKind::Generator, g.generator.as_str()),
        };
        for (channel, c) in g.channels.iter().enumerate() {
            let id = ChannelId {
                kind,
                device: name.into(),
                channel,
            };
            let requested = expected
                .remove(&id)
                .ok_or_else(|| invalid(format!("Unexpected prepared channel {name}/{channel}")))?;
            if [c.active_min, c.active_max] != requested.active_w.map(Some)
                || [c.reactive_min, c.reactive_max] != requested.reactive_var.map(Some)
            {
                return Err(unsupported(format!(
                    "Preparation changed dispatch bounds on {name}/{channel}"
                )));
            }
            rows.push(id);
        }
    }
    if !expected.is_empty() {
        return Err(unsupported("Preparation lost a dispatch channel"));
    }
    Ok(rows)
}

fn project(
    solution: &LinDist3FlowOpfSolution,
    program: &Program,
    iterations: usize,
) -> Result<Point> {
    let model = solution.instance();
    let estimates = solution.values();
    let network = &program.canonical.preparation.network;
    let nodes = network
        .nodes
        .iter()
        .zip(&estimates.terminal_voltage_magnitude_squared)
        .map(|(n, v)| {
            if *v <= 0. {
                return Err(failed(format!(
                    "Nonpositive squared voltage at {}/{}",
                    n.node.bus, n.node.terminal
                )));
            }
            Ok(Node {
                bus: n.node.bus.clone(),
                terminal: n.node.terminal.clone(),
                voltage_v: v.sqrt(),
                angle_rad: None,
            })
        })
        .collect::<Result<Vec<_>>>()?;
    let switches = labels(model, Action::ClosedSwitchLowered);
    let mut conductors = vec![];
    let mut position = 0;
    for line in &network.lines {
        let (kind, name) = match switches.get(line.line.as_str()) {
            Some(source) => (Edge::Switch, *source),
            None => (Edge::Line, line.line.as_str()),
        };
        for (conductor, (&parent, &child)) in
            line.parent_nodes.iter().zip(&line.child_nodes).enumerate()
        {
            let p = estimates.line_active_power[position];
            let q = estimates.line_reactive_power[position];
            let port = |index: usize, sign: f64| {
                let n = &nodes[index];
                Port {
                    bus: n.bus.clone(),
                    terminal: n.terminal.clone(),
                    p_w: sign * p,
                    q_var: sign * q,
                    current_a: p.hypot(q) / n.voltage_v,
                }
            };
            let mut from = port(parent, 1.);
            let mut to = port(child, -1.);
            if line.reversed {
                std::mem::swap(&mut from, &mut to);
            }
            conductors.push(Conductor {
                kind,
                device: name.into(),
                conductor,
                from,
                to,
            });
            position += 1;
        }
    }
    Ok(Point {
        method: Method::LinDist3Flow,
        iterations,
        source_kw: estimates.source_active_power.iter().sum::<f64>() / 1000.,
        line_losses_w: None,
        nodes,
        conductors,
    })
}

impl DispatchPlan {
    /// Solve one immutable dispatch problem. Never carry a point from a
    /// different network into the AC comparison.
    pub fn linear(&self, options: &LinearOptions, control: SolveControl) -> Result<LinearStudy> {
        if !(1e-12..=1e-4).contains(&options.tolerance) || options.max_iterations == 0 {
            return Err(EngineError::new(
                ErrorCode::OutOfRange,
                "Use a Clarabel tolerance between 1e-12 and 1e-4 and a positive iteration limit",
            ));
        }
        let control = control.into_shared();
        phase(&control, "Baseline AC power flow")?;
        let baseline = self.ac_check(&self.baseline(), control.child("Baseline"));
        phase(&control, "Prepare LinDist3Flow")?;
        let model = Arc::new(prepare(self, &baseline, options)?);
        let program = assemble(&model, LinDist3FlowStandardFormOptions::per_unit(1000.))
            .map_err(|e| unsupported(e.to_string()))?;
        let ids = owners(self, &model, &program)?;
        phase(&control, "Clarabel")?;
        let optimum = solve(&program, &control, options)?;
        let scaled_violation = residual(&program, &optimum.x)?;
        if scaled_violation > 10. * options.tolerance {
            return Err(failed(format!(
                "The linear point violates its scaled constraints by {scaled_violation:.3e}"
            )));
        }
        let values = decode(&program, &optimum.x).map_err(|e| invalid(e.to_string()))?;
        let dispatch = ids
            .into_iter()
            .enumerate()
            .map(|(i, target)| Injection {
                target,
                active_w: values.generator_active_power[i],
                reactive_var: values.generator_reactive_power[i],
            })
            .collect::<Vec<_>>();
        let solution =
            LinDist3FlowOpfSolution::new(model, Termination::Converged, values, optimum.obj_val)
                .map_err(|e| invalid(e.to_string()))?;
        let estimate = project(&solution, &program, optimum.iterations as usize)?;
        let multipliers = optimum
            .z
            .iter()
            .zip(&program.scaling.row_scale)
            .map(|(z, s)| z * s)
            .collect();
        phase(&control, "AC check at fixed setpoints")?;
        let checked = self.ac_check(&dispatch, control.child("AC check"));
        check_stop(control.should_stop())?;
        Ok(LinearStudy {
            baseline,
            estimate,
            dispatch,
            checked,
            solution,
            program,
            multipliers,
            primal_residual: optimum.r_prim,
            dual_residual: optimum.r_dual,
            scaled_violation,
        })
    }
}
