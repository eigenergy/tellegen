//! Named equipment outages and subsystem selections for transmission studies.
//!
//! PowerIO supplies the source model, equipment index, standard cases and
//! subsystem expansion. Retain case order even when several names coincide.

pub mod devices;
pub mod equipment;
mod error;
pub mod impedance;
pub mod list;
pub mod prepare;
pub mod tara;
pub use list::{
    contingency_kind, parse_sub, ContingencyAction, ContingencyCase, ContingencyKind,
    ContingencyList, ContingencySet, Note, SubsystemSet,
};

pub use prepare::{
    prepare, BusNumbering, Hvdc, IslandChoice, MergeRule, Origin, Placed, Prepare, PrepareReport,
    Prepared,
};

#[cfg(test)]
mod tests;
