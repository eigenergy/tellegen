//! Additional study instructions found in TARA decks.

pub(crate) mod lex;

#[path = "con_list.rs"]
pub(crate) mod con;
pub mod exc;
pub mod mon;

pub use con::read_con;
pub use exc::Exclusions;
pub use mon::read_mon;

use powerio::{BusId, SubsystemSet};

use crate::contingency::binding::{Binder, Bound, BusBound, FileElement};
use crate::contingency::model::DcModel;
use crate::contingency::monitor::Monitored;
use lex::BranchName;

pub const DIALECT: &str = "tara";

/// Bind monitors and resolve exclusion names before folding merged buses.
pub fn monitored(
    dc: &DcModel,
    mon: &str,
    sub: &SubsystemSet,
    exclusions: Option<&Exclusions>,
) -> Result<Monitored, String> {
    let binder = dc.binding();
    let mut read = mon::read(&binder, mon, sub)?;
    if let Some(exclusions) = exclusions {
        exc::exclude(exclusions, &binder, &mut read);
    }
    read.fold()?.bound(dc)
}

impl Binder<'_> {
    pub(crate) fn find(&self, name: &BranchName) -> Result<FileElement, String> {
        let at = name
            .buses
            .iter()
            .map(|b| format!("bus {b}"))
            .collect::<Vec<_>>()
            .join(" to ");
        let ids: Vec<BusId> = name.buses.iter().map(|&b| BusId(b)).collect();
        match *ids.as_slice() {
            [a, b] => self.pair(a, b, &name.circuit),
            [a, b, c] => match self
                .index
                .transformer_3w_rows([a, b, c], &name.circuit)
                .as_slice()
            {
                [] => Err(format!(
                    "no three winding transformer at {at} circuit {}",
                    name.circuit
                )),
                &[row] => Ok(FileElement::Transformer3w(row)),
                many => Err(format!(
                    "{} three winding transformers at {at} circuit {}",
                    many.len(),
                    name.circuit
                )),
            },
            _ => Err(format!(
                "a branch names two or three buses, not {}",
                ids.len()
            )),
        }
    }

    pub(crate) fn bind(&self, name: &BranchName) -> Result<Bound, String> {
        Ok(self.place(self.find(name)?))
    }
}
