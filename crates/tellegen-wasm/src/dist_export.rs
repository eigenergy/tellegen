//! Transfer each distribution artifact as owned bytes. The response schema
//! covers the small manifest and the writer's structured findings.
use serde::Serialize;
use tellegen::dist_export::{export, ExportOptions, Provenance};
use wasm_bindgen::prelude::*;

use crate::{engine_err, ensure_input_text, jserr_code, ErrorCode, McInput, MAX_INPUT_BYTES};

#[derive(Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
struct DistExportFileInfo {
    name: String,
    byte_length: usize,
}

#[derive(Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
enum DistExportFidelity {
    Canonical,
    ExactSameFormat,
}

#[derive(Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub(crate) struct DistExportMetadata {
    format: String,
    extension: String,
    fidelity: DistExportFidelity,
    #[cfg_attr(feature = "schema", schemars(with = "Vec<crate::outputs::Object>"))]
    diagnostics: Vec<powerio::Diagnostic>,
    provenance: Provenance,
    files: Vec<DistExportFileInfo>,
}

/// The files belong to this export until taken, independent of the case.
#[wasm_bindgen]
pub struct DistExport {
    metadata: String,
    files: Vec<Option<Vec<u8>>>,
}

#[wasm_bindgen]
impl DistExport {
    pub fn take_metadata(&mut self) -> String {
        std::mem::take(&mut self.metadata)
    }

    pub fn file_count(&self) -> usize {
        self.files.len()
    }

    pub fn take_file(&mut self, index: usize) -> Result<Vec<u8>, JsValue> {
        self.files
            .get_mut(index)
            .and_then(Option::take)
            .ok_or_else(|| jserr_code(ErrorCode::OutOfRange, "unknown or already taken file"))
    }
}

#[wasm_bindgen]
impl McInput {
    /// Export one feeder without replacing the retained input or its findings.
    pub fn export_dist(&self, format: &str, options: &str) -> Result<DistExport, JsValue> {
        ensure_input_text(format)?;
        ensure_input_text(options)?;
        let options: ExportOptions =
            serde_json::from_str(options).map_err(|e| jserr_code(ErrorCode::InvalidRequest, e))?;
        let result = export(&self.0, format, &options).map_err(engine_err)?;
        let (files, buffers) = result
            .files
            .into_iter()
            .map(|f| {
                (
                    DistExportFileInfo {
                        name: f.name,
                        byte_length: f.bytes.len(),
                    },
                    Some(f.bytes),
                )
            })
            .unzip();
        let metadata = serde_json::to_string(&DistExportMetadata {
            format: result.format,
            extension: result.extension,
            fidelity: match result.fidelity {
                powerio::Fidelity::Canonical => DistExportFidelity::Canonical,
                powerio::Fidelity::ExactSameFormat => DistExportFidelity::ExactSameFormat,
            },
            diagnostics: result.diagnostics,
            provenance: result.provenance,
            files,
        })
        .map_err(|e| jserr_code(ErrorCode::Internal, e))?;
        if metadata.len() > MAX_INPUT_BYTES {
            return Err(jserr_code(
                ErrorCode::OutOfRange,
                "export metadata exceeds 128 MiB",
            ));
        }
        Ok(DistExport {
            metadata,
            files: buffers,
        })
    }
}
