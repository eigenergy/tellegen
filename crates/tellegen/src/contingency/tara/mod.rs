//! Additional study instructions found in TARA decks.

#[path = "con_list.rs"]
pub(crate) mod con;
pub mod exc;
pub(crate) mod lex;
pub use con::read_con;
pub use exc::Exclusions;
pub const DIALECT: &str = "tara";
