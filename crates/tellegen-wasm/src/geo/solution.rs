//! Reattach the retained solution columns to the same instance after a
//! display-only edit. Geography leaves electrical data and table order intact.
//! PowerIO validates the reconstructed instance and each column's length.
use std::sync::Arc;

use powerio::{AcPfInstance, AcPfSolution, BalancedNetwork, DcOpfSolution, SocwrOpfSolution};

pub(super) fn ac_instance(
    instance: &AcPfInstance,
    network: BalancedNetwork,
) -> Result<AcPfInstance, String> {
    // with_network re-derives injections. Retain the declared bus values and
    // use the rebound network only for the optional initial point.
    let mut updated = AcPfInstance::new_with_hvdc(
        network.clone(),
        instance.specifications().to_vec(),
        instance.hvdc_treatment(),
    )
    .map_err(|e| e.to_string())?;
    if instance.initial_point().is_some() {
        updated = updated.with_initial_point(
            instance
                .clone()
                .with_network(network)
                .map_err(|e| e.to_string())?
                .initial_point()
                .ok_or("AC initial point is unavailable")?
                .clone(),
        );
    }
    Ok(updated)
}

fn column<T>(order: &[T], value: impl Fn(&T) -> Option<f64>) -> Result<Vec<f64>, String> {
    order
        .iter()
        .map(value)
        .collect::<Option<Vec<_>>>()
        .ok_or_else(|| "A solved element no longer matches the instance".to_owned())
}

pub(super) fn dc_opf(s: &DcOpfSolution, network: BalancedNetwork) -> Result<DcOpfSolution, String> {
    let instance = s
        .instance()
        .clone()
        .with_network(network)
        .map_err(|e| e.to_string())?;
    let buses = s.bus_order();
    let branches = s.branch_order();
    let mut updated = DcOpfSolution::new(
        Arc::new(instance),
        s.termination().clone(),
        column(&buses, |&b| s.bus_voltage_angle(b))?,
        column(&buses, |&b| s.bus_active_injection(b))?,
        column(&branches, |id| s.branch_from_active_flow(id))?,
        column(&branches, |id| s.branch_to_active_flow(id))?,
        column(&s.generator_order(), |id| s.generator_active_power(id))?,
        s.objective(),
        s.three_winding_transformer_terminal_active_powers()
            .to_vec(),
    )
    .map_err(|e| e.to_string())?
    .with_residuals(*s.residuals());
    if let Some(producer) = s.producer() {
        updated = updated.with_producer(producer);
    }
    if let Some(prices) = s.bus_active_power_marginals() {
        updated = updated
            .with_bus_active_power_marginals(prices.to_vec())
            .map_err(|e| e.to_string())?;
    }
    if let (Some(from), Some(to)) = (
        s.branch_from_limit_multipliers(),
        s.branch_to_limit_multipliers(),
    ) {
        updated = updated
            .with_branch_thermal_limit_multipliers(from.to_vec(), to.to_vec())
            .map_err(|e| e.to_string())?;
    }
    Ok(updated)
}

pub(super) fn ac_pf(s: &AcPfSolution, network: BalancedNetwork) -> Result<AcPfSolution, String> {
    let buses = s.bus_order();
    let branches = s.branch_order();
    let mut updated = AcPfSolution::new(
        Arc::new(ac_instance(s.instance(), network)?),
        s.termination().clone(),
        column(&buses, |&b| s.bus_voltage_magnitude(b))?,
        column(&buses, |&b| s.bus_voltage_angle(b))?,
        column(&buses, |&b| s.bus_active_injection(b))?,
        column(&buses, |&b| s.bus_reactive_injection(b))?,
        column(&branches, |id| s.branch_from_active_flow(id))?,
        column(&branches, |id| s.branch_from_reactive_flow(id))?,
        column(&branches, |id| s.branch_to_active_flow(id))?,
        column(&branches, |id| s.branch_to_reactive_flow(id))?,
        s.three_winding_transformer_terminal_powers().to_vec(),
    )
    .map_err(|e| e.to_string())?
    .with_residuals(*s.residuals());
    if let Some(producer) = s.producer() {
        updated = updated.with_producer(producer);
    }
    if let Some(dispatch) = s.generator_dispatch() {
        updated = updated
            .with_generator_dispatch(dispatch.clone())
            .map_err(|e| e.to_string())?;
    }
    Ok(updated)
}

pub(super) fn socwr(
    s: &SocwrOpfSolution,
    network: BalancedNetwork,
) -> Result<SocwrOpfSolution, String> {
    let instance = s
        .instance()
        .clone()
        .with_network(network)
        .map_err(|e| e.to_string())?;
    let mut updated = SocwrOpfSolution::new(
        Arc::new(instance),
        s.termination().clone(),
        s.values().clone(),
        s.objective_lower_bound(),
    )
    .and_then(|v| v.with_duals(s.duals().clone()))
    .map_err(|e| e.to_string())?
    .with_residuals(*s.residuals());
    if let Some(producer) = s.producer() {
        updated = updated.with_producer(producer);
    }
    Ok(updated)
}
