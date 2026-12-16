//! Write a single multiconductor input or result through PowerIO.
//!
//! Call once per feeder. The first artifact is the entry file. Keep the
//! remaining paths beside it, including `buscoords.csv` for a located DSS case.

use std::io::Write;

use flate2::{Compression, GzBuilder};
use powerio::{
    Destination, Diagnostic, DiagnosticCode, DiagnosticSeverity, EmittedOutput, Fidelity,
    MulticonductorNetwork, PioModule, PioValue,
};
use powerio_dist::{DistSourceFormat, DistTargetFormat};
use serde::{Deserialize, Serialize};

use crate::{EngineError, ErrorCode};

mod pairs;
mod planning;
mod prune;
pub use planning::{LineLimits, PlanningLimits, Provenance, VoltageLimits};

/// Apply the browser's per-file ceiling to both raw and compressed outputs.
pub const MAX_FILE_BYTES: usize = 128 * 1024 * 1024;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
#[non_exhaustive]
pub struct ExportOptions {
    /// One timestamp-free gzip member per artifact.
    pub gzip: bool,
    /// May lower the default limit for a smaller destination.
    pub max_file_bytes: usize,
    /// Apply to a copy of a network. Calculations retain their original limits.
    pub planning: PlanningLimits,
    /// Omit unreferenced, perfectly grounded neutral or earth terminals.
    pub prune_grounded: bool,
}

impl Default for ExportOptions {
    fn default() -> Self {
        Self {
            gzip: false,
            max_file_bytes: MAX_FILE_BYTES,
            planning: PlanningLimits::default(),
            prune_grounded: true,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct File {
    /// Relative to the export directory. Preserve this path on extraction.
    pub name: String,
    pub bytes: Vec<u8>,
}

#[derive(Debug)]
#[non_exhaustive]
pub struct DistributionExport {
    pub format: String,
    /// Extension of the entry file, including `.gz` when requested.
    pub extension: String,
    /// Entry file followed by companions in path order.
    pub files: Vec<File>,
    /// Writer findings. Import diagnostics stay with the original module.
    pub diagnostics: Vec<Diagnostic>,
    /// Describes PowerIO's treatment of the input before optional compression.
    /// A canonical write alone does not establish electrical equivalence.
    pub fidelity: Fidelity,
    pub provenance: Provenance,
}

fn invalid(message: impl ToString) -> EngineError {
    EngineError::new(ErrorCode::InvalidRequest, message.to_string())
}

fn unsupported(message: impl ToString) -> EngineError {
    EngineError::new(ErrorCode::Unsupported, message.to_string())
}

/// Source network of each multiconductor value accepted by the case viewer.
pub fn network(value: &PioValue) -> Option<&MulticonductorNetwork> {
    match value {
        PioValue::MulticonductorNetwork(net) => Some(net),
        PioValue::McAcPfInstance(instance) => Some(instance.network()),
        PioValue::McAcOpfInstance(instance) => Some(instance.network()),
        PioValue::McAcPfSolution(solution) => Some(solution.network()),
        PioValue::McAcOpfSolution(solution) => Some(solution.network()),
        _ => None,
    }
}

fn warning(code: &str, message: impl Into<String>) -> Result<Diagnostic, EngineError> {
    let code = DiagnosticCode::new(format!("PARTNER.TELLEGEN.{code}")).map_err(invalid)?;
    Ok(Diagnostic::new(
        code,
        DiagnosticSeverity::Warning,
        message.into(),
    ))
}

fn cautions(
    net: &MulticonductorNetwork,
    target: DistTargetFormat,
    diagnostics: &mut Vec<Diagnostic>,
) -> Result<(), EngineError> {
    use DistTargetFormat::*;
    if matches!(target, PmdMathJson | CimDist | RavensJson)
        && net.transformers().iter().any(|t| {
            t.phases == 1 && t.windings.len() == 3 && t.windings[1].bus == t.windings[2].bus
        })
    {
        diagnostics.push(warning("CENTER_TAP_FIDELITY", format!(
            "{} can change center-tap connections or impedances. Check winding powers and terminal voltages before using the converted case.",target.name()
        ))?);
    }
    if matches!(target, Gridlabd | GridlabdArras)
        && net.source_format() == &Some(DistSourceFormat::Dss)
    {
        diagnostics.push(warning("DSS_GRIDLABD_FIDELITY",
            "Check OpenDSS controls, neutral grounding and line impedances after conversion to GridLAB-D.")?);
    }
    Ok(())
}

fn check_size(name: &str, size: usize, limit: usize) -> Result<(), EngineError> {
    if size > limit {
        return Err(EngineError::new(ErrorCode::OutOfRange,format!(
            "{name} needs {size} bytes, above the {limit}-byte file limit. Export one feeder at a time."
        )));
    }
    Ok(())
}

fn encode(mut file: File, options: &ExportOptions) -> Result<File, EngineError> {
    check_size(&file.name, file.bytes.len(), options.max_file_bytes)?;
    if options.gzip {
        let mut encoder = GzBuilder::new()
            .mtime(0)
            .operating_system(255)
            .write(Vec::new(), Compression::default());
        file.bytes = encoder
            .write_all(&file.bytes)
            .and_then(|()| encoder.finish())
            .map_err(|e| EngineError::new(ErrorCode::Internal, e.to_string()))?;
        file.name.push_str(".gz");
        check_size(&file.name, file.bytes.len(), options.max_file_bytes)?;
    }
    Ok(file)
}

/// Write one distribution case without editing the input. PowerIO provides
/// the format grammar, unit conversion, coordinate files and writer findings.
/// A caller writing several feeders can release one result before requesting
/// the next. A file over budget is rejected before any artifact is returned.
pub fn export(
    module: &PioModule<PioValue>,
    format: &str,
    options: &ExportOptions,
) -> Result<DistributionExport, EngineError> {
    if !(1..=MAX_FILE_BYTES).contains(&options.max_file_bytes) {
        return Err(invalid(format!(
            "max_file_bytes must be in 1..={MAX_FILE_BYTES}"
        )));
    }
    let net = network(module.value()).ok_or_else(|| {
        unsupported(format!(
            "expected a multiconductor network, calculation or result, received {}",
            module.value().type_name()
        ))
    })?;
    let target = powerio_dist::parse_dist_target_format(format)
        .filter(|f| {
            matches!(
                f,
                DistTargetFormat::Dss
                    | DistTargetFormat::BmopfJson
                    | DistTargetFormat::PmdJson
                    | DistTargetFormat::PmdMathJson
                    | DistTargetFormat::CimDist
                    | DistTargetFormat::RavensJson
                    | DistTargetFormat::Gridlabd
                    | DistTargetFormat::GridlabdArras
            )
        })
        .ok_or_else(|| unsupported(format!("unsupported distribution format {format:?}")))?;
    let format = target.name();
    let extension = powerio::resolve_format(format)
        .and_then(|f| f.extension)
        .ok_or_else(|| unsupported(format!("no file extension for {format}")))?;
    let entry = format!("case.{extension}");
    let destination = Destination::memory(entry.clone()).map_err(invalid)?;
    let editable = matches!(module.value(), PioValue::MulticonductorNetwork(_));
    let (net, provenance) = planning::prepare(net, editable, target, options)?;
    // A network export always uses the typed values, including attached
    // coordinates. The facade adds omission diagnostics for calculations.
    let emitted = match module.value() {
        PioValue::MulticonductorNetwork(_) => {
            powerio_dist::emit(&PioModule::new(net.clone()), target, destination)
        }
        _ => powerio::emit(module, format, destination),
    }
    .map_err(unsupported)?;
    let fidelity = emitted.fidelity();
    let mut diagnostics = emitted.diagnostics().to_vec();
    cautions(&net, target, &mut diagnostics)?;
    provenance.cautions(&net, target, &mut diagnostics)?;
    let EmittedOutput::Memory { artifacts } = emitted.into_output() else {
        return Err(EngineError::new(
            ErrorCode::Internal,
            "expected in-memory distribution files",
        ));
    };
    let root = format!("{entry}/");
    let mut files = Vec::with_capacity(artifacts.len());
    for artifact in artifacts {
        let path = artifact.name().as_str();
        let name = path.strip_prefix(&root).unwrap_or(path).to_owned();
        files.push(File {
            name,
            bytes: artifact.into_bytes(),
        });
    }
    files.sort_unstable_by(|a, b| (a.name != entry, &a.name).cmp(&(b.name != entry, &b.name)));
    if files.first().is_none_or(|f| f.name != entry) {
        return Err(EngineError::new(
            ErrorCode::Internal,
            format!("PowerIO did not produce {entry}"),
        ));
    }
    let files = files
        .into_iter()
        .map(|file| encode(file, options))
        .collect::<Result<_, _>>()?;
    Ok(DistributionExport {
        format: format.to_owned(),
        extension: if options.gzip {
            format!("{extension}.gz")
        } else {
            extension.into()
        },
        files,
        diagnostics,
        fidelity,
        provenance,
    })
}
