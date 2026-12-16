//! Worker types for the distribution session. Keep this separate from the
//! transmission request schema exported on the main engine entry point.
use schemars::JsonSchema;
use tellegen_synth::distribution::{Demand, Progress, Report, Request};

#[derive(JsonSchema)]
#[allow(dead_code)]
struct DistributionSchema {
    request: Request,
    demand: Demand,
    progress: Progress,
    report: Report,
}

fn main() {
    let schema = schemars::schema_for!(DistributionSchema).to_value();
    println!(
        "{}",
        serde_json::to_string_pretty(&schema).expect("distribution schema")
    );
}
