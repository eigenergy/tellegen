//! The caller supplies all deck contents, including any virtual files.

use super::{invalid, Result};
use serde::Deserialize;
use std::collections::BTreeMap;
use tellegen::contingency::{
    parse_mon, parse_sub, tara, ContingencyList, DcModel, Monitored, Note, SubsystemSet,
};

#[derive(Default, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Dialect {
    #[default]
    Psse,
    Tara,
}

impl Dialect {
    fn read_con(&self, text: &str) -> Result<ContingencyList> {
        match self {
            Self::Psse => ContingencyList::parse_con(text),
            Self::Tara => tara::read_con(text),
        }
        .map_err(invalid)
    }
}

/// Keep automatic rules and unresolved equipment references in source order.
pub(super) fn parse_list(request_json: &str) -> Result<ContingencyList> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct ListInput {
        con: String,
        #[serde(default)]
        dialect: Dialect,
    }
    let input: ListInput = super::read_request(request_json)?;
    input.dialect.read_con(&input.con)
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Deck {
    dialect: Dialect,
    con: Option<String>,
    sub: Option<String>,
    mon: Option<String>,
    exc: Option<String>,
    includes: BTreeMap<String, String>,
}

#[derive(Default)]
pub(super) struct Bound {
    pub list: Option<ContingencyList>,
    pub monitored: Option<Monitored>,
    pub notes: Vec<Note>,
}

impl Deck {
    pub fn bind(self, dc: &DcModel) -> Result<Bound> {
        if self.exc.is_some() && (self.mon.is_none() || !matches!(self.dialect, Dialect::Tara)) {
            return Err(invalid("exclusions require a TARA monitor file"));
        }
        if self.exc.is_none() && !self.includes.is_empty() {
            return Err(invalid("include files require an exclusion file"));
        }
        if self.includes.len() > 256
            || self.includes.keys().any(|name| {
                name.len() > 255
                    || name.contains(['\\', ':'])
                    || name.chars().any(char::is_control)
                    || name.split('/').any(|part| matches!(part, "" | "." | ".."))
            })
        {
            return Err(invalid(
                "supply up to 256 relative include names using slash-separated components",
            ));
        }
        if self.sub.is_some() && self.con.is_none() && self.mon.is_none() {
            return Err(invalid(
                "a subsystem file needs a contingency or monitor file",
            ));
        }
        let (sub, mut notes) = match &self.sub {
            Some(text) => parse_sub(text).map_err(invalid)?,
            None => (SubsystemSet::default(), Vec::new()),
        };
        let monitored = match &self.mon {
            None => None,
            Some(text) => Some(match self.dialect {
                Dialect::Psse => {
                    let (mon, findings) = parse_mon(text).map_err(invalid)?;
                    notes.extend(findings);
                    Monitored::resolve_dc(dc, &mon, &sub).map_err(invalid)?
                }
                Dialect::Tara => {
                    let exclusions = self
                        .exc
                        .as_deref()
                        .map(|text| {
                            tara::Exclusions::with_includes("study.exc", text, &self.includes)
                        })
                        .transpose()
                        .map_err(invalid)?;
                    tara::monitored(dc, text, &sub, exclusions.as_ref()).map_err(invalid)?
                }
            }),
        };
        if let Some(selection) = &monitored {
            notes.extend(selection.notes.iter().cloned());
        }
        let list = match self.con {
            None => None,
            Some(text) => {
                let mut list = self.dialect.read_con(&text)?;
                if self.sub.is_some() {
                    list = list.with_subsystems(sub);
                }
                let expanded = list.expanded(&dc.equipment_index());
                notes.extend(expanded.notes.iter().cloned());
                Some(expanded)
            }
        };
        Ok(Bound {
            list,
            monitored,
            notes,
        })
    }
}
