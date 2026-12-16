//! Keep the distribution session in WebAssembly and return each requested
//! feeder through the same retained input used for imported networks.
use powerio::{PioModule, PioValue};
use tellegen::ir::{balanced_module, deserialize_module};
use tellegen_synth::distribution::{Demand, Session};
use wasm_bindgen::prelude::*;

use super::{other, payload, to_json};
use crate::{ensure_input_text, install_panic_hook, synth_err, McInput};

fn open(request: &str, streets: &str, upstream: Option<&str>) -> Result<Session, String> {
    let request = serde_json::from_str(request).map_err(|e| other("invalid_request", e))?;
    let grid = upstream
        .map(|text| balanced_module(deserialize_module(text)?))
        .transpose()
        .map_err(|e| other("invalid_request", e))?;
    Session::new(request, streets, grid.as_ref().map(PioModule::value)).map_err(|e| payload(&e))
}

fn input(session: &Session, index: usize, demand: &str) -> Result<McInput, String> {
    let point: Demand = serde_json::from_str(demand).map_err(|e| other("invalid_request", e))?;
    let net = session.snapshot(index, point).map_err(|e| payload(&e))?;
    let module = PioModule::new(PioValue::MulticonductorNetwork(net));
    tellegen::validate_mc_module(&module).map_err(|e| other("build", e))?;
    Ok(McInput::retain(module))
}

/// A distribution design session. No places table or external requests.
#[wasm_bindgen]
pub struct DistributionSession(Session);

#[wasm_bindgen]
impl DistributionSession {
    #[wasm_bindgen(constructor)]
    pub fn new(
        request: &str,
        streets: &str,
        upstream: Option<String>,
    ) -> Result<DistributionSession, JsValue> {
        ensure_input_text(request)?;
        ensure_input_text(streets)?;
        if let Some(text) = &upstream {
            ensure_input_text(text)?;
        }
        install_panic_hook();
        open(request, streets, upstream.as_deref())
            .map(Self)
            .map_err(synth_err)
    }

    /// Advance one stage and return the next stage as JSON.
    pub fn advance(&mut self) -> Result<String, JsValue> {
        let next = self.0.step().map_err(|e| synth_err(payload(&e)))?;
        to_json(&next).map_err(synth_err)
    }

    /// Return a completed report including failed design checks.
    pub fn report(&self) -> Result<String, JsValue> {
        let report = self.0.report().map_err(|e| synth_err(payload(&e)))?;
        to_json(&report).map_err(synth_err)
    }

    /// Return an independently owned, qualified feeder at the requested demand.
    pub fn feeder(&self, index: usize, demand: &str) -> Result<McInput, JsValue> {
        ensure_input_text(demand)?;
        input(&self.0, index, demand).map_err(synth_err)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use tellegen_synth::Region;

    const STREETS: &str =
        include_str!("../../../tellegen-synth/src/distribution/circuit/synthetic-streets.json");

    #[test]
    fn snapshot_outlives_generation_and_invalid_calls_preserve_the_session() {
        let req = json!({"region":Region::bbox(-0.1,-0.1,0.1,0.1,"district"), "seed":73});
        let text = req.to_string();
        assert!(open(&text, STREETS, Some("{}")).is_err());
        let mut session = open(&text, STREETS, None).unwrap();
        let peak = r#"{"fraction":1}"#;
        assert!(input(&session, 0, peak).is_err());
        let report = session.finish().unwrap();
        assert!(report.passed);
        assert!(input(&session, 1, peak).is_err());
        assert!(input(&session, 0, r#"{"hour":24}"#).is_err());
        let net = input(&session, 0, peak).unwrap();
        drop(session);
        let text = tellegen::ir::serialize_module(&net.0).unwrap();
        let result = tellegen::solve_mc_module_json(&text, &Default::default()).unwrap();
        let checked: tellegen::McPfResult = serde_json::from_str(&result).unwrap();
        assert!(checked.converged && checked.load_model_changes.is_empty());
    }
}
