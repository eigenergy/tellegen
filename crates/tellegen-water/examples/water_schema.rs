//! Generate the JSON Schema of the water records the browser engine
//! exchanges (`packages/engine/src/generated/water.schema.json`):
//! `cargo run -p tellegen-water --example water_schema --features schema`.

use schemars::JsonSchema;

/// What a caller sends: fields with defaults are optional.
#[derive(JsonSchema)]
#[allow(dead_code)]
struct WaterInputs {
    control: tellegen_water::api::WaterSolveControl,
    simulation_options: tellegen_water::SimulationOptions,
    nlp_options: tellegen_water::WaterNlpOptions,
    energy_problem: tellegen_water::PumpEnergyProblem,
    schedule_problem: tellegen_water::PumpScheduleProblem,
}

/// What the engine returns, as serialized: every field is present (an
/// absent value is `null`).
#[derive(JsonSchema)]
#[allow(dead_code)]
struct WaterOutputs {
    stopped: tellegen_water::WaterStopped,
    // `parseWaterInp`.
    case: tellegen_water::api::WaterCase,
    // `simulateWater`.
    simulation: tellegen_water::Simulation,
    // `optimizeWaterEnergy`, `scheduleWaterPumps`, and their bounds.
    energy_solution: tellegen_water::PumpEnergySolution,
    schedule_solution: tellegen_water::PumpScheduleSolution,
    bound: tellegen_water::EnergyBound,
    // Every call's progress reports.
    progress: tellegen_water::Progress,
}

fn main() {
    use schemars::generate::SchemaSettings;
    let inputs = SchemaSettings::draft2020_12()
        .into_generator()
        .into_root_schema_for::<WaterInputs>()
        .to_value();
    let outputs = SchemaSettings::draft2020_12()
        .for_serialize()
        .into_generator()
        .into_root_schema_for::<WaterOutputs>()
        .to_value();
    // One set of definitions: a record both sides use must read the same.
    let mut defs = inputs["$defs"].as_object().cloned().unwrap_or_default();
    for (name, def) in outputs["$defs"].as_object().into_iter().flatten() {
        match defs.get(name) {
            Some(existing) if existing != def => {
                panic!("{name} differs between the input and output contracts")
            }
            _ => {
                defs.insert(name.clone(), def.clone());
            }
        }
    }
    let schema = serde_json::json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "title": "WaterSchema",
        "$defs": defs,
    });
    println!(
        "{}",
        serde_json::to_string_pretty(&schema).expect("water schema JSON")
    );
}
