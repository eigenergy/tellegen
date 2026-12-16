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
    let prepared = prepare_module(module_json)?;
    prepared.check_scope(false)?;
    Ok(prepared.instance)
}

struct Prepared {
    instance: McAcOpfInstance,
    scope: Option<crate::mc_pf::McNetworkScope>,
    selection_required: bool,
}

impl Prepared {
    fn check_scope(&self, energized_only: bool) -> Result<()> {
        if self.selection_required && !energized_only {
            return Err(invalid("The feeder contains islands without a voltage source. Inspect the exclusions and select energized_only to omit them."));
        }
        Ok(())
    }
}

fn prepare_module(module_json: &str) -> Result<Prepared> {
    use crate::mc_pf::energized;
    let module = crate::ir::deserialize_module(module_json).map_err(invalid)?;
    crate::validate_mc_opf_input_diagnostics(&module).map_err(|e| invalid(e.to_string()))?;
    // The portable input retains the full topology. Recheck every recorded
    // exclusion before using the same source-connected subset as power flow.
    let recorded = module.extensions().contains_key(energized::EXTENSION);
    let declared = energized::validate_selection(&module).map_err(invalid)?;
    let network = match module.value() {
        PioValue::McAcOpfInstance(opf) => opf.network(),
        PioValue::MulticonductorNetwork(net) => net,
        PioValue::McAcPfInstance(pf) => pf.network(),
        other => {
            return Err(unsupported(format!(
                "Open a multiconductor network or PF/OPF instance to dispatch it. Received {}",
                other.type_name()
            )))
        }
    };
    if network.sources().is_empty() {
        return Err(invalid("Distribution dispatch requires a voltage source"));
    }
    let islands = if recorded {
        declared
    } else {
        energized::mc_unpowered_islands(network).map_err(invalid)?
    };
    let scope = energized::scope(&islands);
    let instance = if let PioValue::MulticonductorNetwork(net) = module.value() {
        let covered = if scope.is_some() {
            energized::select(net, &islands)
        } else {
            net.clone()
        };
        McAcOpfInstance::from_network(covered).map_err(|e| invalid(e.to_string()))?
    } else {
        if scope.is_some() {
            return Err(unsupported("Open the original full distribution network to select its energized islands. The stored instance carries case-specific axes."));
        }
        if let PioValue::McAcOpfInstance(opf) = module.value() {
            opf.clone()
        } else {
            let mut instance = McAcOpfInstance::from_network(network.clone())
                .map_err(|e| invalid(e.to_string()))?;
            if let PioValue::McAcPfInstance(pf) = module.value() {
                if let Some(point) = pf.initial_point() {
                    instance = instance.with_initial_point(point.clone());
                }
            }
            instance
        }
    };
    Ok(Prepared {
        instance,
        selection_required: scope.is_some() && !recorded,
        scope,
    })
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
