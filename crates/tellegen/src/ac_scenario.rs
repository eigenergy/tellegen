//! Independent scenarios in the optional nonlinear browser worker.
use crate::error::{coded, WithCode};
use crate::{EngineError, ErrorCode, Problem};
use powerio::{AcOpfInstance, PioValue};

/// A strict nonlinear AC solve. Compare requests return only reduced metrics.
/// Applying a result also returns the materialized input module for export.
pub fn solve_json(
    module_json: &str,
    request_json: &str,
    metrics_only: bool,
) -> Result<String, EngineError> {
    let (mut request, settings) = crate::load_service::read_request(request_json)?;
    if request.formulation != Problem::Acopf {
        return Err(coded(
            ErrorCode::InvalidRequest,
            "AC scenario requires nonlinear AC OPF",
        ));
    }
    let source = crate::ir::deserialize_module(module_json).code(ErrorCode::InvalidInput)?;
    let edits = std::mem::take(&mut request.edits);
    let has_edits = !edits.deltas.is_empty() || !edits.rates.is_empty();
    let mut module = if has_edits {
        let mut materialized = source
            .try_map_value(|value| -> Result<PioValue, EngineError> {
                match value {
                    PioValue::BalancedNetwork(net) => Ok(PioValue::BalancedNetwork(
                        crate::network_edit::edited_network(&net, &edits)?,
                    )),
                    PioValue::AcOpfInstance(instance) => {
                        let net = crate::network_edit::edited_network(instance.network(), &edits)?;
                        Ok(PioValue::AcOpfInstance(
                            instance.with_network(net).code(ErrorCode::InvalidInput)?,
                        ))
                    }
                    other => Err(coded(
                        ErrorCode::Unsupported,
                        format!(
                            "{} cannot provide a balanced AC OPF scenario",
                            other.type_name()
                        ),
                    )),
                }
            })?
            .sever_source();
        materialized.sever_value_targets();
        materialized
    } else {
        source
    };
    let mut controlled = crate::ControlledRequest::from(request);
    if let Some(settings) = settings {
        (controlled.opf_start, controlled.soft_limits) =
            crate::settings::acopf_options(&settings.effective).code(ErrorCode::InvalidRequest)?;
        if !metrics_only {
            let record = crate::settings::record::write(settings.calculation, &settings.effective)
                .code(ErrorCode::InvalidRequest)?;
            module
                .insert_extension(crate::settings::record::EXTENSION, record)
                .code(ErrorCode::InvalidInput)?;
        }
    }
    let from_network;
    let instance = match module.value() {
        PioValue::BalancedNetwork(net) => {
            from_network =
                AcOpfInstance::from_network(net.clone()).code(ErrorCode::InvalidInput)?;
            &from_network
        }
        PioValue::AcOpfInstance(instance) => instance,
        other => {
            return Err(coded(
                ErrorCode::Unsupported,
                format!(
                    "{} cannot provide a balanced AC OPF scenario",
                    other.type_name()
                ),
            ))
        }
    };
    let result = match crate::api::solve_ac_opf_instance_controlled(
        instance,
        &controlled,
        crate::SolveControl::new(),
    )? {
        crate::SolveOutcome::Solved(output) => *output,
        crate::SolveOutcome::Stopped(stop) => return Err(stop.to_error()),
    };
    if metrics_only {
        let metrics = crate::study::ScenarioMetrics::from_solution(
            instance.network(),
            &result.response,
            result.objective_kind,
            None,
        );
        serde_json::to_string(&metrics).code(ErrorCode::Internal)
    } else {
        let module_json = crate::ir::serialize_module(&module).code(ErrorCode::Internal)?;
        serde_json::to_string(&serde_json::json!({"response":result, "moduleJson":module_json}))
            .code(ErrorCode::Internal)
    }
}
