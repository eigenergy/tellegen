//! AC network data in the vectorized pi-model admittance form. Carries per-branch
//! series and shunt admittance with transformer tap and phase shift, the per-bus
//! shunt, the real and reactive demand, and the generator injection aggregated to
//! buses — everything the polar AC power flow and its voltage sensitivities read,
//! plus the per-generator bounds and costs the conic OPF optimizes. Built from a
//! powerio `BalancedNetwork` exactly as [`DcNetwork`](super::DcNetwork) is. Gated with the
//! faer paths behind `sensitivity`.

use std::collections::BTreeMap;

use powerio::{BalancedNetwork, LoadVoltageModel};
use powerio_matrix::matrix::YbusParts;
#[cfg(feature = "conic")]
use powerio_matrix::PreparedObjective;
use powerio_matrix::{
    build_ac_opf_preparation, calc_prepared_bus_specifications, AcBranchData, AcOpfAssemblyOptions,
    PreparedAcBusSpecification, Units,
};
use powerio_prob::{AcOpfInstance, AcPfInstance};
use powerio_tx::{calc_dense_island_labels, HvdcTreatment};

use super::islands::{energize, ReferencePolicy};
use super::load_voltage::LoadTerm;
use super::{
    hvdc_diagnostics, network_ids, source_position_ids, uids_for_source_rows,
    validate_energized_network, HvdcLines,
};
#[cfg(feature = "conic")]
use super::{reject_unsupported_active_elements, validate_canonical_identity, PiecewiseCost};
use crate::api::SolveDiagnostic;

/// Tellegen's CATS stability policy: a near-ideal jumper, a branch with
/// `|z|^2` at most this, keeps its series admittance but loses its terminal
/// charging (PowerIO's `AcBranchData::clear_jumper_charging`).
pub(super) const JUMPER_IMPEDANCE_SQUARED: f64 = 1.0e-10;

/// AC network data in the vectorized pi-model admittance form.
///
/// The branch columns are PowerIO's [`AcBranchData`]: each branch's pi-model
/// block comes from `AcBranchData::calc_branch_admittance`, its terminal flows
/// from `AcBranchData::calc_branch_flows`, and [`AcNetwork::ybus`] is the bus
/// admittance matrix `Y` of the same preparation
/// (`AcOpfPreparation::calc_admittance_matrix`). The net injection at bus `i`
/// is `S_i = V_i · conj((Y V)_i)`, equal to `(pg_i − pd_i) + j(qg_i − qd_i)`.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub(crate) struct AcNetwork {
    /// Buses and branches after filtering (in-service, non-isolated).
    pub n: usize,
    pub m: usize,
    /// PowerIO's AC branch columns in active branch order: endpoints in dense
    /// bus space, series admittance `g + j b`, per-terminal charging, tap
    /// magnitude and phase shift (radians). A literal zero-impedance row is
    /// rejected at model construction; a tiny but nonzero impedance keeps its
    /// true, correspondingly large admittance, and a near-ideal jumper has its
    /// terminal charging cleared.
    pub branches: AcBranchData,
    /// Per-unit apparent-power thermal limit per branch (`rate_a`; a large sentinel
    /// stands in for an unlimited `rate_a == 0` branch). The conic OPF caps each
    /// branch's `|S|` at this with a second-order cone.
    pub rate_a: Vec<f64>,
    /// Whether the source states an equipment rating (excludes numerical sentinels).
    pub(crate) thermal_rated: Vec<bool>,
    /// Per-branch voltage-angle-difference bounds (radians): `va_from − va_to ∈
    /// [angmin, angmax]`, as PowerIO prepares them: its PowerModels pad replaces a
    /// side the source leaves unset or unconstrained (shared with the DC model). The AC
    /// OPF enforces these as linear inequalities; the conic SOCWR maps them onto the
    /// W-space products `wr`/`wi`.
    #[cfg(feature = "conic")]
    pub angmin: Vec<f64>,
    #[cfg(feature = "conic")]
    pub angmax: Vec<f64>,
    /// Per-bus shunt admittance (per unit): conductance `gs`, susceptance `bs`.
    /// The SOCWR relaxation reads them; the power flow reads them through
    /// [`AcNetwork::ybus`], whose diagonal PowerIO stamps from the same shunts.
    #[cfg_attr(not(feature = "conic"), allow(dead_code))]
    pub gs: Vec<f64>,
    #[cfg_attr(not(feature = "conic"), allow(dead_code))]
    pub bs: Vec<f64>,
    /// Per-bus real and reactive demand (per unit).
    pub pd: Vec<f64>,
    pub qd: Vec<f64>,
    /// Per-bus aggregated scheduled generation (per unit), the power flow operating
    /// point.
    pub pg: Vec<f64>,
    pub qg: Vec<f64>,
    /// Generator count.
    pub k: usize,
    /// Bus each generator injects at, dense index.
    pub gen_bus: Vec<usize>,
    /// Per-unit schedules before aggregation and local voltage control flags,
    /// indexed by the same active generator columns as `gen_bus`.
    pub gen_pg: Vec<f64>,
    pub gen_qg: Vec<f64>,
    pub gen_regulating: Vec<bool>,
    /// Fixed HVDC injections (dense bus, P, Q) in pu, separate from generator
    /// schedules and editable load even on buses where P or Q is recovered.
    fixed_injections: Vec<(usize, f64, f64)>,
    /// Per-unit generator real and reactive output bounds, per generator. The
    /// conic OPF optimizes over these; the power flow uses the per-bus aggregates.
    #[cfg(feature = "conic")]
    pub pmin: Vec<f64>,
    #[cfg(feature = "conic")]
    pub pmax: Vec<f64>,
    pub qmin: Vec<f64>,
    pub qmax: Vec<f64>,
    /// Per-unit generation cost `cq[g] pg² + cl[g] pg + cc[g]` per generator.
    #[cfg(feature = "conic")]
    pub cq: Vec<f64>,
    #[cfg(feature = "conic")]
    pub cl: Vec<f64>,
    #[cfg(feature = "conic")]
    pub cc: Vec<f64>,
    /// Exact convex piecewise linear costs aligned with generator columns.
    #[cfg(feature = "conic")]
    pub(crate) piecewise_costs: Vec<Option<PiecewiseCost>>,
    /// Dense generator index -> original source generator id.
    pub gen_ids: Vec<usize>,
    /// Per-bus voltage magnitude bounds, and the per-bus magnitude setpoint: the
    /// regulating generator's voltage setpoint (`vg`) at PV and slack buses, the bus
    /// voltage elsewhere. The power flow holds PV/slack magnitudes at this value; it also
    /// seeds the flat start.
    #[cfg(feature = "conic")]
    pub vm_min: Vec<f64>,
    #[cfg(feature = "conic")]
    pub vm_max: Vec<f64>,
    pub vm_set: Vec<f64>,
    /// Slack buses, dense indices: one per island in order of each island's
    /// first bus, which holds its island's angle reference, then any further
    /// references [`Self::hold_every_reference`] added. Each absorbs the
    /// power balance at its bus.
    pub slacks: Vec<usize>,
    /// Reference angle (radians) of each slack, in `slacks` order. The AC power
    /// flow holds each slack at its angle and reports the other angles of its
    /// island against it. Zero unless an AC power flow instance states another
    /// reference angle at that slack.
    pub(crate) va_slacks: Vec<f64>,
    /// The references beyond the first in their island, dense, with the angle
    /// each states (radians, on the same footing as `va_slacks`). The
    /// `designate` policy holds them as PV (or PQ) buses; the `stated` policy
    /// makes each a slack at its stated voltage and angle.
    pub(crate) extra_references: Vec<(usize, f64)>,
    /// Stored bus voltage state in dense order, magnitude (per unit) and angle
    /// (radians): the case's bus values, star buses included where the lowering
    /// carries them, overridden by an instance's initial point. The AC power flow
    /// can start here instead of from a flat start.
    pub(crate) vm_case: Vec<f64>,
    pub(crate) va_case: Vec<f64>,
    /// Buses whose AC power flow magnitude is prescribed. The references are
    /// represented separately by `slacks`.
    pub(crate) pf_pv: Vec<bool>,
    /// Dense index -> original source id, as in [`DcNetwork`](super::DcNetwork).
    pub bus_ids: Vec<usize>,
    pub branch_ids: Vec<usize>,
    pub(crate) bus_source_rows: Vec<Option<usize>>,
    #[cfg(feature = "conic")]
    pub(crate) branch_sources: Option<Vec<powerio_matrix::AnalysisBranchSource>>,
    /// Dense index -> powerio row uid (`None` when the source network carried no
    /// uids), as in [`DcNetwork`](super::DcNetwork).
    pub bus_uids: Vec<Option<String>>,
    pub branch_uids: Vec<Option<String>>,
    /// System base power (MVA).
    pub base_mva: f64,
    /// Objective and active constraints compiled from the PowerIO instance.
    #[cfg(feature = "conic")]
    pub(crate) objective: PreparedObjective,
    #[cfg(feature = "conic")]
    pub(crate) voltage_bound_active: Vec<bool>,
    #[cfg(feature = "conic")]
    pub(crate) generator_capability_active: Vec<bool>,
    #[cfg(feature = "conic")]
    pub(crate) thermal_limit_active: Vec<bool>,
    #[cfg(feature = "conic")]
    pub(crate) angle_bound_active: Vec<bool>,
    /// An active generator names a different regulated bus. The SOCWR model
    /// ignores voltage-control actions; ACPF rejects this explicitly.
    pub has_remote_voltage_control: bool,
    /// How the model treated the network's islands, reported with the solve.
    pub(crate) diagnostics: Vec<SolveDiagnostic>,
    /// PowerIO's bus admittance matrix of the preparation the branch columns
    /// came from, in dense bus order with every diagonal stored. Read it
    /// through [`AcNetwork::ybus`].
    ybus: YbusParts,
    /// The voltage-dependent parts of the bus demand (ZIP constant-current and
    /// constant-impedance parts, exponential loads), added to `pd`/`qd` at the bus
    /// voltage: see [`AcNetwork::demand_at`]. Empty unless the AC power flow
    /// constructors ([`AcNetwork::from_network_pf`], [`AcNetwork::from_pf_instance`])
    /// met such a load; every other constructor refuses one. `pd`/`qd` then hold
    /// only the constant-power demand.
    pub(crate) load_terms: Vec<LoadTerm>,
}

/// One slack per island: the first of `references` in each island, in order of
/// each island's first bus. Every island holds a reference (PowerIO's
/// preparation refuses an ungrounded one). Later references in an island are
/// returned separately; the power flow types them by their generators. The
/// islands are PowerIO's dense labels over the prepared branch columns.
fn island_slacks(
    branches: &AcBranchData,
    n: usize,
    references: impl IntoIterator<Item = usize>,
) -> (Vec<usize>, Vec<usize>) {
    let island = calc_dense_island_labels(n, &branches.from_bus, &branches.to_bus);
    let count = island.iter().max().map_or(0, |&last| last + 1);
    let mut slack_of: Vec<Option<usize>> = vec![None; count];
    let mut extra = Vec::new();
    for bus in references {
        match &mut slack_of[island[bus]] {
            Some(_) => extra.push(bus),
            slot @ None => *slot = Some(bus),
        }
    }
    (slack_of.into_iter().flatten().collect(), extra)
}

/// Each of `extra` with its angle in `va` measured from its island's slack.
fn relative_to_slacks(
    branches: &AcBranchData,
    n: usize,
    slacks: &[usize],
    extra: &[usize],
    va: &[f64],
) -> Vec<(usize, f64)> {
    if extra.is_empty() {
        return Vec::new();
    }
    let island = calc_dense_island_labels(n, &branches.from_bus, &branches.to_bus);
    let mut slack_of = vec![None; island.iter().max().map_or(0, |&last| last + 1)];
    for &slack in slacks {
        slack_of[island[slack]] = Some(slack);
    }
    let finite = |value: f64| if value.is_finite() { value } else { 0.0 };
    extra
        .iter()
        .map(|&bus| {
            let reference = slack_of[island[bus]].map_or(0.0, |slack| finite(va[slack]));
            (bus, finite(va[bus]) - reference)
        })
        .collect()
}

/// Report the references beyond the first in their islands.
fn extra_reference_diagnostic(bus_ids: &[usize], extra: &[usize]) -> Option<SolveDiagnostic> {
    (!extra.is_empty()).then(|| SolveDiagnostic {
        unserved_mw: None,
        code: "island_extra_reference".to_owned(),
        message: format!(
            "{} reference bus(es) share an island with an earlier reference; the AC power \
             flow keeps one slack per island and holds these at their voltage magnitude",
            extra.len()
        ),
        buses: extra.iter().map(|&bus| bus_ids[bus]).collect(),
    })
}

/// Refuse a network with in-service voltage-dependent (ZIP or exponential) loads
/// for a `consumer` that holds every load at constant power.
#[cfg_attr(not(feature = "conic"), allow(dead_code))]
fn reject_voltage_dependent_loads(raw: &BalancedNetwork, consumer: &str) -> Result<(), String> {
    let count = raw
        .loads()
        .iter()
        .filter(|load| {
            load.in_service
                && !matches!(
                    load.voltage_model.as_ref(),
                    None | Some(LoadVoltageModel::ConstantPower)
                )
        })
        .count();
    if count > 0 {
        return Err(format!(
            "network contains {count} active voltage-dependent load(s) (ZIP or exponential); \
             {consumer} supports constant-power loads only. The AC power flow (acpf) solves \
             them at the bus voltage"
        ));
    }
    Ok(())
}

impl AcNetwork {
    /// Infer boundaries only after choosing a generator-backed reference for
    /// every supplied island. Retain the source network in the instance so a
    /// saved problem replays island diagnostics and terminal removals too.
    pub(crate) fn infer_pf_instance(raw: BalancedNetwork) -> powerio::Result<AcPfInstance> {
        let Some(assigned) = energize(&raw, ReferencePolicy::GeneratorHosted).into_network() else {
            return AcPfInstance::from_network(raw);
        };
        let mut source = raw.clone();
        for (bus, active) in source.buses_mut().iter_mut().zip(assigned.buses()) {
            // Keep even disconnected terminals in the source specifications.
            // The model removes each transfer once, when it drops the island.
            if active.kind != powerio::BusType::Isolated && bus.kind != active.kind {
                bus.kind = active.kind;
                if bus.kind == powerio::BusType::Ref {
                    bus.va = 0.;
                }
            }
        }
        let inferred = AcPfInstance::from_network(source)?;
        AcPfInstance::new(raw, inferred.specifications().to_vec())
    }

    /// Build the private AC power flow workspace from the supplied PowerIO
    /// instance. Boundary specifications, not inferred generator placement,
    /// determine the PQ, PV, and reference equations.
    pub fn from_pf_instance(instance: &AcPfInstance) -> Result<AcNetwork, String> {
        let raw = instance.network();
        let energized = energize(raw, ReferencePolicy::GeneratorHosted);
        let network = energized.network(raw);
        let mut model = Self::build(raw, network, HvdcLines::FixedInjection)?;
        // Recompute extra references below from the instance's boundaries.
        model.diagnostics = energized.diagnostics.clone();
        model
            .diagnostics
            .extend(hvdc_diagnostics(network, instance.hvdc_treatment()));
        model
            .diagnostics
            .extend(super::voltage_control_diagnostics(instance));
        if instance.specifications().len() != instance.network().buses().len() {
            return Err(format!(
                "AC power flow instance has {} bus specifications for {} buses",
                instance.specifications().len(),
                instance.network().buses().len()
            ));
        }

        // PowerIO converts each specification to per unit power and radian
        // angles over the instance network's own base and angle unit.
        let specifications = calc_prepared_bus_specifications(instance, Units::PerUnit)
            .map_err(|e| format!("{}: {e}", e.code().code))?;
        // Recover generation from the original prescribed net powers, then
        // apply only surviving transfers to the equations. Re-inferring the
        // specifications here would erase explicit PQ, PV and slack controls.
        let mut fixed = BTreeMap::new();
        if instance.hvdc_treatment() == HvdcTreatment::FixedInjection {
            for t in raw.calc_hvdc_injections().terminals {
                let (stated, active) = fixed.entry(t.bus.0).or_insert(((0., 0.), (0., 0.)));
                let (p, q) = (t.p / raw.per_unit_base(), t.q / raw.per_unit_base());
                stated.0 += p;
                stated.1 += q;
                if network.hvdc()[t.row].in_service {
                    active.0 += p;
                    active.1 += q;
                }
            }
        }
        model.pf_pv.fill(false);
        let mut references = Vec::new();
        let mut stated_va = vec![0.0; model.n];
        for (dense, &source_id) in model.bus_ids.iter().enumerate() {
            let Some(source_row) = model.bus_source_rows[dense] else {
                // PowerIO lowers each three-winding transformer to a star.
                // Its internal bus has zero net injection and no source row.
                model.pg[dense] = model.pd[dense];
                model.qg[dense] = model.qd[dense];
                continue;
            };
            if let Some(point) = instance.initial_point() {
                let bus = instance.network().buses()[source_row].id;
                if let Some(vm) = point.bus_voltage_magnitude(bus) {
                    model.vm_case[dense] = vm;
                }
                if let Some(va) = point.bus_voltage_angle(bus) {
                    model.va_case[dense] = va;
                }
            }
            let (mut pd, mut qd) = (model.pd[dense], model.qd[dense]);
            if let Some(&((p, q), (active_p, active_q))) = fixed.get(&source_id) {
                model.fixed_injections.push((dense, active_p, active_q));
                pd -= p;
                qd -= q;
            }
            match specifications[source_row] {
                PreparedAcBusSpecification::Pq { p, q } => {
                    model.pg[dense] = pd + p;
                    model.qg[dense] = qd + q;
                }
                PreparedAcBusSpecification::Pv { p, vm } => {
                    model.pg[dense] = pd + p;
                    model.vm_set[dense] = vm;
                    model.pf_pv[dense] = true;
                }
                PreparedAcBusSpecification::Reference { vm, va } => {
                    if !va.is_finite() {
                        return Err(format!(
                            "AC power flow reference bus {source_id} states a non-finite angle"
                        ));
                    }
                    references.push(dense);
                    model.vm_set[dense] = vm;
                    stated_va[dense] = va;
                }
                PreparedAcBusSpecification::Isolated => {
                    return Err(format!(
                        "isolated AC power flow bus {source_id} entered the analysis preparation"
                    ));
                }
                _ => {
                    return Err(format!(
                        "AC power flow bus {source_id} uses an unsupported specification"
                    ));
                }
            }
        }
        // The instance's reference specifications choose each island's slack. An
        // island whose stated references the preparation could not use keeps the
        // reference the model designated for it.
        let designated = std::mem::take(&mut model.slacks);
        let (stated, extra) = island_slacks(&model.branches, model.n, references.iter().copied());
        let (slacks, _) = island_slacks(
            &model.branches,
            model.n,
            stated.into_iter().chain(designated),
        );
        for &bus in &extra {
            // A further reference in an island holds its stated magnitude when a
            // generator there can supply the reactive power to do so.
            model.pf_pv[bus] = model.gen_bus.contains(&bus);
        }
        for &bus in &slacks {
            model.pf_pv[bus] = false;
        }
        // A typed instance specifies every bus, so it reports no demotion and no
        // designation of a reference it states; one inferred from its network
        // reports the repairs inference made.
        let is_ref = |id: &usize| references.iter().any(|&bus| model.bus_ids[bus] == *id);
        let inferred = model
            .diagnostics
            .iter()
            .any(|d| d.code.starts_with("island_reference"))
            && Self::infer_pf_instance(raw.clone())
                .is_ok_and(|own| own.specifications() == instance.specifications());
        model.diagnostics.retain_mut(|d| match d.code.as_str() {
            "island_reference_designated" => d.buses.iter().all(|id| {
                slacks.iter().any(|&bus| model.bus_ids[bus] == *id) && (inferred || !is_ref(id))
            }),
            "island_reference_demoted" => inferred,
            _ => true,
        });
        model
            .diagnostics
            .extend(extra_reference_diagnostic(&model.bus_ids, &extra));
        model.extra_references = extra.iter().map(|&bus| (bus, stated_va[bus])).collect();
        // Each slack holds its stated reference angle; a designated one holds zero.
        model.va_slacks = slacks.iter().map(|&bus| stated_va[bus]).collect();
        model.slacks = slacks;
        model.apply_pf_q_limits(instance.network())?;
        // The specifications state net injections against each load's stated power,
        // which `pg`/`qg` above recovered; the loads' voltage dependence comes last.
        model.attach_voltage_loads(network)?;
        Ok(model)
    }

    /// Build the private AC solver workspace from the supplied PowerIO
    /// instance, preserving its declared objective and constraint selections.
    #[cfg(feature = "conic")]
    pub fn from_instance(instance: &AcOpfInstance) -> Result<AcNetwork, String> {
        validate_canonical_identity(instance.network())?;
        let source = instance.network();
        let energized = energize(source, ReferencePolicy::Stated);
        let diagnostics = energized.diagnostics.clone();
        let adjusted = energized
            .into_network()
            .map(|network| instance.clone().with_network(network))
            .transpose()
            .map_err(|e| e.to_string())?;
        let instance = adjusted.as_ref().unwrap_or(instance);
        let raw = instance.network();
        super::reject_active_svcs(raw)?;
        reject_unsupported_active_elements(raw, HvdcLines::Reject)?;
        reject_voltage_dependent_loads(raw, "the SOCWR relaxation")?;
        let mut assembly = AcOpfAssemblyOptions::default();
        assembly.units = Units::PerUnit;
        assembly.skip_zero_impedance = false;
        assembly.synthesize_unrated_limits = true;
        let prep = build_ac_opf_preparation(instance, &assembly)
            .map_err(|e| format!("{}: {e}", e.code().code))?;
        let ybus = prep.calc_admittance_matrix();
        let n = prep.n_buses;
        let m = prep.n_branches();
        let k = prep.n_generators();
        if k == 0 {
            return Err("network has no in-service generators".to_owned());
        }
        for branch in 0..m {
            if !prep.branches.angle_bound_active[branch] {
                continue;
            }
            let min = prep.branches.angle_min[branch];
            let max = prep.branches.angle_max[branch];
            let covers_principal_circle =
                min <= -std::f64::consts::PI && max >= std::f64::consts::PI;
            if !covers_principal_circle
                && (min <= -std::f64::consts::FRAC_PI_2 || max >= std::f64::consts::FRAC_PI_2)
            {
                return Err(format!(
                    "SOCWR cannot represent active angle bounds [{min}, {max}] on branch {} outside (-pi/2, pi/2)",
                    prep.branches.identities[branch]
                ));
            }
        }

        let (bus_ids, branch_ids) = network_ids(
            source,
            raw,
            &prep.bus_ids,
            &prep.branches.analysis_rows,
            &prep.branches.analysis_sources,
            &prep.branches.to_bus,
        )?;
        let bus_uids =
            uids_for_source_rows(&prep.bus_source_rows, raw.buses(), |bus| &bus.uid, "bus")?;
        let branch_source_rows = super::branch_source_rows(&prep.branches.analysis_sources);
        let branch_uids = uids_for_source_rows(
            &branch_source_rows,
            raw.branches(),
            |branch| &branch.uid,
            "branch",
        )?;
        let gen_ids = source_position_ids(
            &prep.generators.source_rows,
            raw.generators().len(),
            "generator",
        )?;
        // SOCWR has no slack; the field keeps the power flow typing well formed.
        let (slacks, _) = island_slacks(&prep.branches, n, prep.reference_buses.iter().copied());
        // PowerIO's setpoints held inside each regulated bus's band, and its
        // bus totals of the scheduled generation.
        let vm_set = prep.calc_banded_vm_setpoints();
        let bus_of_gen = &prep.generators.bus_of_gen;
        let pg = powerio_matrix::calc_bus_totals(n, bus_of_gen, &prep.generators.pg);
        let qg = powerio_matrix::calc_bus_totals(n, bus_of_gen, &prep.generators.qg);
        let mut pf_pv = powerio_matrix::calc_bus_hosts(n, bus_of_gen);
        for &slack in &slacks {
            pf_pv[slack] = false;
        }
        let has_remote_voltage_control = raw.generators().iter().any(super::regulates_remote);

        Ok(AcNetwork {
            n,
            m,
            branches: prep.branches.clone(),
            rate_a: prep.branches.s_max.clone(),
            thermal_rated: super::stated_thermal_ratings(raw, &prep.branches.analysis_sources),
            angmin: prep.branches.angle_min.clone(),
            angmax: prep.branches.angle_max.clone(),
            gs: prep.buses.g_s.clone(),
            bs: prep.buses.b_s.clone(),
            pd: prep.buses.p_d.clone(),
            qd: prep.buses.q_d.clone(),
            pg,
            qg,
            k,
            gen_bus: prep.generators.bus_of_gen.clone(),
            gen_pg: prep.generators.pg.clone(),
            gen_qg: prep.generators.qg.clone(),
            gen_regulating: generator_regulation(raw, &gen_ids),
            fixed_injections: Vec::new(),
            pmin: prep.generators.pmin.clone(),
            pmax: prep.generators.pmax.clone(),
            qmin: prep.generators.qmin.clone(),
            qmax: prep.generators.qmax.clone(),
            cq: prep.generators.q.iter().map(|value| value / 2.0).collect(),
            cl: prep.generators.c.clone(),
            cc: prep.generators.c0.clone(),
            piecewise_costs: prep
                .generators
                .piecewise_linear
                .clone()
                .into_iter()
                .map(|cost| cost.map(PiecewiseCost::from_prepared))
                .collect(),
            gen_ids,
            vm_min: prep.buses.vm_min.clone(),
            vm_max: prep.buses.vm_max.clone(),
            vm_set,
            va_slacks: vec![0.0; slacks.len()],
            extra_references: Vec::new(),
            slacks,
            vm_case: prep.buses.initial_vm.clone(),
            va_case: prep.buses.initial_va.clone(),
            pf_pv,
            bus_ids,
            branch_ids,
            bus_source_rows: prep.bus_source_rows.clone(),
            branch_sources: Some(prep.branches.analysis_sources.clone()),
            bus_uids,
            branch_uids,
            base_mva: prep.base_mva,
            objective: prep.objective,
            voltage_bound_active: prep.buses.voltage_bound_active.clone(),
            generator_capability_active: prep.generators.capability_active.clone(),
            thermal_limit_active: prep.branches.thermal_limit_active.clone(),
            angle_bound_active: prep.branches.angle_bound_active.clone(),
            has_remote_voltage_control,
            diagnostics,
            load_terms: Vec::new(),
            ybus,
        })
    }

    /// Whether an active angle selection produces a nonredundant convex row
    /// in W space. Bounds spanning the whole principal angle circle are exact
    /// no-ops; narrower bounds outside ±pi/2 are rejected at construction.
    #[cfg(feature = "conic")]
    pub(crate) fn conic_angle_bound_active(&self, branch: usize) -> bool {
        self.angle_bound_active[branch]
            && !(self.angmin[branch] <= -std::f64::consts::PI
                && self.angmax[branch] >= std::f64::consts::PI)
    }

    /// Evaluate one declared generator cost at `power` in per unit.
    #[cfg(feature = "conic")]
    pub(crate) fn generator_cost(&self, generator: usize, power: f64) -> f64 {
        self.piecewise_costs[generator].as_ref().map_or_else(
            || self.cq[generator] * power * power + self.cl[generator] * power + self.cc[generator],
            |cost| cost.evaluate(power),
        )
    }

    /// Build the AC model from a parsed powerio `BalancedNetwork`, reading its
    /// nodal and generator data from PowerIO's preparation of a `powerio-prob`
    /// [`AcOpfInstance`](powerio_prob::AcOpfInstance) over the network as
    /// given (per unit, radians, filtered, densely indexed): per-unit demand,
    /// generator PQ bounds and scheduled output, voltage bands and setpoints. The
    /// instance owns the complete complex pi model and preserves its quadratic
    /// or convex piecewise linear objective, including per-terminal charging and
    /// 3-winding star lowering, and its angle bounds carry PowerIO's
    /// PowerModels pad. Tellegen layers only its `rate_a == 0` cone sentinel
    /// on top.
    ///
    /// The AC preparation has no HVDC term, so a network with an in-service HVDC
    /// line is rejected here; [`Self::from_pf_instance`] carries such lines.
    ///
    /// The conic relaxation and the other consumers of this model hold every load at
    /// constant power, so a network with an in-service voltage-dependent (ZIP or
    /// exponential) load is refused here; [`Self::from_network_pf`] carries such
    /// loads for the AC power flow.
    #[cfg_attr(not(feature = "conic"), allow(dead_code))]
    pub fn from_network(raw: &BalancedNetwork) -> Result<AcNetwork, String> {
        reject_voltage_dependent_loads(raw, "the SOCWR relaxation")?;
        Self::from_network_with(raw, HvdcLines::Reject)
    }

    /// As [`Self::from_network`] for the AC power flow, which solves voltage-dependent
    /// (ZIP and exponential) loads exactly: see [`Self::attach_voltage_loads`].
    pub fn from_network_pf(raw: &BalancedNetwork) -> Result<AcNetwork, String> {
        let energized = energize(raw, ReferencePolicy::GeneratorHosted);
        let mut model = Self::from_network_with(raw, HvdcLines::Reject)?;
        model.apply_pf_q_limits(raw)?;
        model.attach_voltage_loads(energized.network(raw))?;
        Ok(model)
    }

    /// Hold every stated reference as a slack at its stated voltage and angle,
    /// as the `stated` reference policy solves: each further reference in an
    /// island absorbs the power balance at its own bus instead of holding its
    /// magnitude as a PV bus.
    pub(crate) fn hold_every_reference(&mut self) {
        for (bus, va) in std::mem::take(&mut self.extra_references) {
            self.pf_pv[bus] = false;
            self.slacks.push(bus);
            self.va_slacks.push(va);
        }
        // Nothing is designated, demoted or set aside under `stated`.
        self.diagnostics.retain(|d| {
            !matches!(
                d.code.as_str(),
                "island_extra_reference"
                    | "island_reference_designated"
                    | "island_reference_demoted"
            )
        });
    }

    /// Only regulating units can supply a PV bus's variable reactive output.
    /// On a slack without a regulator, dispatch splits the residual equally.
    fn apply_pf_q_limits(&mut self, raw: &BalancedNetwork) -> Result<(), String> {
        for (i, &id) in self.gen_ids.iter().enumerate() {
            let (lo, hi) = (self.qmin[i], self.qmax[i]);
            if !(lo <= hi && lo < f64::INFINITY && hi > f64::NEG_INFINITY) {
                return Err(format!(
                    "generator {id} has invalid reactive limits [{lo}, {hi}] pu"
                ));
            }
            let generator = &raw.generators()[id - 1];
            if !generator.voltage_regulation_on {
                let q = generator.qg / raw.per_unit_base();
                if !q.is_finite() {
                    return Err(format!("generator {id} has a non-finite reactive schedule"));
                }
                self.qmin[i] = q;
                self.qmax[i] = q;
            }
        }
        Ok(())
    }

    /// Carry `network`'s in-service voltage-dependent loads as voltage-dependent
    /// demand. The preparation aggregated each load's stated power into `pd`/`qd`;
    /// this replaces it by the load's constant-power part and records its
    /// voltage-dependent parts in [`Self::load_terms`]. A network with constant-power
    /// loads only leaves the model untouched.
    pub(crate) fn attach_voltage_loads(&mut self, network: &BalancedNetwork) -> Result<(), String> {
        if super::load_voltage::voltage_dependent(network).is_empty() {
            return Ok(());
        }
        let dense: BTreeMap<usize, usize> = self
            .bus_ids
            .iter()
            .enumerate()
            .map(|(dense, &id)| (id, dense))
            .collect();
        let scale = 1.0 / network.per_unit_base();
        let (shift, terms) = super::load_voltage::attach(network, &dense, scale)?;
        for (bus, (dp, dq)) in shift {
            self.pd[bus] += dp;
            self.qd[bus] += dq;
        }
        self.load_terms = terms;
        self.diagnostics
            .extend(super::load_voltage::diagnostic(network, &dense));
        Ok(())
    }

    /// Net demand at the voltage magnitudes `vm` (per unit). Add each load's
    /// voltage-dependent terms to constant demand and subtract fixed HVDC injections.
    pub(crate) fn demand_at(&self, vm: &[f64]) -> (Vec<f64>, Vec<f64>) {
        let mut pd = self.pd.clone();
        let mut qd = self.qd.clone();
        for &(bus, p, q) in &self.fixed_injections {
            pd[bus] -= p;
            qd[bus] -= q;
        }
        for term in &self.load_terms {
            let (value, _) = term.eval(vm[term.bus]);
            if term.reactive {
                qd[term.bus] += value;
            } else {
                pd[term.bus] += value;
            }
        }
        (pd, qd)
    }

    /// The active demand at `bus` with every load at its nominal voltage: the
    /// constant-power part plus each active term's coefficient.
    pub(crate) fn nominal_pd(&self, bus: usize) -> f64 {
        self.pd[bus]
            + self
                .load_terms
                .iter()
                .filter(|t| t.bus == bus && !t.reactive)
                .map(|t| t.coefficient)
                .sum::<f64>()
    }

    fn from_network_with(raw: &BalancedNetwork, hvdc: HvdcLines) -> Result<AcNetwork, String> {
        // A network's references count only where they host an in-service
        // generator, the rule PowerIO normalization applies.
        let energized = energize(raw, ReferencePolicy::GeneratorHosted);
        let mut model = Self::build(raw, energized.network(raw), hvdc)?;
        let mut diagnostics = energized.diagnostics;
        diagnostics.append(&mut model.diagnostics);
        model.diagnostics = diagnostics;
        Ok(model)
    }

    fn build(
        source: &BalancedNetwork,
        raw: &BalancedNetwork,
        hvdc: HvdcLines,
    ) -> Result<AcNetwork, String> {
        let has_remote_voltage_control = raw.generators().iter().any(super::regulates_remote);
        super::reject_active_svcs(raw)?;
        validate_energized_network(source, raw, hvdc)?;

        // PowerIO prepares the caller's network as given, so the
        // preparation's bus ids and source rows index the caller's tables.
        let instance = AcOpfInstance::from_network(raw.clone()).map_err(|e| e.to_string())?;
        let mut assembly = AcOpfAssemblyOptions::default();
        assembly.units = Units::PerUnit;
        // Omitting a zero impedance row would also omit its topology and
        // terminal charging. Fail closed instead of returning a plausible
        // solve for a different network.
        assembly.skip_zero_impedance = false;
        let mut prep = build_ac_opf_preparation(&instance, &assembly)
            .map_err(|e| format!("{}: {e}", e.code().code))?;
        // Detailed substation cases use near-ideal jumper rows. Retain their
        // physical series admittance but clear terminal charging, matching
        // Tellegen's established CATS stability policy. PowerIO edits the
        // columns before it stamps Y_bus, so the matrix, the branch flows and
        // the formulations all read the same branches.
        prep.branches
            .clear_jumper_charging(JUMPER_IMPEDANCE_SQUARED);
        let ybus = prep.calc_admittance_matrix();

        let n = prep.n_buses;
        let m = prep.n_branches();
        let k = prep.n_generators();
        if k == 0 {
            return Err("network has no in-service generators".into());
        }
        let (bus_ids, branch_ids) = network_ids(
            source,
            raw,
            &prep.bus_ids,
            &prep.branches.analysis_rows,
            &prep.branches.analysis_sources,
            &prep.branches.to_bus,
        )?;
        let bus_uids =
            uids_for_source_rows(&prep.bus_source_rows, raw.buses(), |bus| &bus.uid, "bus")?;
        let branch_uids = uids_for_source_rows(
            &super::branch_source_rows(&prep.branches.analysis_sources),
            raw.branches(),
            |branch| &branch.uid,
            "branch",
        )?;
        let gen_ids = source_position_ids(
            &prep.generators.source_rows,
            raw.generators().len(),
            "generator",
        )?;

        // PowerIO's setpoints held inside each regulated bus's band.
        let vm_set = prep.calc_banded_vm_setpoints();
        let (slacks, extra) =
            island_slacks(&prep.branches, n, prep.reference_buses.iter().copied());
        let diagnostics: Vec<SolveDiagnostic> = extra_reference_diagnostic(&bus_ids, &extra)
            .into_iter()
            .collect();
        // Slacks here hold angle zero, so a further reference states its stored
        // angle relative to its island's slack.
        let extra_references =
            relative_to_slacks(&prep.branches, n, &slacks, &extra, &prep.buses.initial_va);

        // Move the complete PowerIO problem columns out of the one-shot
        // preparation. Its bus shunts already include folded self-loop pi
        // stamps, and its active branch columns carry canonical per-terminal
        // charging.
        let buses = prep.buses;
        let generators = prep.generators;
        let branches = prep.branches;
        let bus_source_rows = prep.bus_source_rows.clone();
        #[cfg(feature = "conic")]
        let objective = prep.objective;
        #[cfg(feature = "conic")]
        let voltage_bound_active = buses.voltage_bound_active.clone();
        #[cfg(feature = "conic")]
        let generator_capability_active = generators.capability_active.clone();
        #[cfg(feature = "conic")]
        let thermal_limit_active = branches.thermal_limit_active.clone();
        #[cfg(feature = "conic")]
        let angle_bound_active = branches.angle_bound_active.clone();
        debug_assert_eq!(n, buses.p_d.len());
        debug_assert_eq!(m, branches.g.len());
        debug_assert_eq!(k, generators.q.len());

        let pd = buses.p_d;
        let qd = buses.q_d;
        let gs = buses.g_s;
        let bs = buses.b_s;
        #[cfg(feature = "conic")]
        let vm_min = buses.vm_min;
        #[cfg(feature = "conic")]
        let vm_max = buses.vm_max;
        let vm_case = buses.initial_vm;
        let va_case = buses.initial_va;

        let thermal_rated = branches
            .s_max
            .iter()
            .map(|rate| rate.is_finite() && *rate > 0.0)
            .collect();
        let rate_a = branches
            .s_max
            .iter()
            .map(|&rate| if rate > 0.0 { rate } else { 1.0e3 })
            .collect();
        // PowerIO's PowerModels pad, as the preparation selected it.
        #[cfg(feature = "conic")]
        let angmin = branches.angle_min.clone();
        #[cfg(feature = "conic")]
        let angmax = branches.angle_max.clone();

        // Per-bus scheduled generation for power flow, plus generator-space bounds
        // and costs for SOCWR. PowerIO states the quadratic as `0.5*q*p^2`.
        let gen_bus = generators.bus_of_gen;
        let pg = powerio_matrix::calc_bus_totals(n, &gen_bus, &generators.pg);
        let qg = powerio_matrix::calc_bus_totals(n, &gen_bus, &generators.qg);
        let pf_pv = powerio_matrix::calc_bus_hosts(n, &gen_bus);
        #[cfg(feature = "conic")]
        let cq = generators.q.into_iter().map(|value| value / 2.0).collect();
        #[cfg(feature = "conic")]
        let cl = generators.c;
        #[cfg(feature = "conic")]
        let cc = generators.c0;
        #[cfg(feature = "conic")]
        let piecewise_costs = generators
            .piecewise_linear
            .into_iter()
            .map(|cost| cost.map(PiecewiseCost::from_prepared))
            .collect();
        #[cfg(feature = "conic")]
        let pmin = generators.pmin;
        #[cfg(feature = "conic")]
        let pmax = generators.pmax;
        let qmin = generators.qmin;
        let qmax = generators.qmax;

        Ok(AcNetwork {
            n,
            m,
            branches,
            rate_a,
            thermal_rated,
            #[cfg(feature = "conic")]
            angmin,
            #[cfg(feature = "conic")]
            angmax,
            gs,
            bs,
            pd,
            qd,
            pg,
            qg,
            k,
            gen_bus,
            gen_pg: generators.pg,
            gen_qg: generators.qg,
            gen_regulating: generator_regulation(raw, &gen_ids),
            fixed_injections: Vec::new(),
            #[cfg(feature = "conic")]
            pmin,
            #[cfg(feature = "conic")]
            pmax,
            qmin,
            qmax,
            #[cfg(feature = "conic")]
            cq,
            #[cfg(feature = "conic")]
            cl,
            #[cfg(feature = "conic")]
            cc,
            #[cfg(feature = "conic")]
            piecewise_costs,
            gen_ids,
            #[cfg(feature = "conic")]
            vm_min,
            #[cfg(feature = "conic")]
            vm_max,
            vm_set,
            va_slacks: vec![0.0; slacks.len()],
            extra_references,
            slacks,
            vm_case,
            va_case,
            pf_pv,
            bus_ids,
            branch_ids,
            bus_source_rows,
            #[cfg(feature = "conic")]
            branch_sources: None,
            bus_uids,
            branch_uids,
            base_mva: raw.base_mva(),
            #[cfg(feature = "conic")]
            objective,
            #[cfg(feature = "conic")]
            voltage_bound_active,
            #[cfg(feature = "conic")]
            generator_capability_active,
            #[cfg(feature = "conic")]
            thermal_limit_active,
            #[cfg(feature = "conic")]
            angle_bound_active,
            has_remote_voltage_control,
            diagnostics,
            load_terms: Vec::new(),
            ybus,
        })
    }

    /// PowerIO's bus admittance matrix `Y = G + jB` of this model's
    /// preparation (`calc_admittance_matrix`), in dense bus order with every
    /// diagonal position stored: each branch column stamps its
    /// `AcBranchData::calc_branch_admittance` block and the bus shunt lands on
    /// the diagonal.
    pub fn ybus(&self) -> &YbusParts {
        &self.ybus
    }
}

fn generator_regulation(raw: &BalancedNetwork, ids: &[usize]) -> Vec<bool> {
    ids.iter()
        .map(|&id| {
            raw.generators()
                .get(id - 1)
                .is_none_or(|g| g.voltage_regulation_on)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::CASE3;

    fn approx(a: f64, b: f64) {
        assert!((a - b).abs() < 1e-6, "expected {b}, got {a}");
    }

    #[test]
    #[cfg(feature = "conic")]
    fn typed_instance_objective_and_constraint_masks_reach_the_workspace() {
        use powerio_prob::{ActiveConstraints, ConstraintSelection, Objective};

        let mut network = crate::model::parse_matpower(CASE3).expect("parse case3");
        network.generators_mut()[0].uid = Some("generator-a".into());
        network.branches_mut()[0].uid = Some("line-a".into());
        let mut constraints = ActiveConstraints::default();
        constraints.voltage_bounds = ConstraintSelection::Only(vec!["2".into()]);
        constraints.generator_capability = ConstraintSelection::None;
        constraints.thermal_limits = ConstraintSelection::Only(vec!["line-a".into()]);
        constraints.angle_bounds = ConstraintSelection::None;
        let instance = AcOpfInstance::from_network(network)
            .expect("instance")
            .with_objective(Objective::none())
            .with_constraints(constraints);

        let model = AcNetwork::from_instance(&instance).expect("workspace");
        assert_eq!(model.objective, PreparedObjective::Feasibility);
        assert_eq!(model.voltage_bound_active, vec![false, true, false]);
        assert_eq!(model.generator_capability_active, vec![false, false]);
        assert_eq!(model.thermal_limit_active, vec![true, false, false]);
        assert_eq!(model.angle_bound_active, vec![false, false, false]);
        assert!(model.cq.iter().all(|value| *value == 0.0));
        assert!(model.cl.iter().all(|value| *value == 0.0));
        assert!(model.cc.iter().all(|value| *value == 0.0));
    }

    #[test]
    fn near_zero_impedance_jumper_is_a_tie_not_an_open_circuit() {
        // Regression for the same CATS bug already fixed in `DcNetwork::from_network`
        // (see `model::dc::tests::near_zero_impedance_jumper_is_a_tie_not_an_open_circuit`):
        // a branch with tiny but nonzero impedance (a substation bus-splitting jumper;
        // CaliforniaTestSystem.m has 11, with z2 down to ~1.5e-12) was falling below the
        // old `MIN_Z_SQUARED = 1e-10` guard and getting series `g = b = 0` — treated as an
        // open circuit — instead of the large-but-finite admittance a near-ideal tie
        // actually has. That silently disconnected the two buses in the pi-model, which
        // corrupts both AC power flow (Newton on `ybus`) and the SOCWR relaxation (its Ohm
        // rows read `g`/`b` directly).
        let text = CASE3.replace(
            "1 3 0.01 0.1 0 250 250 250 0 0 1 -360 360;",
            "1 3 1e-7 1e-6 0 250 250 250 0 0 1 -360 360;",
        );
        let net = crate::model::parse_matpower(&text).expect("parse jumper case3");
        let ac = AcNetwork::from_network(&net).expect("build AcNetwork with jumper branch");

        let z2 = 1e-7_f64.powi(2) + 1e-6_f64.powi(2);
        let expected_g = 1e-7 / z2;
        let expected_b = -1e-6 / z2;
        approx(ac.branches.g[1], expected_g); // branch index 1 is the 1-3 jumper
        approx(ac.branches.b[1], expected_b);
        assert!(
            ac.branches.b[1].abs() > 1e5,
            "jumper susceptance {} should be large, not the near-zero open-circuit value",
            ac.branches.b[1]
        );
    }

    #[test]
    fn near_zero_jumper_retains_series_admittance_but_suppresses_charging() {
        let text = CASE3.replace(
            "1 3 0.01 0.1 0 250 250 250 0 0 1 -360 360;",
            "1 3 1e-7 1e-6 0 250 250 250 0 0 1 -360 360;",
        );
        let mut net = crate::model::parse_matpower(&text).expect("parse jumper case3");
        net.branches_mut()[1].charging = Some(powerio::BranchCharging::new(0.01, 0.02, 0.03, 0.04));
        let ac = AcNetwork::from_network(&net).expect("build charged jumper");
        let branches = &ac.branches;
        assert!(branches.g[1].abs() > 1.0e4);
        assert!(branches.b[1].abs() > 1.0e5);
        assert_eq!(
            (
                branches.g_fr[1],
                branches.b_fr[1],
                branches.g_to[1],
                branches.b_to[1]
            ),
            (0.0, 0.0, 0.0, 0.0)
        );
    }

    #[test]
    fn canonical_asymmetric_terminal_charging_reaches_the_pi_model() {
        let mut net = crate::model::parse_matpower(CASE3).expect("parse case3");
        net.branches_mut()[0].charging = Some(powerio::BranchCharging::new(0.01, 0.02, 0.03, 0.04));

        let ac = AcNetwork::from_network(&net).expect("build charged AC network");
        let branches = &ac.branches;
        approx(branches.g_fr[0], 0.01);
        approx(branches.b_fr[0], 0.02);
        approx(branches.g_to[0], 0.03);
        approx(branches.b_to[0], 0.04);
    }

    #[test]
    fn voltage_dependent_loads_fail_closed_but_constant_power_is_explicitly_safe() {
        let mut net = crate::model::parse_matpower(CASE3).expect("parse case3");
        net.loads_mut()[0].voltage_model = Some(LoadVoltageModel::ConstantPower);
        AcNetwork::from_network(&net).expect("explicit constant power");

        net.loads_mut()[0].voltage_model = Some(LoadVoltageModel::Zip {
            p_constant_power: net.loads()[0].p,
            q_constant_power: net.loads()[0].q,
            p_constant_current: 0.0,
            q_constant_current: 0.0,
            p_constant_impedance: 0.0,
            q_constant_impedance: 0.0,
            v_nom: Some(1.0),
            load_type: None,
            scaling: None,
        });
        let error = AcNetwork::from_network(&net).unwrap_err();
        assert!(error.contains("voltage-dependent load"), "{error}");

        net.loads_mut()[0].voltage_model = Some(LoadVoltageModel::Exponential {
            p: net.loads()[0].p,
            q: net.loads()[0].q,
            v_nom: Some(1.0),
            gamma_p: 1.0,
            gamma_q: 2.0,
        });
        let error = AcNetwork::from_network(&net).unwrap_err();
        assert!(error.contains("voltage-dependent load"), "{error}");
    }

    #[test]
    fn remote_generator_voltage_control_is_preserved_as_an_acpf_guard() {
        let mut net = crate::model::parse_matpower(CASE3).expect("parse case3");
        net.generators_mut()[0].regulated_bus = Some(powerio::BusId(2));
        let ac = AcNetwork::from_network(&net).expect("SOCWR model remains constructible");
        assert!(ac.has_remote_voltage_control);

        // Disabling the regulator leaves the target recorded on the unit.
        net.generators_mut()[0].voltage_regulation_on = false;
        assert!(
            !AcNetwork::from_network(&net)
                .unwrap()
                .has_remote_voltage_control
        );
        let pf = AcPfInstance::from_network(net.clone()).unwrap();
        assert!(
            !AcNetwork::from_pf_instance(&pf)
                .unwrap()
                .has_remote_voltage_control
        );

        net.generators_mut()[0].voltage_regulation_on = true;
        net.generators_mut()[0].regulated_bus = None;
        let ac = AcNetwork::from_network(&net).expect("terminal regulation");
        assert!(!ac.has_remote_voltage_control);
    }

    #[test]
    fn ac_pf_external_reference_needs_an_energized_island() {
        let mut net = crate::model::parse_matpower(CASE3).unwrap();
        net.generators_mut()[0].in_service = false;
        let model = |net| AcNetwork::from_pf_instance(&AcPfInstance::from_network(net).unwrap());
        let supplied = model(net.clone()).unwrap();
        assert_eq!(supplied.bus_ids[supplied.slacks[0]], 1);

        for line in &mut net.branches_mut()[1..] {
            line.in_service = false;
        }
        let split = model(net.clone()).unwrap();
        assert_eq!(split.bus_ids, [3]);
        assert!(split
            .diagnostics
            .iter()
            .any(|d| d.code == "island_deenergized" && d.unserved_mw == Some(90.0)));
        net.generators_mut()[1].in_service = false;
        assert!(model(net).is_err());
    }

    #[test]
    fn ac_pf_checks_fixed_generator_limits_before_pinning_the_schedule() {
        for mixed in [false, true] {
            let mut net = crate::model::parse_matpower(crate::model::CASE3QLIM).unwrap();
            if mixed {
                let mut regulator = net.generators()[1].clone();
                regulator.uid = None;
                net.generators_mut().push(regulator);
            }
            let fixed = &mut net.generators_mut()[1];
            fixed.voltage_regulation_on = false;
            fixed.qg = -3.0;
            fixed.qmin = 42.0;
            fixed.qmax = -42.0;
            let pf = AcPfInstance::from_network(net.clone()).unwrap();
            assert!(AcNetwork::from_pf_instance(&pf)
                .unwrap_err()
                .contains("reactive limits"));
            let fixed = &mut net.generators_mut()[1];
            fixed.qmin = -42.0;
            fixed.qmax = 42.0;
            fixed.qg = f64::NAN;
            let pf = AcPfInstance::from_network(net).unwrap();
            assert!(AcNetwork::from_pf_instance(&pf).is_err());
        }
    }

    #[test]
    fn raw_and_normalized_power_flow_instances_state_the_same_specifications() {
        // PowerIO scales each specification by the instance network's own
        // per unit base, which is one for a normalized network.
        let raw = crate::model::parse_matpower(CASE3).expect("parse case3");
        let normalized = raw.to_normalized().expect("normalize case3");
        let a = AcNetwork::from_pf_instance(&AcPfInstance::from_network(raw).unwrap())
            .expect("build raw");
        let b = AcNetwork::from_pf_instance(&AcPfInstance::from_network(normalized).unwrap())
            .expect("build normalized");
        assert_eq!(a.bus_ids, b.bus_ids);
        for (left, right) in [(&a.pg, &b.pg), (&a.qg, &b.qg), (&a.vm_set, &b.vm_set)] {
            for (&actual, &expected) in left.iter().zip(right.iter()) {
                assert!((actual - expected).abs() < 1e-12, "{left:?} vs {right:?}");
            }
        }
        assert_eq!(a.pf_pv, b.pf_pv);
    }

    #[test]
    #[cfg(feature = "conic")]
    fn raw_and_normalized_inputs_build_the_same_ac_model() {
        let mut raw = crate::model::parse_matpower(CASE3).expect("parse case3");
        raw.branches_mut()[0].shift = 15.0;
        raw.branches_mut()[0].angmin = -30.0;
        raw.branches_mut()[0].angmax = 30.0;
        raw.branches_mut()[0].charging = Some(powerio::BranchCharging::new(0.01, 0.02, 0.03, 0.04));
        let normalized = raw.to_normalized().expect("normalize case3");
        let a = AcNetwork::from_network(&raw).expect("build raw");
        let b = AcNetwork::from_network(&normalized).expect("build normalized");

        assert_eq!(a.bus_ids, b.bus_ids);
        assert_eq!(a.branch_ids, b.branch_ids);
        assert_eq!(a.gen_ids, b.gen_ids);
        for (left, right) in [
            (&a.branches.g, &b.branches.g),
            (&a.branches.b, &b.branches.b),
            (&a.branches.g_fr, &b.branches.g_fr),
            (&a.branches.b_fr, &b.branches.b_fr),
            (&a.branches.g_to, &b.branches.g_to),
            (&a.branches.b_to, &b.branches.b_to),
            (&a.branches.tap, &b.branches.tap),
            (&a.branches.shift, &b.branches.shift),
            (&a.rate_a, &b.rate_a),
            (&a.angmin, &b.angmin),
            (&a.angmax, &b.angmax),
            (&a.gs, &b.gs),
            (&a.bs, &b.bs),
            (&a.pd, &b.pd),
            (&a.qd, &b.qd),
            (&a.pg, &b.pg),
            (&a.qg, &b.qg),
            (&a.cq, &b.cq),
            (&a.cl, &b.cl),
            (&a.cc, &b.cc),
        ] {
            assert_eq!(left.len(), right.len());
            for (&actual, &expected) in left.iter().zip(right.iter()) {
                approx(actual, expected);
            }
        }
    }

    #[test]
    #[cfg(feature = "conic")]
    fn active_three_winding_transformer_is_lowered_with_stable_ids() {
        let mut net = crate::model::parse_matpower(CASE3).expect("parse case3");
        let mut windings = [1, 2, 3].map(|bus| powerio::Winding::new(powerio::BusId(bus)));
        for winding in &mut windings {
            winding.rate_a = net.base_mva();
        }
        let impedance = powerio::Impedance::new(0.02, 0.2, net.base_mva());
        net.transformers_3w_mut()
            .push(powerio::Transformer3W::new(windings, [impedance; 3]));

        let ac = AcNetwork::from_network(&net).expect("build 3W AC network");
        assert_eq!(ac.n, 4);
        assert_eq!(ac.m, 6);
        assert_eq!(ac.bus_ids, vec![1, 2, 3, 4]);
        assert_eq!(ac.branch_ids, vec![1, 2, 3, 4, 5, 6]);
        assert_eq!(&ac.branch_uids[3..], &[None, None, None]);
        for branch in 3..6 {
            assert_eq!(
                ac.branches.to_bus[branch], 3,
                "winding must terminate at star bus"
            );
            // PowerIO owns the lowered winding rows and pads them with its
            // PowerModels angle window.
            approx(ac.angmin[branch], -powerio_tx::POWER_MODELS_ANGLE_BOUND_PAD);
            approx(ac.angmax[branch], powerio_tx::POWER_MODELS_ANGLE_BOUND_PAD);
        }

        let normalized = net.to_normalized().expect("normalize 3W case");
        let from_normalized = AcNetwork::from_network(&normalized).expect("build normalized 3W");
        assert_eq!(from_normalized.bus_ids, ac.bus_ids);
        assert_eq!(from_normalized.branch_ids, ac.branch_ids);
    }
}
