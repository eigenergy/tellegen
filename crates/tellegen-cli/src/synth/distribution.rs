//! One native file per qualified feeder. All planning and power flow live in the session.
use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use powerio::{PioModule, PioValue};
use tellegen::ir::{balanced_module, deserialize_module, serialize_module};
use tellegen_synth::distribution::{Demand, Progress, Session, MAX_EXTRACT_BYTES};

use super::{read_text, GenerateArgs, InstallCancellation};

fn streets(path: &Path) -> Result<String, String> {
    let mut bytes = Vec::new();
    File::open(path)
        .and_then(|file| {
            file.take(MAX_EXTRACT_BYTES as u64 + 1)
                .read_to_end(&mut bytes)
        })
        .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    if bytes.len() > MAX_EXTRACT_BYTES {
        return Err("distribution extract exceeds 8 MiB".into());
    }
    String::from_utf8(bytes).map_err(|e| format!("{}: {e}", path.display()))
}

// Do not replace prior results or leave a partial set on cancellation.
#[derive(Default)]
struct Outputs(Vec<PathBuf>);

impl Outputs {
    fn write(&mut self, path: PathBuf, text: &str) -> Result<(), String> {
        let mut file = File::create_new(&path)
            .map_err(|e| format!("cannot create {}: {e}", path.display()))?;
        self.0.push(path);
        file.write_all(text.as_bytes())
            .map_err(|e| format!("cannot write distribution output: {e}"))
    }
}

impl Drop for Outputs {
    fn drop(&mut self) {
        for path in &self.0 {
            let _ = std::fs::remove_file(path);
        }
    }
}

pub(super) fn run(
    args: &GenerateArgs,
    cancel: Option<InstallCancellation>,
) -> Result<String, String> {
    let stop = Arc::new(AtomicBool::new(false));
    if let Some(install) = cancel {
        install(stop.clone())?;
    }
    let checkpoint = || {
        if stop.load(Ordering::Relaxed) {
            Err("distribution generation cancelled".to_string())
        } else {
            Ok(())
        }
    };
    checkpoint()?;
    let request = serde_json::from_str(&read_text(&args.request)?)
        .map_err(|e| format!("{}: {e}", args.request.display()))?;
    let input = streets(
        args.osm
            .as_deref()
            .ok_or("distribution generation requires --osm")?,
    )?;
    let upstream = args
        .upstream
        .as_deref()
        .map(|path| balanced_module(deserialize_module(&read_text(path)?)?))
        .transpose()?;
    let mut session = Session::new(request, &input, upstream.as_ref().map(PioModule::value))
        .map_err(|e| e.to_string())?;
    drop((input, upstream));
    while session.progress() != Progress::Done {
        checkpoint()?;
        session.step().map_err(|e| e.to_string())?;
    }
    checkpoint()?;
    let report = session.report().map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&args.out)
        .map_err(|e| format!("cannot create {}: {e}", args.out.display()))?;
    let mut outputs = Outputs::default();
    let mut files = Vec::new();
    for f in report.feeders.iter().filter(|f| f.passed) {
        checkpoint()?;
        let net = session
            .snapshot(f.feeder, Demand::Fraction(1.))
            .map_err(|e| e.to_string())?;
        let module = PioModule::new(PioValue::MulticonductorNetwork(net));
        tellegen::validate_mc_module(&module)?;
        let name = format!("feeder-{}.pio.json", f.feeder);
        outputs.write(args.out.join(&name), &serialize_module(&module)?)?;
        files.push(name);
    }
    checkpoint()?;
    let summary = args.out.join("report.json");
    outputs.write(
        summary.clone(),
        &serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?,
    )?;
    files.push("report.json".into());
    checkpoint()?;
    outputs.0.clear();
    if !report.passed {
        return Err(format!(
            "one or more feeders failed design checks. See {}",
            summary.display()
        ));
    }
    Ok(serde_json::json!({
        "layer":"distribution", "out":args.out.display().to_string(), "files":files,
        "stations":report.stations.len(), "feeders":report.feeders.len(),
        "document_sha256":report.osm.document_sha256
    })
    .to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::synth::parse_generate_args;

    #[test]
    fn cancellation_precedes_reading_or_writing_files() {
        let args = [
            "--layer",
            "distribution",
            "--request",
            "r",
            "--osm",
            "o",
            "--out",
            "d",
        ]
        .map(str::to_owned);
        let parsed = parse_generate_args(&args).unwrap();
        let error = run(
            &parsed,
            Some(|stop| {
                stop.store(true, Ordering::Relaxed);
                Ok(())
            }),
        )
        .unwrap_err();
        assert!(error.contains("cancelled"));
    }
}
