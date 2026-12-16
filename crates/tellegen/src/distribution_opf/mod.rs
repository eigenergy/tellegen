//! Experimental multiconductor dispatch. Both formulations inherit the
//! objective, device identities and active constraints of a typed instance.

mod dispatch;
pub use dispatch::{
    Channel, ChannelId, DeviceKind, Dispatch, DispatchBounds, DispatchPlan, Objective,
};
#[cfg(test)]
mod tests;

use crate::{EngineError, ErrorCode};
use powerio::PioValue;
use powerio_prob::McAcOpfInstance;

type Result<T> = std::result::Result<T, EngineError>;

fn invalid(message: impl Into<String>) -> EngineError {
    EngineError::new(ErrorCode::InvalidInput, message)
}

fn unsupported(message: impl Into<String>) -> EngineError {
    EngineError::new(ErrorCode::Unsupported, message)
}

/// Extract a typed instance through the same diagnostic boundary as IVR.
/// Reading an existing PF instance preserves its supplied voltage point.
pub fn instance_from_module(module_json: &str) -> Result<McAcOpfInstance> {
    let module = crate::ir::deserialize_module(module_json).map_err(invalid)?;
    crate::validate_mc_opf_input_diagnostics(&module).map_err(|e| invalid(e.to_string()))?;
    let result = match module.value() {
        PioValue::McAcOpfInstance(instance) => return Ok(instance.clone()),
        PioValue::MulticonductorNetwork(network) => McAcOpfInstance::from_network(network.clone()),
        PioValue::McAcPfInstance(pf) => {
            McAcOpfInstance::from_network(pf.network().clone()).map(|instance| {
                if let Some(point) = pf.initial_point() {
                    instance.with_initial_point(point.clone())
                } else {
                    instance
                }
            })
        }
        other => {
            return Err(unsupported(format!(
                "Open a multiconductor network or PF/OPF instance to dispatch it. Received {}",
                other.type_name()
            )))
        }
    };
    result.map_err(|e| invalid(e.to_string()))
}
