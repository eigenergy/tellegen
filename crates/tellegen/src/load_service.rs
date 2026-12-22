//! Explicit load-service optimization. A positive active load may be curtailed
//! continuously. Fixed injections, shunts and branch transfers never become loads.
use std::collections::BTreeMap;

use powerio::{BalancedNetwork, PioValue};
use powerio_matrix::PreparedObjective;
use powerio_prob::DcOpfInstance;
use serde::{Deserialize, Serialize};

use super::*;
use crate::error::{coded, WithCode};

/// An ordinary economic OPF can price unserved load. The diagnostic instead
/// minimizes its physical amount, regardless of the declared generation cost.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "mode", rename_all = "snake_case", deny_unknown_fields)]
pub enum LoadServicePolicy {
    MinimumUnserved,
    Priced { cost_per_mwh: f64 },
}

impl LoadServicePolicy {
    pub(crate) fn validate(self) -> Result<(), EngineError> {
        if let Self::Priced { cost_per_mwh } = self {
            if !cost_per_mwh.is_finite() || cost_per_mwh <= 0.0 {
                return Err(coded(
                    ErrorCode::InvalidRequest,
                    "cost_per_mwh must be finite and positive",
                ));
            }
        }
        Ok(())
    }

    pub(crate) fn coefficient(self) -> f64 {
        match self {
            Self::MinimumUnserved => 1.0,
            Self::Priced { cost_per_mwh } => cost_per_mwh,
        }
    }

    pub(crate) fn minimum(self) -> bool {
        matches!(self, Self::MinimumUnserved)
    }
}

/// Active and reactive curtailable power, in the network's working per unit.
/// A common fraction of service at a bus preserves the loads' power factors.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Load {
    pub p: f64,
    pub q: f64,
}

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct BusShedding {
    pub bus: usize,
    pub unserved_mw: f64,
}

/// Strength of the numerical claim under the stated physics and objective.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Qualification {
    Minimum,
    EconomicOptimum,
    FeasiblePoint,
    Relaxation,
}

#[derive(Debug, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct LoadServiceResult {
    pub formulation: Problem,
    pub policy: LoadServicePolicy,
    pub qualification: Qualification,
    pub requested_mw: f64,
    pub served_mw: f64,
    pub unserved_mw: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lower_bound_mw: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub generation_cost_per_hour: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shedding_cost_per_hour: Option<f64>,
    pub buses: Vec<BusShedding>,
    pub diagnostics: Vec<SolveDiagnostic>,
}

struct Demand {
    loads: BTreeMap<usize, Load>,
    base: f64,
    isolated: Option<SolveDiagnostic>,
}

impl Demand {
    fn new(net: &BalancedNetwork) -> Self {
        let mut loads = BTreeMap::<usize, Load>::new();
        for load in net.loads().iter().filter(|l| l.in_service && l.p > 0.0) {
            let demand = loads.entry(load.bus.0).or_default();
            demand.p += load.p / net.per_unit_base();
            demand.q += load.q / net.per_unit_base();
        }
        Self {
            loads,
            base: net.base_mva(),
            isolated: crate::model::islands::stated_isolated_demand(net),
        }
    }

    fn align(&self, ids: &[usize]) -> Vec<Load> {
        ids.iter()
            .map(|id| self.loads.get(id).copied().unwrap_or_default())
            .collect()
    }

    #[allow(clippy::too_many_arguments)]
    fn report(
        &self,
        formulation: Problem,
        policy: LoadServicePolicy,
        qualification: Qualification,
        ids: &[usize],
        shed_pu: &[f64],
        mut diagnostics: Vec<SolveDiagnostic>,
        cost: Option<f64>,
        dual_mw: Option<f64>,
    ) -> LoadServiceResult {
        let mut requested_mw = 0.0;
        let mut buses = Vec::new();
        let mut add = |id, shed: f64| {
            let cap = self.loads.get(&id).copied().unwrap_or_default().p.max(0.0) * self.base;
            requested_mw += cap;
            let unserved_mw = (shed * self.base).clamp(0.0, cap);
            if unserved_mw > 0.0 {
                buses.push(BusShedding {
                    bus: id,
                    unserved_mw,
                });
            }
        };
        for (&id, &shed) in ids.iter().zip(shed_pu) {
            add(id, shed);
        }
        diagnostics.extend(self.isolated.clone());
        let mut isolated_mw = 0.0;
        for finding in diagnostics
            .iter()
            .filter(|d| d.code == "island_deenergized")
        {
            for &bus in &finding.buses {
                let shed = self.loads.get(&bus).copied().unwrap_or_default().p.max(0.0);
                isolated_mw += shed * self.base;
                add(bus, shed);
            }
        }
        buses.sort_by_key(|b| b.bus);
        let unserved_mw: f64 = buses.iter().map(|b| b.unserved_mw).sum();
        LoadServiceResult {
            formulation,
            policy,
            qualification,
            requested_mw,
            served_mw: requested_mw - unserved_mw,
            unserved_mw,
            lower_bound_mw: dual_mw.map(|dual| (isolated_mw + dual).max(0.0)),
            generation_cost_per_hour: cost,
            shedding_cost_per_hour: (!policy.minimum()).then(|| unserved_mw * policy.coefficient()),
            buses,
            diagnostics,
        }
    }
}

fn dc_service(
    instance: &DcOpfInstance,
    req: &SolveRequest,
    policy: LoadServicePolicy,
) -> Result<LoadServiceResult, EngineError> {
    crate::dc_formula::validate_instance(instance, req.branch_susceptance_formula)
        .code(ErrorCode::InvalidRequest)?;
    let mut req = req.clone();
    let edited;
    let instance = if req.edits.deltas.is_empty() && req.edits.rates.is_empty() {
        instance
    } else {
        let changes = std::mem::take(&mut req.edits);
        let net = crate::network_edit::edited_network(instance.network(), &changes)?;
        edited = instance
            .clone()
            .with_network(net)
            .code(ErrorCode::InvalidInput)?;
        &edited
    };
    let net = instance.network();
    let demand = Demand::new(net);
    let mut model = if req.formulation == Problem::DcPf {
        // Use the power flow's generator-hosted references, angle window,
        // and unrated-branch preparation before locking scheduled generation.
        DcNetwork::from_network_with_formula(net, instance.branch_susceptance_formula())
    } else {
        DcNetwork::from_instance(instance)
    }
    .code(ErrorCode::InvalidInput)?;
    // A PF fixes injections outside its reference buses. Only the balancing
    // generators may move when this question originates from a power flow.
    if req.formulation == Problem::DcPf {
        for (gen, row) in model.gen_source_rows.iter().enumerate() {
            if !model.ref_buses.contains(&model.gen_bus[gen]) {
                let row = row.ok_or_else(|| {
                    coded(ErrorCode::Unsupported, "PF generator has no source row")
                })?;
                let power = net.generators()[row].pg / net.per_unit_base();
                model.gmin[gen] = model.gmin[gen].max(power);
                model.gmax[gen] = model.gmax[gen].min(power);
                model.generator_capability_active[gen] = true;
            }
        }
    }
    let loads = demand.align(&model.bus_ids);
    model.service_caps = Some(loads.iter().map(|l| l.p.max(0.0)).collect());
    model.allow_shed = true;
    model.c_shed.fill(policy.coefficient() * model.base_mva);
    let generation_cost = model.objective == PreparedObjective::NetworkGeneratorCost;
    req.formulation = Problem::DcOpf;
    model.service_only_objective = policy.minimum();
    let (model, sol) = dispatch_dc(model, &req, None)?;
    let cost = generation_cost.then(|| {
        sol.pg
            .iter()
            .enumerate()
            .map(|(i, &pg)| model.generator_cost(i, pg))
            .sum()
    });
    let qualification = if !sol.optimal {
        Qualification::FeasiblePoint
    } else if policy.minimum() {
        Qualification::Minimum
    } else {
        Qualification::EconomicOptimum
    };
    Ok(demand.report(
        Problem::DcOpf,
        policy,
        qualification,
        &model.bus_ids,
        &sol.psh,
        model.diagnostics,
        cost,
        (policy.minimum() && sol.optimal).then_some(sol.dual_objective),
    ))
}

pub(crate) fn read_request(
    request_json: &str,
) -> Result<(SolveRequest, Option<crate::settings::ResolvedSettings>), EngineError> {
    let mut value: serde_json::Value =
        serde_json::from_str(request_json).code(ErrorCode::InvalidRequest)?;
    let settings = value.as_object_mut().and_then(|v| v.remove("settings"));
    if settings.is_some()
        && ["limits", "start", "branch_susceptance_formula"]
            .iter()
            .any(|key| value.get(key).is_some())
    {
        return Err(coded(
            ErrorCode::InvalidRequest,
            "Provide resolved settings or individual solver options once per request",
        ));
    }
    let mut req: SolveRequest = serde_json::from_value(value).code(ErrorCode::InvalidRequest)?;
    if let Some(settings) = settings {
        let overrides = serde_json::from_value(settings).code(ErrorCode::InvalidRequest)?;
        let resolved = crate::settings::resolve(
            &crate::settings::SettingsRequest::new(req.formulation.into())
                .with_overrides(overrides),
        )
        .code(ErrorCode::InvalidRequest)?;
        if req.formulation == Problem::AcPf {
            let ac =
                crate::settings::ac_options(&resolved.effective).code(ErrorCode::InvalidRequest)?;
            if !ac.enforce_q_limits {
                return Err(coded(
                    ErrorCode::Unsupported,
                    "AC load service requires generator reactive limits",
                ));
            }
            if ac.reference_policy == crate::AcPfReferencePolicy::Stated {
                return Err(coded(
                    ErrorCode::Unsupported,
                    "AC load service designates island references; it does not take the stated reference policy",
                ));
            }
        }
        crate::settings::apply_balanced_settings(&mut req, &resolved)?;
        return Ok((req, Some(resolved)));
    }
    Ok((req, None))
}

/// Optimize service using the requested physics and the original instance's
/// physical limits. Errors retain the solver's classification and never imply
/// an amount of unserved demand.
pub fn optimize_json(
    module_json: &str,
    request_json: &str,
    policy_json: &str,
) -> Result<String, EngineError> {
    let policy: LoadServicePolicy =
        serde_json::from_str(policy_json).code(ErrorCode::InvalidRequest)?;
    policy.validate()?;
    let (req, settings) = read_request(request_json)?;
    if let Some(options) = settings.filter(|_| req.formulation == Problem::Acopf) {
        let ac =
            crate::settings::acopf_options(&options.effective).code(ErrorCode::InvalidRequest)?;
        if ac.soft.is_some()
            || !matches!(ac.start, None | Some(OpfStart::Case {}))
            || ac.limits.is_some()
            || ac.objective.is_some()
            || ac.accuracy.is_some()
            || ac.recovery.is_some()
            || ac.time_limit_s.is_some()
        {
            return Err(coded(
                ErrorCode::Unsupported,
                "load service requires hard AC limits and the case starting point with default controls",
            ));
        }
    }
    #[cfg(feature = "sensitivity")]
    if !req.sensitivities.is_empty() {
        return Err(coded(
            ErrorCode::Unsupported,
            "load-service optimization does not compute sensitivities",
        ));
    }
    let value = crate::ir::deserialize_module(module_json)
        .code(ErrorCode::InvalidInput)?
        .into_value();
    let result = match (value, req.formulation) {
        (PioValue::BalancedNetwork(net), Problem::DcOpf | Problem::DcPf) => {
            let instance = DcOpfInstance::from_network(net)
                .code(ErrorCode::InvalidInput)?
                .with_branch_susceptance_formula(
                    req.branch_susceptance_formula.unwrap_or_default().into(),
                );
            dc_service(&instance, &req, policy)?
        }
        (PioValue::DcPfInstance(pf), Problem::DcPf) => {
            let canonical = powerio_prob::DcPfInstance::from_network(pf.network().clone())
                .code(ErrorCode::InvalidInput)?;
            if canonical.specifications() != pf.specifications()
                || pf.hvdc_treatment() != canonical.hvdc_treatment()
            {
                return Err(coded(ErrorCode::Unsupported, "DC power-flow diagnosis requires network-derived injections and the modeled fixed HVDC treatment"));
            }
            let instance = DcOpfInstance::from_network(pf.network().clone())
                .code(ErrorCode::InvalidInput)?
                .with_branch_susceptance_formula(pf.branch_susceptance_formula());
            dc_service(&instance, &req, policy)?
        }
        (PioValue::DcOpfInstance(instance), Problem::DcOpf) => dc_service(&instance, &req, policy)?,
        #[cfg(any(feature = "conic", feature = "acopf"))]
        (PioValue::BalancedNetwork(net), Problem::Acopf | Problem::Socwr | Problem::AcPf) => {
            ac_network_service(net, &req, policy)?
        }
        #[cfg(feature = "acopf")]
        (PioValue::AcPfInstance(instance), Problem::AcPf) => pf_service(&instance, &req, policy)?,
        #[cfg(any(feature = "conic", feature = "acopf"))]
        (PioValue::AcOpfInstance(instance), Problem::Acopf | Problem::Socwr) => {
            ac_instance_service(instance, &req, policy, None)?
        }
        (value, formulation) => {
            return Err(coded(
                ErrorCode::Unsupported,
                format!(
                    "This build has no matching load-service optimizer for {formulation:?} on {}",
                    value.type_name()
                ),
            ))
        }
    };
    serde_json::to_string(&result).code(ErrorCode::Internal)
}

#[cfg(any(feature = "conic", feature = "acopf"))]
fn ac_network_service(
    net: BalancedNetwork,
    req: &SolveRequest,
    policy: LoadServicePolicy,
) -> Result<LoadServiceResult, EngineError> {
    if req.formulation == Problem::AcPf {
        #[cfg(not(feature = "acopf"))]
        return Err(coded(
            ErrorCode::Unsupported,
            "AC power-flow diagnosis needs the nonlinear AC optimizer in this build",
        ));
        #[cfg(feature = "acopf")]
        {
            // Use the same PowerIO specifications as ordinary AC PF. Retain
            // fixed generator schedules, voltage setpoints and balancing buses.
            let instance =
                crate::model::AcNetwork::infer_pf_instance(net).code(ErrorCode::InvalidInput)?;
            return pf_service(&instance, req, policy);
        }
    }
    let instance = powerio_prob::AcOpfInstance::from_network(net).code(ErrorCode::InvalidInput)?;
    ac_instance_service(instance, req, policy, None)
}

#[cfg(feature = "acopf")]
fn pf_service(
    pf: &powerio_prob::AcPfInstance,
    req: &SolveRequest,
    policy: LoadServicePolicy,
) -> Result<LoadServiceResult, EngineError> {
    // A customized injection is not equivalent to the network's generator
    // schedule. Refuse a translation that would silently change the case.
    let canonical = crate::model::AcNetwork::infer_pf_instance(pf.network().clone())
        .code(ErrorCode::InvalidInput)?;
    if canonical.specifications() != pf.specifications()
        || canonical.hvdc_treatment() != pf.hvdc_treatment()
    {
        return Err(coded(ErrorCode::Unsupported, "AC power-flow diagnosis requires network-derived bus specifications; this case has custom boundary conditions"));
    }
    let model = crate::model::AcNetwork::from_pf_instance(pf).code(ErrorCode::InvalidInput)?;
    let run = |start| -> Result<_, EngineError> {
        let (instance, pv) = pf_optimizer(pf, &model, start)?;
        let mut report = ac_instance_service(instance, req, policy, Some(&pv))?;
        // References were already assigned when constructing the optimizer.
        report.diagnostics.splice(
            0..0,
            model
                .diagnostics
                .iter()
                .filter(|d| d.code == "island_reference_designated")
                .cloned(),
        );
        Ok(report)
    };
    match run(req.start) {
        Err(e) if req.start == PowerFlowStart::Case && e.code == ErrorCode::NotConverged => {
            run(PowerFlowStart::Flat)
        }
        result => result,
    }
}

#[cfg(feature = "acopf")]
fn pf_optimizer(
    instance: &powerio_prob::AcPfInstance,
    pf: &crate::model::AcNetwork,
    start: PowerFlowStart,
) -> Result<(powerio_prob::AcOpfInstance, BTreeMap<usize, f64>), EngineError> {
    use powerio::AcBusSpecification;
    let mut net = instance.network().clone();
    let slacks: std::collections::HashSet<_> = pf.slacks.iter().copied().collect();
    let mut controls = BTreeMap::new();
    for (dense, id) in pf.bus_ids.iter().enumerate() {
        let kind = if slacks.contains(&dense) {
            powerio::BusType::Ref
        } else if pf.pf_pv[dense] {
            powerio::BusType::Pv
        } else {
            powerio::BusType::Pq
        };
        controls.insert(*id, (kind, pf.vm_set[dense]));
    }
    let mut pv = BTreeMap::new();
    for bus in net.buses_mut() {
        if let Some(&(kind, vm)) = controls.get(&bus.id.0) {
            // Set the selected slack before constructing the OPF instance.
            // Demoting an offline or redundant reference alone can leave none.
            bus.kind = kind;
            if kind == powerio::BusType::Ref {
                bus.vmin = bus.vmin.max(vm);
                bus.vmax = bus.vmax.min(vm);
            } else if kind == powerio::BusType::Pv {
                pv.insert(bus.id.0, vm);
            }
        }
    }
    let mut regulated = vec![false; pf.bus_ids.len()];
    for (&bus, &enabled) in pf.gen_bus.iter().zip(&pf.gen_regulating) {
        regulated[bus] |= enabled;
    }
    let generators = net.generators_mut();
    for (i, &id) in pf.gen_ids.iter().enumerate() {
        let g = &mut generators[id - 1];
        let kind = controls[&pf.bus_ids[pf.gen_bus[i]]].0;
        if kind != powerio::BusType::Ref {
            g.pmin = g.pmin.max(g.pg);
            g.pmax = g.pmax.min(g.pg);
        }
        // A slack without a regulator must balance its island within the
        // physical limits. Elsewhere keep fixed outputs in source units.
        let fixed_q =
            !g.voltage_regulation_on && (kind != powerio::BusType::Ref || regulated[pf.gen_bus[i]]);
        if kind == powerio::BusType::Pq || fixed_q {
            g.qmin = g.qmin.max(g.qg);
            g.qmax = g.qmax.min(g.qg);
        }
    }
    let mut magnitudes = Vec::with_capacity(net.buses().len());
    let mut angles = Vec::with_capacity(net.buses().len());
    let view = powerio_tx::IndexedNetwork::new(&net);
    for (bus, spec) in net.buses().iter().zip(instance.specifications()) {
        let (vm, va) = match start {
            PowerFlowStart::Flat => (
                match spec {
                    AcBusSpecification::Reference { vm, .. }
                    | AcBusSpecification::Pv { vm, .. } => *vm,
                    _ => 1.0,
                },
                0.0,
            ),
            PowerFlowStart::Case => {
                let point = instance.initial_point();
                (
                    point
                        .and_then(|p| p.bus_voltage_magnitude(bus.id))
                        .unwrap_or(bus.vm),
                    point
                        .and_then(|p| p.bus_voltage_angle(bus.id))
                        .unwrap_or_else(|| view.to_radians(bus.va)),
                )
            }
        };
        magnitudes.push(vm);
        angles.push(va);
    }
    let point = powerio_prob::BalancedOperatingPointBuilder::for_point(net.clone())
        .bus_voltage_magnitudes(magnitudes)
        .bus_voltage_angles(angles)
        .build_point()
        .code(ErrorCode::InvalidInput)?;
    let instance = powerio_prob::AcOpfInstance::from_network(net)
        .code(ErrorCode::InvalidInput)?
        .with_initial_point(point);
    Ok((instance, pv))
}

#[cfg(any(feature = "conic", feature = "acopf"))]
fn ac_instance_service(
    mut instance: powerio_prob::AcOpfInstance,
    req: &SolveRequest,
    policy: LoadServicePolicy,
    #[cfg_attr(not(feature = "acopf"), allow(unused_variables))] pv: Option<&BTreeMap<usize, f64>>,
) -> Result<LoadServiceResult, EngineError> {
    reject_limit_options(req, "AC load service")?;
    reject_linear_constraints(&req.constraints, "AC load service")?;
    crate::dc_formula::validate(req.formulation, req.branch_susceptance_formula)
        .code(ErrorCode::InvalidRequest)?;
    if req.formulation != Problem::AcPf {
        reject_case_start(req, "AC OPF")?;
    }
    if !req.edits.deltas.is_empty() || !req.edits.rates.is_empty() {
        let net = crate::network_edit::edited_network(instance.network(), &req.edits)?;
        instance = instance.with_network(net).code(ErrorCode::InvalidInput)?;
    }
    let demand = Demand::new(instance.network());
    match req.formulation {
        #[cfg(feature = "conic")]
        Problem::Socwr => {
            let model =
                crate::model::AcNetwork::from_instance(&instance).code(ErrorCode::InvalidInput)?;
            let loads = demand.align(&model.bus_ids);
            let (solution, shed, bound) =
                crate::problem::socwr_load_service(&model, &loads, policy)?;
            let cost = (model.objective == PreparedObjective::NetworkGeneratorCost)
                .then_some(solution.objective);
            Ok(demand.report(
                Problem::Socwr,
                policy,
                Qualification::Relaxation,
                &model.bus_ids,
                &shed,
                model.diagnostics,
                cost,
                bound,
            ))
        }
        #[cfg(feature = "acopf")]
        Problem::AcPf | Problem::Acopf => {
            let energized = crate::model::islands::energize(
                instance.network(),
                crate::model::islands::ReferencePolicy::Stated,
            );
            let diagnostics = energized.diagnostics.clone();
            if let Some(net) = energized.into_network() {
                instance = instance.with_network(net).code(ErrorCode::InvalidInput)?;
            }
            let solved = crate::model::solve_ac_load_service(&instance, policy, &demand.loads, pv)
                .map_err(|e| coded(ac_opf_failure_code(&e, None), e))?;
            let ids = solved
                .preparation
                .bus_ids
                .iter()
                .map(|id| id.0)
                .collect::<Vec<_>>();
            Ok(demand.report(
                Problem::Acopf,
                policy,
                Qualification::FeasiblePoint,
                &ids,
                &solved.service_shed_pu,
                diagnostics,
                solved.generation_cost,
                None,
            ))
        }
        _ => Err(coded(
            ErrorCode::Unsupported,
            "Matching AC optimizer is unavailable in this build",
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn short_capacity() -> BalancedNetwork {
        let mut net = crate::model::parse_matpower(crate::model::CASE3).unwrap();
        for g in net.generators_mut() {
            g.pmax = 40.0;
        }
        net
    }

    #[test]
    fn minimum_dc_shortfall_is_ten_mw_and_strict_case_stays_infeasible() {
        let instance = DcOpfInstance::from_network(short_capacity()).unwrap();
        let req = SolveRequest::default();
        let result = dc_service(&instance, &req, LoadServicePolicy::MinimumUnserved).unwrap();
        assert_eq!(result.qualification, Qualification::Minimum);
        assert!((result.requested_mw - 90.0).abs() < 1e-7);
        assert!((result.unserved_mw - 10.0).abs() < 1e-5);
        assert!((result.lower_bound_mw.unwrap() - 10.0).abs() < 1e-5);
        assert_eq!(result.buses[0].bus, 2);
        assert_eq!(result.shedding_cost_per_hour, None);
        assert_eq!(
            solve_instance_output(&instance, &req).unwrap_err().code,
            ErrorCode::Infeasible
        );
    }

    #[test]
    fn priced_shedding_can_trade_supply_for_money() {
        let instance = DcOpfInstance::from_network(short_capacity()).unwrap();
        let result = dc_service(
            &instance,
            &SolveRequest::default(),
            LoadServicePolicy::Priced { cost_per_mwh: 0.01 },
        )
        .unwrap();
        assert!(result.unserved_mw > 10.1);
        assert!((result.shedding_cost_per_hour.unwrap() - 0.01 * result.unserved_mw).abs() < 1e-10);
        assert!(result.generation_cost_per_hour.is_some());
        assert!(result.lower_bound_mw.is_none());
    }

    #[test]
    fn demand_edits_preserve_fixed_injections_and_physical_requested_mw() {
        let mut net = crate::model::parse_matpower(crate::model::CASE3).unwrap();
        net.loads_mut()
            .insert(0, powerio::Load::new(powerio::BusId(2), -40.0, 0.0));
        net.loads_mut()
            .insert(1, powerio::Load::new(powerio::BusId(2), 10.0, 0.0));
        for generator in net.generators_mut() {
            generator.pmin = 0.0;
        }
        let instance = DcOpfInstance::from_network(net).unwrap();
        for (delta, requested) in [(30.0, 130.0), (-54.0, 46.0)] {
            let mut req = SolveRequest::default();
            req.edits.deltas.insert(2.into(), delta);
            let result = dc_service(&instance, &req, LoadServicePolicy::MinimumUnserved).unwrap();
            assert!((result.requested_mw - requested).abs() < 1e-7, "{result:?}");
        }
    }

    #[test]
    fn adding_positive_demand_to_a_net_exporting_bus_preserves_its_injection() {
        let mut net = crate::model::parse_matpower(crate::model::CASE3).unwrap();
        net.loads_mut()
            .push(powerio::Load::new(powerio::BusId(3), -40.0, 0.0));
        let mut req = SolveRequest::default();
        req.edits.deltas.insert(3.into(), 30.0);
        #[cfg(feature = "sensitivity")]
        {
            let pf = SolveRequest {
                formulation: Problem::AcPf,
                ..req.clone()
            };
            solve_network_output(&net, &pf).unwrap();
        }
        let instance = DcOpfInstance::from_network(net).unwrap();
        solve_instance_output(&instance, &req).unwrap();
        let report = dc_service(&instance, &req, LoadServicePolicy::MinimumUnserved).unwrap();
        assert!((report.requested_mw - 120.0).abs() < 1e-7, "{report:?}");
        assert!(report.unserved_mw < 1e-5, "{report:?}");
    }

    #[cfg(feature = "acopf")]
    #[test]
    fn ac_pf_service_respects_fixed_q_at_a_mixed_bus_and_balances_an_all_fixed_slack() {
        let mut net = crate::model::parse_matpower(crate::model::CASE3QLIM).unwrap();
        let mut fixed = net.generators()[1].clone();
        fixed.uid = None;
        fixed.voltage_regulation_on = false;
        fixed.pg = 0.0;
        fixed.pmax = 0.0;
        net.generators_mut().push(fixed);
        let req = SolveRequest {
            formulation: Problem::AcPf,
            ..Default::default()
        };
        let served = |net| {
            ac_network_service(net, &req, LoadServicePolicy::MinimumUnserved)
                .unwrap()
                .served_mw
        };
        for slack_regulates in [true, false] {
            net.generators_mut()[0].voltage_regulation_on = slack_regulates;
            net.generators_mut()[2].qmin = -300.0;
            net.generators_mut()[2].qmax = 300.0;
            let wide = served(net.clone());
            net.generators_mut()[2].qmin = 0.0;
            net.generators_mut()[2].qmax = 0.0;
            let pinned = served(net.clone());
            assert!((wide - pinned).abs() < 1e-5);
            assert!((87.4..87.5).contains(&wide), "{wide}");
        }
    }

    #[cfg(feature = "acopf")]
    #[test]
    fn ac_pf_service_uses_physical_limits_at_an_all_fixed_slack() {
        let mut net = crate::model::parse_matpower(crate::model::CASE3QLIM).unwrap();
        net.generators_mut()[0].voltage_regulation_on = false;
        let mut second = net.generators()[0].clone();
        second.uid = None;
        second.pmax = 0.0;
        second.qmin = 0.0;
        second.qmax = 0.0;
        second.qg = -1.0;
        net.generators_mut().push(second);
        let req = SolveRequest {
            formulation: Problem::AcPf,
            ..Default::default()
        };
        let report = ac_network_service(net, &req, LoadServicePolicy::MinimumUnserved).unwrap();
        assert!((87.4..87.5).contains(&report.served_mw), "{report:?}");
    }

    #[cfg(feature = "acopf")]
    #[test]
    fn ac_pf_service_releases_a_pv_voltage_at_the_reactive_ceiling() {
        let case = crate::model::CASE3QLIM
            .replace("1.05", "0.98")
            .replace("1.1 0.9", "1.1 0.7");
        let mut net = crate::model::parse_matpower(&case).unwrap();
        let req = SolveRequest {
            formulation: Problem::AcPf,
            ..Default::default()
        };
        #[cfg(feature = "sensitivity")]
        {
            let strict = solve_network_output(&net, &req).unwrap().response;
            let vm = strict.vm.unwrap();
            assert!((vm[1].value - 0.95262935).abs() < 1e-6);
            assert!(strict.flows.unwrap().iter().all(|flow| flow.loading < 0.44));
        }
        let full =
            ac_network_service(net.clone(), &req, LoadServicePolicy::MinimumUnserved).unwrap();
        assert!(full.unserved_mw < 1e-5, "{full:?}");
        net.generators_mut()[0].pmax = 40.0;
        let partial = ac_network_service(net, &req, LoadServicePolicy::MinimumUnserved).unwrap();
        assert!((10.0..15.0).contains(&partial.unserved_mw), "{partial:?}");
        assert_eq!(partial.qualification, Qualification::FeasiblePoint);
    }

    #[cfg(feature = "acopf")]
    #[test]
    fn ac_pf_service_keeps_the_power_flows_jumper_charging_treatment() {
        let case = "function mpc = jumper_service
mpc.version = '2';
mpc.baseMVA = 100;
mpc.bus = [
1 3 0 0 0 0 1 1 0 230 1 1.1 0.9;
2 1 30 0 0 0 1 1 0 230 1 1.1 0.9;
];
mpc.gen = [1 30 0 20 -2 1 100 1 200 0 0 0 0 0 0 0 0 0 0 0 0;];
mpc.branch = [1 2 0 0.000009 1 250 250 250 0 0 1 -360 360;];
mpc.gencost = [2 0 0 2 1 0;];";
        let net = crate::model::parse_matpower(case).unwrap();
        let req = SolveRequest {
            formulation: Problem::AcPf,
            ..Default::default()
        };
        let result = ac_network_service(net, &req, LoadServicePolicy::MinimumUnserved).unwrap();
        assert!(result.unserved_mw < 1e-5, "{result:?}");
    }

    #[test]
    fn fixed_injection_diagnosis_keeps_non_slack_generator_schedule() {
        let mut net = crate::model::parse_matpower(crate::model::CASE3).unwrap();
        net.generators_mut()[0].pmax = 40.0;
        net.generators_mut()[1].pg = 20.0;
        let module =
            crate::ir::serialize_module(&powerio::PioModule::new(PioValue::BalancedNetwork(net)))
                .unwrap();
        let policy = r#"{"mode":"minimum_unserved"}"#;
        let pf: serde_json::Value = serde_json::from_str(
            &optimize_json(&module, r#"{"formulation":"dcpf"}"#, policy).unwrap(),
        )
        .unwrap();
        let opf: serde_json::Value = serde_json::from_str(
            &optimize_json(&module, r#"{"formulation":"dcopf"}"#, policy).unwrap(),
        )
        .unwrap();
        assert!((pf["unserved_mw"].as_f64().unwrap() - 30.0).abs() < 1e-5);
        assert!(opf["unserved_mw"].as_f64().unwrap() < 1e-5);
        #[cfg(feature = "acopf")]
        {
            let ac: serde_json::Value = serde_json::from_str(
                &optimize_json(&module, r#"{"formulation":"acpf"}"#, policy).unwrap(),
            )
            .unwrap();
            assert!(
                (30.0..32.0).contains(&ac["unserved_mw"].as_f64().unwrap()),
                "{ac}"
            );
        }
        #[cfg(not(feature = "acopf"))]
        assert_eq!(
            optimize_json(&module, r#"{"formulation":"acpf"}"#, policy)
                .unwrap_err()
                .code,
            ErrorCode::Unsupported
        );
    }

    #[test]
    fn overgeneration_can_still_be_infeasible_with_all_demand_curtailable() {
        let mut net = short_capacity();
        for g in net.generators_mut() {
            g.pmin = 55.0;
            g.pmax = 80.0;
        }
        let instance = DcOpfInstance::from_network(net).unwrap();
        assert_eq!(
            dc_service(
                &instance,
                &SolveRequest::default(),
                LoadServicePolicy::MinimumUnserved
            )
            .unwrap_err()
            .code,
            ErrorCode::Infeasible
        );
    }

    #[test]
    fn unsupplied_island_is_included_once() {
        let net = crate::model::parse_matpower(crate::model::CASE_ISLANDS).unwrap();
        let instance = DcOpfInstance::from_network(net).unwrap();
        let result = dc_service(
            &instance,
            &SolveRequest::default(),
            LoadServicePolicy::MinimumUnserved,
        )
        .unwrap();
        assert!((result.unserved_mw - 20.0).abs() < 1e-5, "{result:?}");
        let d = result
            .diagnostics
            .iter()
            .find(|d| d.code == "island_deenergized")
            .unwrap();
        assert_eq!(d.unserved_mw, Some(20.0));
    }

    #[test]
    fn dc_pf_diagnosis_keeps_the_generator_hosted_balancing_bus() {
        let mut net = crate::model::parse_matpower(crate::model::CASE3).unwrap();
        net.generators_mut()[0].in_service = false;
        let instance = DcOpfInstance::from_network(net).unwrap();
        let req = SolveRequest {
            formulation: Problem::DcPf,
            ..Default::default()
        };
        let report = dc_service(&instance, &req, LoadServicePolicy::MinimumUnserved).unwrap();
        assert!(report.unserved_mw < 1e-5, "{report:?}");
        assert!(report
            .diagnostics
            .iter()
            .any(|d| d.code == "island_reference_designated" && d.buses == [3]));
    }

    #[cfg(feature = "acopf")]
    #[test]
    fn ac_pf_diagnosis_preserves_designated_and_redundant_references() {
        let req = SolveRequest {
            formulation: Problem::AcPf,
            ..Default::default()
        };
        let policy = LoadServicePolicy::MinimumUnserved;
        let mut offline = crate::model::parse_matpower(crate::model::CASE3).unwrap();
        offline.generators_mut()[0].in_service = false;
        let report = ac_network_service(offline, &req, policy).unwrap();
        assert!(report.unserved_mw < 1e-5, "{report:?}");
        assert!(report
            .diagnostics
            .iter()
            .any(|d| d.code == "island_reference_designated" && d.buses == [3]));

        let islands = crate::model::parse_matpower(crate::model::CASE_ISLANDS).unwrap();
        let report = ac_network_service(islands, &req, policy).unwrap();
        assert!((report.unserved_mw - 20.0).abs() < 1e-5, "{report:?}");
        assert!(report
            .diagnostics
            .iter()
            .any(|d| d.code == "island_reference_designated" && d.buses == [6]));

        let mut two_references = crate::model::parse_matpower(crate::model::CASE3).unwrap();
        two_references.buses_mut()[2].kind = powerio::BusType::Ref;
        two_references.generators_mut()[0].pmax = 40.0;
        two_references.generators_mut()[1].pg = 20.0;
        let report = ac_network_service(two_references, &req, policy).unwrap();
        assert!((30.0..32.0).contains(&report.unserved_mw), "{report:?}");
    }

    #[test]
    fn explicitly_isolated_active_demand_contributes_to_requested_and_unserved_mw() {
        let mut net = crate::model::parse_matpower(crate::model::CASE_ISLANDS).unwrap();
        net.buses_mut()[6].kind = powerio::BusType::Isolated;
        let instance = DcOpfInstance::from_network(net).unwrap();
        let report = dc_service(
            &instance,
            &Default::default(),
            LoadServicePolicy::MinimumUnserved,
        )
        .unwrap();
        assert!((report.requested_mw - 120.0).abs() < 1e-5, "{report:?}");
        assert!((report.unserved_mw - 20.0).abs() < 1e-5, "{report:?}");
        assert!((report.lower_bound_mw.unwrap() - 20.0).abs() < 1e-5);
        assert!(report
            .buses
            .iter()
            .any(|bus| bus.bus == 7 && (bus.unserved_mw - 15.0).abs() < 1e-7));
    }

    #[cfg(all(feature = "conic", feature = "acopf"))]
    #[test]
    fn synthetic_conic_line_rating_cannot_certify_ac_curtailment() {
        let case = "function mpc = unrated
mpc.version = '2';
mpc.baseMVA = 100;
mpc.bus = [
1 3 0 0 0 0 1 1 0 230 1 1.01 0.99;
2 1 30 0 0 0 1 1 0 230 1 1.01 0.99;
];
mpc.gen = [
1 0 0 300 -300 1 100 1 250 0 0 0 0 0 0 0 0 0 0 0 0;
2 0 0 300 -300 1 100 1 0 0 0 0 0 0 0 0 0 0 0 0 0;
];
mpc.branch = [1 2 0 1 0 0 0 0 0 0 1 -1 1;];
mpc.gencost = [2 0 0 2 1 0;2 0 0 2 1 0;];";
        let net = crate::model::parse_matpower(case).unwrap();
        let instance = powerio_prob::AcOpfInstance::from_network(net).unwrap();
        let mut constraints = instance.constraints().clone();
        constraints.angle_bounds = powerio_prob::ConstraintSelection::None;
        let instance = instance.with_constraints(constraints);
        let solve = |formulation| {
            ac_instance_service(
                instance.clone(),
                &SolveRequest {
                    formulation,
                    ..Default::default()
                },
                LoadServicePolicy::MinimumUnserved,
                None,
            )
            .unwrap()
        };
        let conic = solve(Problem::Socwr);
        assert!((27.0..28.0).contains(&conic.unserved_mw), "{conic:?}");
        assert_eq!(conic.lower_bound_mw, None);
        assert!(solve(Problem::Acopf).unserved_mw < 1e-5);
    }

    fn zero_rated_feeder() -> BalancedNetwork {
        let mut net = crate::model::parse_matpower(crate::model::CASE3).unwrap();
        // Bus 2's 90 MW can arrive only over the branch with a stated zero rating.
        net.branches_mut().pop();
        net.branches_mut()[0].rate_a = 0.0;
        net.branches_mut()[1].uid = Some("rated-line".into());
        for generator in net.generators_mut() {
            generator.pmin = 0.0;
        }
        net
    }

    #[test]
    fn lazy_dc_service_enforces_a_selected_zero_rating() {
        let instance = DcOpfInstance::from_network(zero_rated_feeder()).unwrap();
        let lazy = Some(LazyLimits {
            near_binding: 0.98,
            max_rounds: 20,
        });
        for (thermal, lazy, expected) in [
            (ThermalLimits::All, None, 90.0),
            (ThermalLimits::Rated, lazy.clone(), 90.0),
            (ThermalLimits::Branches(vec![2.into()]), lazy, 0.0),
        ] {
            let req = SolveRequest {
                limits: Some(LimitOptions {
                    thermal,
                    lazy,
                    ..Default::default()
                }),
                ..Default::default()
            };
            let report = dc_service(&instance, &req, LoadServicePolicy::MinimumUnserved).unwrap();
            assert!((report.unserved_mw - expected).abs() < 1e-5, "{report:?}");
            assert!((report.lower_bound_mw.unwrap() - expected).abs() < 1e-5);
        }
    }

    #[cfg(all(feature = "conic", feature = "acopf"))]
    #[test]
    fn zero_conic_line_rating_only_withholds_the_ac_bound_when_selected() {
        let net = zero_rated_feeder();
        let instance = powerio_prob::AcOpfInstance::from_network(net).unwrap();
        let solve = |instance: &powerio_prob::AcOpfInstance, formulation| {
            ac_instance_service(
                instance.clone(),
                &SolveRequest {
                    formulation,
                    ..Default::default()
                },
                LoadServicePolicy::MinimumUnserved,
                None,
            )
            .unwrap()
        };
        let conic = solve(&instance, Problem::Socwr);
        assert!((conic.unserved_mw - 90.0).abs() < 1e-5, "{conic:?}");
        let ac = solve(&instance, Problem::Acopf);
        assert!((ac.unserved_mw - 90.0).abs() < 1e-5, "{ac:?}");
        assert_eq!(conic.lower_bound_mw, None);

        let mut constraints = instance.constraints().clone();
        constraints.thermal_limits =
            powerio_prob::ConstraintSelection::Only(vec!["rated-line".into()]);
        let conic = solve(&instance.with_constraints(constraints), Problem::Socwr);
        assert!(conic.unserved_mw < 1e-5, "{conic:?}");
        assert!(conic.lower_bound_mw.unwrap() < 1e-5, "{conic:?}");
    }

    #[cfg(all(feature = "conic", feature = "acopf"))]
    #[test]
    fn ac_checks_service_and_conic_relaxation_bounds_it() {
        let net = short_capacity();
        let req = |formulation| SolveRequest {
            formulation,
            ..Default::default()
        };
        let conic = ac_network_service(
            net.clone(),
            &req(Problem::Socwr),
            LoadServicePolicy::MinimumUnserved,
        )
        .unwrap();
        let ac = ac_network_service(
            net,
            &req(Problem::Acopf),
            LoadServicePolicy::MinimumUnserved,
        )
        .unwrap();
        assert_eq!(conic.qualification, Qualification::Relaxation);
        assert_eq!(ac.qualification, Qualification::FeasiblePoint);
        assert!((10.0..15.0).contains(&ac.unserved_mw), "{ac:?}");
        assert!(conic.lower_bound_mw.unwrap() <= ac.unserved_mw + 1e-4);
        assert!(ac.lower_bound_mw.is_none());
    }
}
