//! Service of a multiconductor load at nominal voltage. A single fraction
//! scales all its active and reactive coil laws at the solved voltages.
use super::*;
use crate::load_service::LoadServicePolicy;

#[derive(Clone, Debug, Serialize)]
pub struct McLoadServiceDevice {
    pub name: String,
    pub nominal_mw: f64,
    pub unserved_mw: f64,
    /// Independently checked withdrawals at the solved coil voltages.
    pub coil_power_va: Vec<[f64; 2]>,
}

#[derive(Clone, Debug, Serialize)]
pub struct McLoadServiceResult {
    pub policy: LoadServicePolicy,
    pub qualification: &'static str,
    pub basis: &'static str,
    pub requested_mw: f64,
    pub served_mw: f64,
    pub unserved_mw: f64,
    pub devices: Vec<McLoadServiceDevice>,
    pub generation_cost_per_hour: f64,
    pub shedding_cost_per_hour: Option<f64>,
    pub residuals: McOpfResiduals,
    pub diagnostics: Vec<McOpfDiagnostic>,
}

/// Run an explicitly relaxed native IVR OPF and check its physical result.
/// Each positive load has one continuous service fraction. The loss objective
/// is defined at nominal voltage. Thus lowering the voltage cannot make the
/// requested MW or the amount attributable to disconnection disappear.
pub fn optimize_mc_load_service(
    instance: &McAcOpfInstance,
    options: &McOpfOptions,
    policy: LoadServicePolicy,
    cancel: Option<Arc<AtomicBool>>,
) -> Result<McLoadServiceResult, McOpfError> {
    cancelled(cancel.as_deref(), McOpfStage::Input)?;
    options.validate()?;
    policy
        .validate()
        .map_err(|e| McOpfError::new(McOpfErrorKind::InvalidInput, McOpfStage::Input, e.message))?;
    let prep = initial::prepare(
        instance,
        &McAcOpfAssemblyOptions::new(options.voltage_base_v, options.power_base_va),
    )?;
    let mut model = model::compile_service(prep, policy)
        .map_err(|e| McOpfError::new(McOpfErrorKind::InvalidInput, McOpfStage::Compilation, e))?;
    let mut diagnostics = initial::apply(&mut model, instance)?;
    let Optimization { tnlp, status, .. } = optimize_model(
        &model,
        instance.network(),
        options,
        McRun::new(cancel.clone()),
        &mut None,
        &mut Instant::now(),
    )?;
    check_status(status, cancel.as_deref(), &mut diagnostics)?;
    let t = tnlp.borrow();
    let x = t.inner.final_x().ok_or_else(|| {
        McOpfError::new(
            McOpfErrorKind::NumericalFailure,
            McOpfStage::Solver,
            "solver returned no primal point",
        )
    })?;
    let checked = validate::check(&model, x, t.inner.final_obj(), options.acceptance_tolerance)?;
    diagnostics.extend(validate::check_power_factors(
        instance.network(),
        &checked.devices,
        options.power_base_va,
        options.acceptance_tolerance,
    )?);
    let mut devices = Vec::new();
    let mut generation_cost_per_hour = 0.0;
    for ((dev, cols), actual) in model
        .prep
        .devices
        .iter()
        .zip(&model.devices)
        .zip(checked.devices)
    {
        for (coil, power) in dev.coils.iter().zip(&actual.coil_power_va) {
            generation_cost_per_hour += coil.cost * power[0] / model.prep.bases.power_base_va;
        }
        if let Some((col, nominal_mw)) = cols.shed {
            devices.push(McLoadServiceDevice {
                name: dev.identity.clone(),
                nominal_mw,
                unserved_mw: nominal_mw * x[col].clamp(0.0, 1.0),
                coil_power_va: actual.coil_power_va,
            });
        }
    }
    let requested_mw: f64 = devices.iter().map(|d| d.nominal_mw).sum();
    let unserved_mw: f64 = devices.iter().map(|d| d.unserved_mw).sum();
    Ok(McLoadServiceResult {
        policy,
        qualification: "feasible_point",
        basis: "nominal_load",
        requested_mw,
        served_mw: requested_mw - unserved_mw,
        unserved_mw,
        devices,
        generation_cost_per_hour,
        shedding_cost_per_hour: (!policy.minimum()).then(|| policy.coefficient() * unserved_mw),
        residuals: checked.residuals,
        diagnostics,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn load_service_changes_only_the_fraction_of_a_device() {
        let mut net = crate::mc_opf::tests::network();
        net.loads_mut()[0].q_nom[0] = 10.0;
        let instance = McAcOpfInstance::from_network(net).unwrap();
        let served = optimize_mc_load_service(
            &instance,
            &Default::default(),
            LoadServicePolicy::MinimumUnserved,
            None,
        )
        .unwrap();
        assert_eq!(served.qualification, "feasible_point");
        assert!((served.requested_mw - 0.0001).abs() < 1e-12);
        assert!(served.unserved_mw < 1e-7);
        let p = served.devices[0].coil_power_va[0];
        assert!((p[1] - p[0] * 0.1).abs() < 1e-4);
        let priced = optimize_mc_load_service(
            &instance,
            &Default::default(),
            LoadServicePolicy::Priced {
                cost_per_mwh: 0.001,
            },
            None,
        )
        .unwrap();
        assert!(priced.unserved_mw > 0.000099);
    }
    #[test]
    fn limited_feeder_sheds_a_fraction_of_voltage_dependent_load() {
        let mut net = crate::mc_opf::tests::network();
        net.loads_mut()[0].q_nom[0] = 10.0;
        net.loads_mut()[0].voltage_model =
            powerio_dist::DistLoadVoltageModel::ConstantImpedance { v_nom: vec![230.0] };
        net.line_codes_mut()[0].i_max = Some(vec![0.2, 0.2]);
        let instance = McAcOpfInstance::from_network(net).unwrap();
        let served = optimize_mc_load_service(
            &instance,
            &Default::default(),
            LoadServicePolicy::MinimumUnserved,
            None,
        )
        .unwrap();
        assert!(
            (0.00005..0.00006).contains(&served.unserved_mw),
            "{served:?}"
        );
        let power = served.devices[0].coil_power_va[0];
        assert!((40.0..46.1).contains(&power[0]));
        assert!((power[1] - 0.1 * power[0]).abs() < 1e-4);
    }
}
