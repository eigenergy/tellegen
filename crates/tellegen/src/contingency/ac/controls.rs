//! Reactive bounds and voltage regulation. A machine at a reactive
//! limit gives up its voltage constraint until the release test passes.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "mismatch", rename_all = "snake_case")]
#[non_exhaustive]
pub enum QLimits {
    Ignore,
    #[default]
    Immediately,
    AfterMismatch(f64),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Switching {
    #[default]
    All,
    OneAtATime,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QLimit {
    #[default]
    Free,
    Max,
    Min,
}

pub const MAX_FLIPS: u8 = 3;
pub(crate) const NO_SHUNT: u32 = u32::MAX;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Moves {
    #[default]
    None,
    Continuous,
    All,
}

impl Moves {
    pub fn allows(self, continuous: bool) -> bool {
        match self {
            Moves::None => false,
            Moves::Continuous => continuous,
            Moves::All => true,
        }
    }
}
