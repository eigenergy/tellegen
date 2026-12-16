//! Translate original equipment rows to the prepared model and then to dense columns.

#[cfg(test)]
use std::cell::OnceCell;
use std::collections::HashMap;

use powerio::{BusId, PsseEquipmentIndex};

use crate::contingency::model::DcModel;
use crate::contingency::prepare::Placed;

pub(crate) struct Binder<'a> {
    dc: &'a DcModel,

    pub(crate) index: PsseEquipmentIndex<'a>,

    rows: HashMap<usize, usize>,

    buses: HashMap<usize, usize>,
    #[cfg(test)]
    generators: OnceCell<HashMap<usize, usize>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum FileElement {
    Branch(usize),
    Switch(usize),
    Transformer3w(usize),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Bound {
    Branches(Vec<usize>),

    Gone(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum BusBound {
    Dense(usize),

    Gone(String),
}

impl<'a> Binder<'a> {
    pub(crate) fn new(dc: &'a DcModel) -> Self {
        // Placement maps original rows to prepared rows. Dense IDs are one-based prepared rows.
        let rows = dc
            .branch_source_rows
            .iter()
            .enumerate()
            .filter_map(|(dense, row)| row.map(|_| (dc.branch_ids[dense] - 1, dense)))
            .collect();
        let buses = dc
            .bus_ids
            .iter()
            .enumerate()
            .map(|(k, &id)| (id, k))
            .collect();
        Binder {
            dc,
            index: dc.equipment_index(),
            rows,
            buses,
            #[cfg(test)]
            generators: OnceCell::new(),
        }
    }

    pub(crate) fn dc(&self) -> &'a DcModel {
        self.dc
    }

    pub(crate) fn parsed(&self) -> &'a powerio::BalancedNetwork {
        self.index.network()
    }

    pub(crate) fn row(&self, component: &str, row: usize) -> Placed {
        self.dc.place(component, row)
    }

    pub(crate) fn carrier(&self, id: usize) -> usize {
        self.dc.carrier(id)
    }

    pub(crate) fn dense_branch(&self, row: usize) -> Option<usize> {
        self.rows.get(&row).copied()
    }

    pub(crate) fn dense_bus(&self, id: usize) -> Option<usize> {
        self.buses.get(&id).copied()
    }

    #[cfg(test)]
    pub(crate) fn dense_generator(&self, row: usize) -> Option<usize> {
        self.generators
            .get_or_init(|| {
                self.dc
                    .gen_source_rows
                    .iter()
                    .enumerate()
                    .filter_map(|(dense, row)| row.map(|_| (self.dc.gen_ids[dense] - 1, dense)))
                    .collect()
            })
            .get(&row)
            .copied()
    }

    // Match the equipment order of a PowerIO open-branch action.
    pub(crate) fn pair(&self, a: BusId, b: BusId, circuit: &str) -> Result<FileElement, String> {
        let describe = || format!("buses {a} and {b} circuit {circuit}");
        match self.index.branch_rows(a, b, circuit).as_slice() {
            &[row] => Ok(FileElement::Branch(row)),
            [] => match self.index.switch_rows(a, b, circuit).as_slice() {
                &[row] => Ok(FileElement::Switch(row)),
                [] => Err(format!("no branch or switch at {}", describe())),
                rows => Err(format!("{} switches at {}", rows.len(), describe())),
            },
            rows => Err(format!("{} branches at {}", rows.len(), describe())),
        }
    }

    pub(crate) fn place(&self, element: FileElement) -> Bound {
        match element {
            FileElement::Switch(row) => match self.dc.switch_branch(row) {
                Some(e) => Bound::Branches(vec![e as usize]),
                None => Bound::Gone(
                    "the switch is open, contracted or outside the retained network".into(),
                ),
            },
            FileElement::Branch(row) => match self.row("branch", row) {
                Placed::Row(row) => match self.dense_branch(row) {
                    Some(e) => Bound::Branches(vec![e]),
                    None => Bound::Gone("the branch is out of service".into()),
                },
                Placed::Gone(why) => Bound::Gone(why),
            },
            FileElement::Transformer3w(row) => match self.row("transformer_3w", row) {
                Placed::Row(row) => Bound::Branches(
                    self.dc.transformer_3w_windings[row]
                        .iter()
                        .map(|&e| e as usize)
                        .collect(),
                ),
                Placed::Gone(why) => Bound::Gone(why),
            },
        }
    }

    pub(crate) fn name(&self, element: FileElement) -> String {
        match element {
            FileElement::Switch(row) => {
                let switch = &self.parsed().switches()[row];
                format!(
                    "switch {}-{} circuit {}",
                    switch.from,
                    switch.to,
                    self.index.switch_ids()[row]
                )
            }
            FileElement::Branch(row) => {
                let b = &self.parsed().branches()[row];
                format!(
                    "branch {}-{} circuit {}",
                    b.from.0,
                    b.to.0,
                    self.index.circuit_ids()[row]
                )
            }
            FileElement::Transformer3w(row) => {
                let t = &self.parsed().transformers_3w()[row];
                let buses: Vec<String> = t.windings.iter().map(|w| w.bus.0.to_string()).collect();
                format!(
                    "three winding transformer {} circuit {}",
                    buses.join("-"),
                    self.index.transformer_3w_ids()[row]
                )
            }
        }
    }

    pub(crate) fn bus(&self, id: usize) -> Result<BusBound, String> {
        let row = self
            .index
            .bus_row(BusId(id))
            .ok_or_else(|| format!("bus {id} is not in the network"))?;
        let carrier = self.carrier(id);
        Ok(match self.dense_bus(carrier) {
            Some(k) => BusBound::Dense(k),

            None => {
                let at = self.index.bus_row(BusId(carrier)).unwrap_or(row);
                BusBound::Gone(match self.row("bus", at) {
                    Placed::Gone(why) => why,
                    Placed::Row(_) => format!("bus {id} is not in the screened network"),
                })
            }
        })
    }
}

impl DcModel {
    pub(crate) fn binding(&self) -> Binder<'_> {
        Binder::new(self)
    }
}
