use crate::contingency::tara::con::{
    dispatch_opening, named_buses, names_branch, text_action, TextAction,
};
use powerio::{BusId, Diagnostic, PsseEquipmentIndex, UnresolvedReason};
pub use powerio::{ContingencyAction, ContingencyCase, ContingencySet, SubsystemSet};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
/// Action family used to group a screen by equipment type.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum ContingencyKind {
    Branch,
    Generator,
    Shunt,

    Load,

    Bus,

    Mixed,

    Unsupported,

    Empty,
}

fn action_kind(action: &ContingencyAction) -> Option<ContingencyKind> {
    Some(match action {
        ContingencyAction::OpenBranch { .. } | ContingencyAction::OpenThreeWinding { .. } => {
            ContingencyKind::Branch
        }
        ContingencyAction::Unrecognized { text } => match text_action(text) {
            Some(TextAction::OpenWinding { .. }) => ContingencyKind::Branch,
            Some(TextAction::Close) => return None,
            None if names_branch(text) => ContingencyKind::Branch,
            None => return named_buses(text).and_then(|named| action_kind(&named.stated)),
        },
        ContingencyAction::DisconnectBus { .. } => ContingencyKind::Bus,
        ContingencyAction::RemoveMachine { .. }
        | ContingencyAction::AddMachine { .. }
        | ContingencyAction::ChangeGeneration { .. } => ContingencyKind::Generator,
        ContingencyAction::ChangeLoad { .. } | ContingencyAction::RemoveLoad { .. } => {
            ContingencyKind::Load
        }
        ContingencyAction::RemoveShunt { .. } | ContingencyAction::RemoveSwitchedShunt { .. } => {
            ContingencyKind::Shunt
        }
        _ => return None,
    })
}

/// Classify all actions together. An unknown action takes precedence.
pub fn contingency_kind(case: &ContingencyCase) -> ContingencyKind {
    let mut kind: Option<ContingencyKind> = None;
    for action in &case.actions {
        let Some(this) = action_kind(action) else {
            return ContingencyKind::Unsupported;
        };
        kind = Some(match kind {
            None => this,
            Some(k) if k == this => k,
            Some(_) => ContingencyKind::Mixed,
        });
    }
    kind.unwrap_or(ContingencyKind::Empty)
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
/// A PowerIO finding or an explanation of a study restriction.
pub struct Note {
    pub code: String,
    pub message: String,
}

impl From<&Diagnostic> for Note {
    fn from(diagnostic: &Diagnostic) -> Self {
        Note {
            code: diagnostic.code().to_string(),
            message: diagnostic.message().to_string(),
        }
    }
}

impl Note {
    pub(crate) fn new(code: &str, message: String) -> Note {
        Note {
            code: code.to_string(),
            message,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[non_exhaustive]
/// Source cases and the findings that qualify their use.
pub struct ContingencyList {
    #[serde(flatten)]
    pub set: ContingencySet,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<Note>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subsystems: Option<SubsystemSet>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dialect: Option<String>,
}

impl ContingencyList {
    pub fn new(cases: Vec<ContingencyCase>) -> Self {
        Self::from_set(ContingencySet {
            cases,
            ..ContingencySet::default()
        })
    }

    pub fn from_set(set: ContingencySet) -> Self {
        ContingencyList {
            set,
            notes: Vec::new(),
            subsystems: None,
            dialect: None,
        }
    }

    /// Parse a standard contingency set and retain the reader diagnostics.
    pub fn parse_con(text: &str) -> Result<Self, String> {
        check_size(text)?;
        let parsed = ContingencySet::parse(text).map_err(|e| e.to_string())?;
        Ok(ContingencyList {
            set: parsed.set,
            notes: parsed.diagnostics.iter().map(Note::from).collect(),
            subsystems: None,
            dialect: None,
        })
    }

    /// Attach the named subsystem definitions used by automatic cases.
    pub fn with_subsystems(mut self, subsystems: SubsystemSet) -> Self {
        self.subsystems = Some(subsystems);
        self
    }

    pub fn cases(&self) -> &[ContingencyCase] {
        &self.set.cases
    }
}

/// Read a subsystem set. Identify dispatch rules that require a further optimization.
pub fn parse_sub(text: &str) -> Result<(SubsystemSet, Vec<Note>), String> {
    check_size(text)?;
    let parsed = SubsystemSet::parse(text).map_err(|e| e.to_string())?;
    let mut notes: Vec<Note> = parsed.diagnostics.iter().map(Note::from).collect();
    let unrecognized: HashMap<usize, usize> = notes
        .iter()
        .enumerate()
        .filter(|(_, note)| note.code == "READ.SUB.STATEMENT_UNRECOGNIZED")
        .filter_map(|(i, note)| {
            let (number, _) = note.message.strip_prefix("line ")?.split_once(':')?;
            Some((number.parse().ok()?, i))
        })
        .collect();
    for subsystem in &parsed.set.subsystems {
        let kept = subsystem
            .retained
            .iter()
            .chain(subsystem.groups.iter().flat_map(|g| g.retained.iter()));
        for statement in kept {
            let mut alone = powerio::Subsystem::default();
            alone.retained.push(statement.clone());
            if alone.calc_dispatch_rules().is_empty() {
                continue;
            }
            let note = Note::new(
                "TARA.SUB.DISPATCH_NOT_MODELED",
                format!(
                    "line {}: subsystem '{}': {} cannot change a fixed dispatch",
                    statement.line,
                    subsystem.name,
                    statement
                        .text
                        .split_whitespace()
                        .collect::<Vec<_>>()
                        .join(" ")
                ),
            );
            match unrecognized.get(&statement.line) {
                Some(&i) => notes[i] = note,
                None => notes.push(note),
            }
        }
    }
    Ok((parsed.set, notes))
}
fn statement(action: &ContingencyAction) -> String {
    action
        .to_con_statement()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn screened_set_reason(case: &ContingencyCase) -> Option<String> {
    case.actions.iter().find_map(|action| match action {
        ContingencyAction::OpenBranch { .. }
        | ContingencyAction::OpenThreeWinding { .. }
        | ContingencyAction::DisconnectBus { .. }
        | ContingencyAction::RemoveMachine { .. }
        | ContingencyAction::AddMachine { .. }
        | ContingencyAction::RemoveShunt { .. }
        | ContingencyAction::RemoveSwitchedShunt { .. }
        | ContingencyAction::RemoveLoad { .. }
        | ContingencyAction::ChangeLoad { .. }
        | ContingencyAction::ChangeGeneration { .. } => None,
        ContingencyAction::Unrecognized { text } => match text_action(text) {
            Some(TextAction::OpenWinding { .. }) => None,
            Some(TextAction::Close) => Some(format!("unsupported: {}", statement(action))),
            None => match dispatch_opening(text) {
                Some(opening) => Some(format!(
                    "not_screened: {opening} (a dispatch block, which the screen does not apply)"
                )),
                None if names_branch(text) || named_buses(text).is_some() => None,
                None => Some(format!("unrecognized: {}", statement(action))),
            },
        },
        other => Some(format!("not_screened: {}", statement(other))),
    })
}

fn bus_by_name(index: &PsseEquipmentIndex<'_>, name: &str) -> Result<BusId, UnresolvedReason> {
    let probe = ContingencySet {
        cases: vec![ContingencyCase {
            name: String::new(),
            actions: vec![ContingencyAction::Unrecognized {
                text: format!("DISCONNECT BUS {name}"),
            }],
        }],
        ..ContingencySet::default()
    };
    let resolution = probe.resolve_with(index);
    let case = &resolution.cases[0];
    if let Some(unbound) = case.unresolved.first() {
        return Err(unbound.reason);
    }
    match case.components.first() {
        Some(bus) if bus.component_type == "bus" => Ok(index.network().buses()[bus.row].id),
        _ => Err(UnresolvedReason::Unrecognized),
    }
}

fn restate_names(set: &ContingencySet, index: &PsseEquipmentIndex<'_>) -> Option<ContingencySet> {
    let mut out: Option<ContingencySet> = None;
    let mut found: HashMap<String, Result<BusId, UnresolvedReason>> = HashMap::new();
    for (i, case) in set.cases.iter().enumerate() {
        for (j, action) in case.actions.iter().enumerate() {
            let ContingencyAction::Unrecognized { text } = action else {
                continue;
            };
            if text_action(text).is_some() {
                continue;
            }
            let Some(named) = named_buses(text) else {
                continue;
            };
            let restated = named.restate(|name| {
                *found
                    .entry(name.to_string())
                    .or_insert_with(|| bus_by_name(index, name))
            });
            if let Ok(restated) = restated {
                out.get_or_insert_with(|| set.clone()).cases[i].actions[j] = restated;
            }
        }
    }
    out
}

fn expand_with(list: &ContingencyList, index: &PsseEquipmentIndex<'_>) -> Option<ContingencyList> {
    let subsystems = list.subsystems.as_ref()?;
    if list.set.automatic.is_empty() {
        return None;
    }
    let expanded = list.set.expand_with(index, subsystems);
    let mut notes = list.notes.clone();
    notes.extend(expanded.diagnostics.iter().map(Note::from));
    Some(ContingencyList {
        set: expanded.set,
        notes,
        subsystems: list.subsystems.clone(),
        dialect: list.dialect.clone(),
    })
}

pub(crate) fn check_size(text: &str) -> Result<(), String> {
    if text.len() > 16 * 1024 * 1024 {
        return Err("a study file exceeds 16 MiB".into());
    }
    for (i, line) in text.lines().enumerate() {
        if i >= 250_000 {
            return Err("a study file exceeds 250000 lines".into());
        }
        if line.len() > 64 * 1024 {
            return Err(format!("study line {} exceeds 64 KiB", i + 1));
        }
    }
    Ok(())
}

impl ContingencyList {
    /// Expand automatic cases and replace resolvable named bus operands
    /// using one source index. The original list remains available for export.
    /// Keep unresolved specifications and their diagnostics in the result.
    pub fn expanded(&self, index: &PsseEquipmentIndex<'_>) -> Self {
        let mut list = expand_with(self, index).unwrap_or_else(|| self.clone());
        if list.subsystems.is_none() && !list.set.automatic.is_empty() {
            list.notes.push(Note::new(
                "CONTINGENCY.SUBSYSTEM_REQUIRED",
                format!(
                    "{} automatic selections need subsystem definitions",
                    list.set.automatic.len()
                ),
            ));
        }
        if let Some(restated) = restate_names(&list.set, index) {
            list.set = restated;
        }
        list
    }

    /// Return the first action in each case that requires unsupported
    /// controls. Row numbers are zero-based. A pass only checks the action
    /// vocabulary, before equipment binding or physical validation.
    pub fn unsupported_actions(&self) -> impl Iterator<Item = (usize, String)> + '_ {
        self.cases()
            .iter()
            .enumerate()
            .filter_map(|(row, case)| screened_set_reason(case).map(|reason| (row, reason)))
    }
}

pub(crate) mod resolve;
pub(crate) use resolve::{expand_list, resolve_list, ResolvedCase};

pub use rows::*;
mod rows;

#[cfg(test)]
pub(crate) use resolve::CaseHead;
pub(crate) use resolve::ResolvedList;
