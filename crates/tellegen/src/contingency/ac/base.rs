use serde::{Deserialize, Serialize};

use crate::contingency::ac::closure::{Closure, CLOSURE_MVA};
use crate::contingency::ac::engine::AcScreener;
use crate::contingency::ac::model::AcModel;
use crate::contingency::ac::newton::PfOptions;
use crate::contingency::ac::{staged_power_flow, StageReport};
use crate::contingency::basis::Basis;
use crate::contingency::error::{invalid, Result};
use crate::contingency::prepare::Prepare;
use crate::{EngineError, ErrorCode};

pub const STAGE_TOLERANCE: f64 = 1e-6;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[non_exhaustive]
pub enum AcBase {
    #[default]
    Case,

    Stored {
        #[serde(default = "closure_mva")]
        min_mva: f64,
    },
}

fn closure_mva() -> f64 {
    CLOSURE_MVA
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct AcSetup {
    pub prepare: Prepare,
    pub base: AcBase,
    #[serde(flatten)]
    pub pf: PfOptions,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[non_exhaustive]
pub struct BringUp {
    pub closure: Closure,

    pub stages: Vec<StageReport>,
}

/// A failed base solve retains the completed control stages for diagnosis.
#[derive(Clone, Debug)]
pub struct BaseFailure {
    pub error: EngineError,
    pub bring_up: Option<Box<BringUp>>,
}

impl From<EngineError> for BaseFailure {
    fn from(error: EngineError) -> Self {
        Self {
            error,
            bring_up: None,
        }
    }
}

impl std::fmt::Display for BaseFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.error.fmt(f)
    }
}
impl std::error::Error for BaseFailure {}

impl AcScreener {
    pub fn prepared(
        network: &powerio::BalancedNetwork,
        basis: Basis,
        setup: &AcSetup,
    ) -> Result<Self> {
        Self::brought_up(
            AcModel::prepared(network, &setup.prepare)?,
            basis,
            setup.base,
            &setup.pf,
        )
        .map_err(|e| e.error)
    }

    pub fn brought_up(
        mut model: AcModel,
        basis: Basis,
        base: AcBase,
        pf: &PfOptions,
    ) -> std::result::Result<Self, BaseFailure> {
        pf.validate()?;
        let AcBase::Stored { min_mva } = base else {
            return Self::new(model, basis, pf).map_err(Into::into);
        };
        if !min_mva.is_finite() || min_mva < 0. {
            return Err(invalid(
                "stored-state closure requires a finite, nonnegative MVA tolerance",
            )
            .into());
        }
        if model.dc.preparation.closure.is_none() {
            let closure = model.closure(&basis, min_mva)?;
            model.hold(&closure)?;
        }
        let stages = staged_power_flow(&mut model, &basis, pf.tolerance.max(STAGE_TOLERANCE))?;
        let report = BringUp {
            closure: model.dc.preparation.closure.clone().unwrap_or_default(),
            stages,
        };
        if let Some(stage) = report.stages.iter().find(|s| !s.came_up()) {
            let unsettled = if stage.unsettled.is_empty() {
                String::new()
            } else {
                format!(" with {:?} unsettled", stage.unsettled)
            };
            return Err(BaseFailure {
                error: EngineError::new(ErrorCode::NotConverged,format!(
                    "the base case does not come up from its stored state: stage '{}' {:?} after {} iterations{unsettled}",
                    stage.stage, stage.status, stage.iterations
                )),
                bring_up: Some(Box::new(report)),
            });
        }
        match Self::new(model, basis, pf) {
            Ok(mut screener) => {
                screener.bring_up = Some(report);
                Ok(screener)
            }
            Err(e) => Err(BaseFailure {
                error: e,
                bring_up: Some(Box::new(report)),
            }),
        }
    }
}
