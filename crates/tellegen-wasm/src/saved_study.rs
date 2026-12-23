//! A saved analysis held by one browser worker. Each operation returns its
//! manifest and result; the caller requests only payloads it does not have.
use super::{install_panic_hook, jserr, study_err, study_set_timeout};
use serde::Serialize;
use std::collections::BTreeMap;
use tellegen::document::{ArtifactKind, StudyBundle, StudyDocument};
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
pub struct SavedStudySession(StudyBundle);

#[wasm_bindgen]
impl SavedStudySession {
    pub fn create(text: &str) -> Result<SavedStudySession, JsValue> {
        install_panic_hook();
        let request = serde_json::from_str(text).map_err(jserr)?;
        tellegen::study_ops::try_create_study(request)
            .map(Self)
            .map_err(study_err)
    }

    pub fn open(text: &str) -> Result<SavedStudySession, JsValue> {
        install_panic_hook();
        StudyBundle::import(text).map(Self).map_err(jserr)
    }

    pub fn manifest(&self) -> Result<String, JsValue> {
        #[derive(Serialize)]
        struct Manifest<'a> {
            document: &'a StudyDocument,
            artifacts: BTreeMap<&'a str, &'a ArtifactKind>,
        }
        serde_json::to_string(&Manifest {
            document: &self.0.document,
            artifacts: self
                .0
                .artifacts
                .iter()
                .map(|(id, a)| (id.as_str(), &a.kind))
                .collect(),
        })
        .map_err(jserr)
    }

    pub fn artifact_text(&self, id: &str) -> Result<String, JsValue> {
        self.0
            .artifacts
            .get(id)
            .map(|a| a.text.clone())
            .ok_or_else(|| jserr("Unknown saved study artifact"))
    }

    pub async fn run(
        &mut self,
        text: String,
        cancelled: js_sys::Function,
    ) -> Result<String, JsValue> {
        let request = serde_json::from_str(&text).map_err(jserr)?;
        let result = tellegen::study_ops::execute_study_async(&mut self.0, request, || {
            let cancelled = cancelled.clone();
            async move {
                let promise =
                    js_sys::Promise::new(&mut |resolve, _| study_set_timeout(&resolve, 0));
                let _ = wasm_bindgen_futures::JsFuture::from(promise).await;
                cancelled
                    .call0(&JsValue::NULL)
                    .ok()
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true)
            }
        })
        .await
        .map_err(jserr)?;
        serde_json::to_string(&result.output(&self.0).map_err(jserr)?).map_err(jserr)
    }
}

/// Restore IndexedDB blobs one at a time. A partially loaded document cannot
/// run operations. Finish checks every hash, electrical identity and reference.
#[wasm_bindgen]
pub struct SavedStudyLoader(StudyBundle);

#[wasm_bindgen]
impl SavedStudyLoader {
    #[wasm_bindgen(constructor)]
    pub fn new(document_json: &str) -> Result<SavedStudyLoader, JsValue> {
        install_panic_hook();
        Ok(Self(StudyBundle {
            document: serde_json::from_str(document_json).map_err(jserr)?,
            artifacts: BTreeMap::new(),
        }))
    }

    pub fn add(&mut self, id: String, kind: &str, text: String) -> Result<(), JsValue> {
        let kind = match kind {
            "powerio_ir" => ArtifactKind::PowerioIr,
            "geo_layer" => ArtifactKind::GeoLayer,
            "evidence" => ArtifactKind::Evidence,
            _ => return Err(jserr("Unsupported saved artifact kind")),
        };
        let artifact = tellegen::document::StudyArtifact { kind, text };
        if self.0.artifacts.insert(id, artifact).is_some() {
            return Err(jserr("Duplicate saved artifact ID"));
        }
        Ok(())
    }

    pub fn finish(mut self) -> Result<SavedStudySession, JsValue> {
        self.0.validate().map_err(jserr)?;
        self.0.document.version = tellegen::document::STUDY_VERSION;
        Ok(SavedStudySession(self.0))
    }
}
