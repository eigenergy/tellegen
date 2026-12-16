//! Additional study instructions found in TARA decks.

#[path = "con_list.rs"]
pub(crate) mod con;
pub(crate) mod lex;
pub use con::read_con;
pub const DIALECT: &str = "tara";
