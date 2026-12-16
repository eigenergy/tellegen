//! Use the same failure codes as other Tellegen engine entry points.

use crate::{EngineError, ErrorCode};

pub(crate) type Result<T> = std::result::Result<T, EngineError>;

pub(crate) fn invalid(reason: impl std::fmt::Display) -> EngineError {
    EngineError::new(ErrorCode::InvalidInput, reason.to_string())
}

pub(crate) fn unsupported(reason: impl Into<String>) -> EngineError {
    EngineError::new(ErrorCode::Unsupported, reason)
}
