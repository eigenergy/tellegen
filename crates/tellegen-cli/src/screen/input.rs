use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

use powerio::{BalancedNetwork, DiagnosticSeverity, PioModule};
use serde::de::{Error, MapAccess, Visitor};
use serde::Deserializer;
use tellegen::contingency::{
    parse_mon, parse_sub, tara, Basis, ContingencyList, Monitored, Note, SubsystemSet,
};
use tellegen::ir::{balanced_module, deserialize_module};

use super::args::Files;
use super::{invalid, Result};

const MAX_DECK: usize = 16 * 1024 * 1024;

fn read(mut source: impl Read, limit: usize) -> Result<String> {
    let mut text = String::new();
    source
        .by_ref()
        .take(limit as u64 + 1)
        .read_to_string(&mut text)
        .map_err(invalid)?;
    if text.len() > limit {
        return Err(invalid(format!("input exceeds {limit} bytes")));
    }
    Ok(text)
}

fn text(path: &Path, limit: usize) -> Result<String> {
    read(
        File::open(path).map_err(|e| invalid(format!("{}: {e}", path.display())))?,
        limit,
    )
    .map_err(|e| invalid(format!("{}: {e}", path.display())))
}

pub(super) fn network(path: &Path) -> Result<PioModule<BalancedNetwork>> {
    let module = if path == Path::new("-") {
        deserialize_module(&read(io::stdin().lock(), 128 * 1024 * 1024)?).map_err(invalid)?
    } else if path.to_string_lossy().ends_with(".pio.json") {
        powerio::deserialize(path).map_err(invalid)?
    } else {
        powerio::parse(path).map_err(invalid)?
    };
    let module = balanced_module(module).map_err(invalid)?;
    for d in module.diagnostics() {
        if d.severity() >= DiagnosticSeverity::Error {
            return Err(invalid(format!("{} {}", d.code(), d.message())));
        }
    }
    Ok(module)
}

// Visit entries before collecting them so duplicate JSON keys are visible.
struct Dispatch;
impl<'de> Visitor<'de> for Dispatch {
    type Value = Basis;
    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("a JSON object mapping one-based generator rows to MW")
    }
    fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> std::result::Result<Basis, M::Error> {
        let mut rows = BTreeMap::new();
        while let Some((key, mw)) = map.next_entry::<String, f64>()? {
            let row = key
                .parse::<usize>()
                .ok()
                .filter(|&r| r > 0)
                .ok_or_else(|| M::Error::custom("generator rows must be positive integers"))?;
            if !mw.is_finite() || rows.insert(row, mw).is_some() {
                return Err(M::Error::custom(format!(
                    "invalid or repeated dispatch at generator row {row}"
                )));
            }
        }
        Ok(Basis::Dispatch(rows.into_iter().collect()))
    }
}

pub(super) fn basis(files: &Files) -> Result<Basis> {
    let Some(path) = &files.dispatch else {
        return Ok(Basis::Setpoints);
    };
    let json = text(path, MAX_DECK)?;
    let mut reader = serde_json::Deserializer::from_str(&json);
    let dispatch = reader.deserialize_map(Dispatch).map_err(invalid)?;
    reader.end().map_err(invalid)?;
    Ok(dispatch)
}

fn exclusions(files: &Files) -> Result<Option<tara::Exclusions>> {
    let Some(path) = &files.exc else {
        return Ok(None);
    };
    let root = text(path, MAX_DECK)?;
    let mut remaining = MAX_DECK - root.len();
    let mut supplied = BTreeMap::new();
    for (name, path) in &files.includes {
        let content = text(path, remaining)?;
        remaining -= content.len();
        supplied.insert(name.clone(), content);
    }
    // An include is a key in the supplied map. Never open paths from a deck.
    tara::Exclusions::with_includes("root.exc", &root, &supplied)
        .map(Some)
        .map_err(invalid)
}

#[derive(Default)]
pub(super) struct Study {
    pub list: Option<ContingencyList>,
    pub monitored: Option<Monitored>,
    pub notes: Vec<Note>,
}

pub(super) fn study(
    files: &Files,
    standard: impl FnOnce(&powerio::MonitoredSet, &SubsystemSet) -> Result<Monitored>,
    tara_monitor: impl FnOnce(&str, &SubsystemSet, Option<&tara::Exclusions>) -> Result<Monitored>,
) -> Result<Study> {
    let (groups, mut notes) = if let Some(path) = &files.sub {
        parse_sub(&text(path, MAX_DECK)?).map_err(invalid)?
    } else {
        Default::default()
    };
    let monitored = if let Some(path) = &files.mon {
        let raw = text(path, MAX_DECK)?;
        let mon = if files.tara {
            tara_monitor(&raw, &groups, exclusions(files)?.as_ref())?
        } else {
            let (set, findings) = parse_mon(&raw).map_err(invalid)?;
            notes.extend(findings);
            standard(&set, &groups)?
        };
        notes.extend(mon.notes.iter().cloned());
        Some(mon)
    } else {
        None
    };
    let list = if let Some(path) = &files.con {
        let raw = text(path, MAX_DECK)?;
        let mut list = if files.tara {
            tara::read_con(&raw)
        } else {
            ContingencyList::parse_con(&raw)
        }
        .map_err(invalid)?;
        if files.sub.is_some() {
            list = list.with_subsystems(groups);
        }
        Some(list)
    } else {
        None
    };
    Ok(Study {
        list,
        monitored,
        notes,
    })
}
