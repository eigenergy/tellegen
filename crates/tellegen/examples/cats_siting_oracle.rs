//! Independent verification from full price vectors returned by the public SDK.
use std::{collections::BTreeSet, env, fs};
use tellegen::{ElementKey, NetworkEdit, Problem, Study};

fn metrics(study: &Study) -> Result<serde_json::Value, String> {
    let result = study.solution();
    let prices = result.lmp.as_ref().ok_or("missing prices")?;
    let count = prices.len();
    let buses: BTreeSet<_> = prices.iter().map(|p| p.bus).collect();
    if count != 8870
        || buses.len() != count
        || prices.iter().any(|p| !p.value.is_finite())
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
    let (termination, dual_cost) = study.dc_cost_dual().ok_or("missing DC cost evidence")?;
    let cost = result.objective.ok_or("missing cost")?;
    Ok(serde_json::json!({
        "cost": cost, "lmp_stddev": variance.sqrt(), "price_count": count,
        "termination": termination,
        "dual_cost": dual_cost, "absolute_gap": (cost - dual_cost).abs(),
    }))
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
    println!("{}", serde_json::json!({"baseline":metrics(&baseline)?}));
    let source = tellegen::ir::balanced_module(tellegen::ir::deserialize_module(&input)?)?;
    for id in ids {
        let edit = NetworkEdit::AddLoad {
            bus: ElementKey::Id(id),
            p_mw: 100.0,
        };
        let trial = if let Some(near_binding) = lazy {
            let request = serde_json::from_value(serde_json::json!({
                "calculation": "dcopf",
                "overrides": {"thermal": "all", "angle_difference": true,
                              "lazy": {"max_rounds": 50, "near_binding": near_binding}},
            }))?;
            let module = source
                .clone()
                .try_map_value(|mut network| -> Result<_, String> {
                    tellegen::apply_network_edits(&mut network, &[edit])?;
                    Ok(powerio::PioValue::BalancedNetwork(network))
                })?;
            Study::new_with_settings(&tellegen::ir::serialize_module(&module)?, &request)
        } else {
            let mut trial = baseline.fork();
            trial.replace_edits(&[edit]).map(|_| trial)
        };
        let result = trial.as_ref().map_err(String::clone).and_then(metrics);
        let rounds = trial
            .as_ref()
            .ok()
            .and_then(|s| s.solution().limit_rounds.as_ref());
        println!(
            "{}",
            serde_json::json!({"bus":id, "result":result, "rounds":rounds})
        );
    }
    Ok(())
}
