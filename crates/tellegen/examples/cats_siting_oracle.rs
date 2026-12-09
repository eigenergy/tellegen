//! Independent verification from full price vectors returned by the public SDK.
use std::{collections::BTreeSet, env, fs};
use tellegen::{ElementKey, NetworkEdit, Problem, SolveResponse, SolveStatus, Study};

fn metrics(result: &SolveResponse) -> Result<(f64, f64, usize), String> {
    let prices = result.lmp.as_ref().ok_or("missing prices")?;
    let count = prices.len();
    let buses: BTreeSet<_> = prices.iter().map(|p| p.bus).collect();
    if count != 8870
        || buses.len() != count
        || prices.iter().any(|p| !p.value.is_finite())
        || !matches!(result.status, SolveStatus::Optimal)
        || result
            .diagnostics
            .iter()
            .any(|d| d.code == "island_deenergized")
    {
        return Err("incomplete bus prices or interrupted service".into());
    }
    // Two passes, independent of the comparison worker's implementation.
    let mean = prices.iter().map(|p| p.value).sum::<f64>() / count as f64;
    let variance = prices.iter().map(|p| (p.value - mean).powi(2)).sum::<f64>() / count as f64;
    Ok((
        result.objective.ok_or("missing cost")?,
        variance.sqrt(),
        count,
    ))
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = env::args().skip(1);
    let input = fs::read_to_string(args.next().ok_or("supply the CATS PowerIO module")?)?;
    let ids: Vec<i64> = serde_json::from_str(&fs::read_to_string(
        args.next().ok_or("supply the candidate JSON file")?,
    )?)?;
    let lazy = match args.next().as_deref() {
        None => None,
        Some("--verify-lazy") => Some(
            args.next()
                .unwrap_or_else(|| "0.98".into())
                .parse::<f64>()?,
        ),
        Some(other) => return Err(format!("Unknown option {other}").into()),
    };
    let baseline = Study::new(&input, Problem::DcOpf)?;
    let base = metrics(baseline.solution())?;
    println!("{}", serde_json::json!({"baseline":base}));
    for id in ids {
        if let Some(near_binding) = lazy {
            let request = serde_json::json!({"formulation": "dcopf", "edits": {"deltas": {(id.to_string()): 100.0}},
                "limits": {"thermal": "all", "angle_difference": true, "lazy": {"max_rounds": 50, "near_binding":near_binding}}});
            match tellegen::solve_module_output_json(&input, &request.to_string()) {
                Ok(solved) => {
                    let response: SolveResponse = serde_json::from_str(&solved)?;
                    let verified = metrics(&response);
                    println!(
                        "{}",
                        serde_json::json!({"bus":id, "near_binding":near_binding, "result":verified, "rounds":response.limit_rounds})
                    );
                }
                Err(error) => println!(
                    "{}",
                    serde_json::json!({"bus":id, "near_binding":near_binding, "error":error})
                ),
            }
            continue;
        }
        let mut trial = baseline.fork();
        let result = trial
            .replace_edits(&[NetworkEdit::AddLoad {
                bus: ElementKey::Id(id),
                p_mw: 100.,
            }])
            .and_then(|sol| metrics(&sol));
        println!("{}", serde_json::json!({"bus":id,"result":result}));
    }
    Ok(())
}
