//! Experimental multiconductor dispatch. Both formulations inherit the
//! objective, device identities and active constraints of a typed instance.

mod compare;
mod dispatch;
mod ivr;
mod ivr_limits;
pub use ivr::{NonlinearOptions, NonlinearStart, NonlinearStudy};
mod limits;
pub use compare::{Analysis, Finding, FindingGroup, LineError, VoltageError};
pub use limits::{Limit, LimitState, Location, Owner, Quantity, Side, Target};
mod linear;
pub use linear::{LinearOptions, LinearReference, LinearStudy};
mod point;
mod replay;
mod report;
pub use dispatch::{
    Channel, ChannelId, DeviceKind, Dispatch, DispatchBounds, DispatchPlan, Objective,
};
pub use point::{Conductor, Edge, Method, Node, Point, Port};
pub use replay::Injection;
pub use report::run_module_json;
#[cfg(feature = "schema")]
#[doc(hidden)]
pub use report::schema;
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

fn failed(message: impl Into<String>) -> EngineError {
    EngineError::new(ErrorCode::NotConverged, message)
}

fn ivr_error(e: crate::McOpfError) -> EngineError {
    use crate::McOpfErrorKind as Kind;
    let code = match e.kind {
        Kind::Cancelled => ErrorCode::Cancelled,
        Kind::UnsupportedInput => ErrorCode::Unsupported,
        Kind::InvalidInput => ErrorCode::InvalidInput,
        Kind::SerializationFailure => ErrorCode::Internal,
        _ => ErrorCode::NotConverged,
    };
    EngineError::new(code, e.to_string())
}

fn check_control(control: &crate::SolveControl) -> Result<()> {
    check_stop(control.should_stop())
}

fn check_stop(reason: Option<crate::StopReason>) -> Result<()> {
    if let Some(reason) = reason {
        let code = if reason == crate::StopReason::Requested {
            ErrorCode::Cancelled
        } else {
            ErrorCode::NotConverged
        };
        return Err(EngineError::new(
            code,
            format!("Distribution dispatch {}", reason.describe()),
        ));
    }
    Ok(())
}
