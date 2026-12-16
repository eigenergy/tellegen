//! Run `python3 validation/mc-pf/feeder_oracle.py` to compare with OpenDSS.
#![cfg(feature = "distribution-pf")]

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use num_complex::Complex64;
use powerio::{
    dist::{self, DistTargetFormat, MulticonductorNetwork},
    Destination, EmittedOutput, McAcOpfInstance, McAcPfInstance, PioModule, Source,
};
use serde_json::json;
use tellegen::{solve_mc_ac_pf_instance, McPfOptions, McPfResult};
use tellegen_synth::{
    distribution::{Demand, Request, Session},
    Region,
};

#[test]
fn street_feeder_exports() -> Result<(), Box<dyn std::error::Error>> {
    let streets = include_str!("../src/distribution/circuit/synthetic-streets.json");
    let mut request = Request {
        region: Region::bbox(-0.1, -0.1, 0.1, 0.1, "streets"),
        seed: 73,
        settings: Default::default(),
    };
    let options = McPfOptions {
        tolerance: 1e-10,
        voltage_envelope: false,
        ..Default::default()
    };
    let weak = include_str!("../src/distribution/design/weak-street.json");
    for (case, input, limit, count, customers) in [
        ("mixed", streets, 5000., 1, 12),
        ("separate", streets, 100., 3, 12),
        ("revised", weak, 5000., 1, 1),
    ] {
        request.settings.feeder_kw = limit;
        let mut session = Session::new(request.clone(), input, None)?;
        let report = session.finish()?;
        assert!(report.passed);
        assert_eq!(
            report.feeders.iter().map(|f| f.customers).sum::<usize>(),
            customers
        );
        assert_eq!(report.feeders.len(), count);
        if case == "revised" {
            assert_eq!(report.feeders[0].corrections.len(), 1);
        }
        for i in 0..count {
            for (label, loading) in [("peak", 1.), ("light", 0.3), ("idle", 0.)] {
                let net = session.snapshot(i, Demand::Fraction(loading))?;
                let result =
                    solve_mc_ac_pf_instance(&McAcPfInstance::from_network(net.clone())?, &options)?;
                assert!(result.converged && result.load_model_changes.is_empty());
                assert!(result.physical_kcl_residual < 1e-5);
                check_bmopf(&net, &result, &options)?;
                let module = PioModule::new(net.clone());
                let write = || {
                    dist::emit(
                        &module,
                        DistTargetFormat::Dss,
                        Destination::memory("out").unwrap(),
                    )
                };
                let emitted = write()?;
                let diagnostics: BTreeSet<_> = emitted
                    .diagnostics()
                    .iter()
                    .map(|d| d.code().to_owned())
                    .collect();
                assert!(
                    !diagnostics.is_empty(),
                    "DSS omits winding limits and provenance"
                );
                let output = emitted.into_output();
                assert_eq!(output, write()?.into_output());
                let EmittedOutput::Memory { artifacts } = output else {
                    unreachable!()
                };
                let mut files = BTreeMap::new();
                for a in &artifacts {
                    let name = a.name().as_str().strip_prefix("out/").unwrap();
                    assert!(files
                        .insert(name, std::str::from_utf8(a.bytes())?)
                        .is_none());
                }
                assert_eq!(
                    files.keys().copied().collect::<Vec<_>>(),
                    ["buscoords.csv", "case.dss"]
                );
                let main = artifacts
                    .iter()
                    .find(|a| a.name().as_str() == "out/case.dss")
                    .unwrap();
                let source = Source::from_memory_tree(
                    "case.dss",
                    artifacts
                        .iter()
                        .map(|a| (a.name().clone(), a.bytes().into())),
                    Some(main.name().clone()),
                )?;
                let parsed = dist::parse(source)?.into_value();
                let reopened = solve_mc_ac_pf_instance(
                    &McAcPfInstance::from_network(parsed.clone())?,
                    &options,
                )?;
                check_solution(&result, &reopened);
                for line in net.lines() {
                    let read = parsed.lines().iter().find(|l| l.name == line.name).unwrap();
                    assert_eq!(read.linecode, line.linecode);
                }
                for t in net.transformers() {
                    let read = parsed
                        .transformers()
                        .iter()
                        .find(|x| x.name == t.name)
                        .unwrap();
                    assert_eq!(t.windings.len(), read.windings.len());
                    for (a, b) in t.windings.iter().zip(&read.windings) {
                        assert_eq!((a.s_rating, a.r_pct), (b.s_rating, b.r_pct));
                    }
                }
                if let Some(dir) = std::env::var_os("TELLEGEN_FEEDER_ORACLE") {
                    let path = Path::new(&dir).join(format!("{case}-{i}-{label}.json"));
                    let data =
                        json!({"net":net,"result":result,"files":files,"findings":diagnostics});
                    std::fs::write(path, serde_json::to_vec(&data)?)?;
                }
            }
        }
    }
    Ok(())
}

// Use PowerIO's typed distribution reader, then solve again from the
// serialized case. All winding limits and both secondary signs matter.
fn check_bmopf(
    net: &MulticonductorNetwork,
    expected: &McPfResult,
    options: &McPfOptions,
) -> Result<(), Box<dyn std::error::Error>> {
    let module = PioModule::new(net.clone());
    let write = || {
        dist::emit(
            &module,
            DistTargetFormat::BmopfJson,
            Destination::memory("case.bmopf.json").unwrap(),
        )
    };
    let output = write()?.into_output();
    assert_eq!(output, write()?.into_output());
    let EmittedOutput::Memory { mut artifacts } = output else {
        unreachable!()
    };
    assert_eq!(artifacts.len(), 1);
    let bytes = artifacts.pop().unwrap().into_bytes();
    let raw = tellegen::parse_bmopf_instance(std::str::from_utf8(&bytes)?)?;
    check_solution(expected, &solve_mc_ac_pf_instance(&raw, options)?);
    let source = Source::from_memory("case.bmopf.json", bytes)?;
    let parsed = dist::parse(source)?.into_value();
    assert_eq!(parsed.transformers().len(), net.transformers().len());
    for t in net.transformers() {
        let xf = parsed
            .transformers()
            .iter()
            .find(|a| a.name == t.name)
            .unwrap();
        assert_eq!(xf.windings.len(), t.windings.len());
        for i in 0..t.windings.len() {
            let winding = |x: &powerio::dist::DistTransformer, k: &str| {
                x.extras["bmopf_winding_metadata"][i.to_string()][k]
                    .as_f64()
                    .unwrap()
            };
            for key in ["i_max", "s_max"] {
                assert!((winding(xf, key) - winding(t, key)).abs() < 1e-8);
            }
        }
    }
    let instance = McAcOpfInstance::from_network(parsed.clone())?;
    let bases = powerio_matrix::McAcOpfAssemblyOptions::new(120., 10000.);
    let built = powerio_matrix::build_mc_ac_opf_preparation(&instance, &bases)?;
    assert_eq!(built.transformers.len(), net.transformers().len());
    let actual = solve_mc_ac_pf_instance(&McAcPfInstance::from_network(parsed)?, options)?;
    check_solution(expected, &actual);
    Ok(())
}

fn check_solution(expected: &McPfResult, actual: &McPfResult) {
    assert!(actual.converged && actual.load_model_changes.is_empty());
    // The DSS reader represents the ideal source with additional internal buses.
    let original = actual
        .terminals
        .iter()
        .filter(|t| !t.bus.starts_with("_pio_"));
    assert_eq!(original.count(), expected.terminals.len());
    for a in &expected.terminals {
        let b = actual
            .terminals
            .iter()
            .find(|b| a.bus == b.bus && a.terminal == b.terminal)
            .unwrap();
        let error = (a.voltage.re - b.voltage.re).hypot(a.voltage.im - b.voltage.im);
        assert!(error < 1e-4, "{}.{}: {error} V", a.bus, a.terminal);
    }
    let injection = |r: &McPfResult| {
        r.source_reactions
            .iter()
            .map(|s| Complex64::new(s.power_into_network.re, s.power_into_network.im))
            .sum::<Complex64>()
    };
    assert!((injection(expected) - injection(actual)).norm() < 0.005);
}
