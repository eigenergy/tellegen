//! File, case and annotated exclusions for transmission monitoring.

use super::lex::{tokens, upper, BranchName, Cursor};
use super::mon::Unfolded;
use super::{Binder, Bound, BusBound};
use crate::contingency::list::{check_size, Note};
use crate::contingency::model::DcModel;
use crate::contingency::monitor::Monitored;
use std::collections::BTreeMap;
use std::collections::{HashMap, HashSet};

#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct Exclusions {
    pub items: Vec<Exclusion>,

    pub notes: Vec<Note>,
}

#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Exclusion {
    /// Virtual file name and one-based line number.
    pub origin: String,
    pub target: Target,
    pub effect: Effect,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Target {
    Bus(usize),

    Branch { buses: Vec<usize>, circuit: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Effect {
    /// Remove the target from monitoring.
    Hard,

    /// Keep measuring the target, with this annotation.
    Soft(String),

    /// Remove the target only for the named contingency.
    InCase(String),
}

impl Exclusions {
    /// Read an independent deck with no includes.
    pub fn parse(text: &str) -> Result<Self, String> {
        Self::with_includes("study.exc", text, &BTreeMap::new())
    }

    /// Resolve includes relative to the declaring file, within the
    /// supplied map. All names use slashes and are case sensitive.
    /// Repeated references are expanded at their position in the source.
    pub fn with_includes(
        name: &str,
        text: &str,
        files: &BTreeMap<String, String>,
    ) -> Result<Self, String> {
        let mut reader = Reader {
            files,
            stack: Vec::new(),
            out: Self::default(),
            bytes: 16 * 1024 * 1024,
            lines: 250_000,
            includes: 256,
        };
        reader.read(resolve("", name)?, text)?;
        Ok(reader.out)
    }
}

fn resolve(base: &str, path: &str) -> Result<String, String> {
    if path.is_empty()
        || path.len() > 255
        || path.starts_with('/')
        || path.contains(['\\', ':'])
        || path.chars().any(char::is_control)
    {
        return Err("expected a relative name of at most 255 bytes".into());
    }
    let mut parts = base.split('/').collect::<Vec<_>>();
    parts.pop();
    for part in path.split('/') {
        match part {
            "" => return Err("empty include path component".into()),
            "." => (),
            ".." => {
                parts.pop().ok_or("include leaves the supplied files")?;
            }
            _ => parts.push(part),
        }
    }
    let name = parts.join("/");
    if name.is_empty() || name.len() > 255 || matches!(path.rsplit('/').next(), Some("." | "..")) {
        return Err("invalid include name".into());
    }
    Ok(name)
}

struct Reader<'a> {
    files: &'a BTreeMap<String, String>,
    stack: Vec<String>,
    out: Exclusions,
    bytes: usize,
    lines: usize,
    includes: usize,
}

impl Reader<'_> {
    fn read(&mut self, name: String, text: &str) -> Result<(), String> {
        if self.stack.len() >= 16 {
            return Err("more than 16 nested files".into());
        }
        self.bytes = self
            .bytes
            .checked_sub(text.len())
            .ok_or("expanded study exceeds 16 MiB")?;
        check_size(text)?;
        self.lines = self
            .lines
            .checked_sub(text.lines().count())
            .ok_or("expanded study exceeds 250000 lines")?;
        self.stack.push(name.clone());
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        for (i, line) in text.lines().enumerate() {
            let origin = format!("{name}:{}", i + 1);
            let trimmed = line.trim();
            if unterminated_quote(trimmed) {
                return Err(format!("{origin}: unterminated quote"));
            }
            if let Some(rest) = strip_include(trimmed) {
                self.includes = self
                    .includes
                    .checked_sub(1)
                    .ok_or("more than 256 includes")?;
                let tokens = tokens(rest);
                let [file] = tokens.as_slice() else {
                    return Err(format!("{origin}: %include expects one file name"));
                };
                let key = resolve(&name, file).map_err(|e| format!("{origin}: {e}"))?;
                if self.stack.contains(&key) {
                    return Err(format!("{origin}: recursive include of {key}"));
                }
                let data = self
                    .files
                    .get(&key)
                    .ok_or_else(|| format!("{origin}: missing include {key}"))?;
                self.read(key, data)?;
                continue;
            }
            let raw = tokens(line);
            if raw.is_empty() {
                continue;
            }
            let (target, effect, ignored) = statement(&raw, &upper(&raw))
                .ok_or_else(|| format!("{origin}: invalid exclusion"))?;
            if ignored.is_some() {
                self.out.notes.push(Note::new("TARA.EXC.COMMENT_IGNORED",
                    format!("{origin}: a hard bus exclusion omits voltage monitoring and discards the comment")));
            }
            self.out.items.push(Exclusion {
                origin,
                target,
                effect,
            });
        }
        self.stack.pop();
        Ok(())
    }
}
fn strip_include(line: &str) -> Option<&str> {
    let head = line.get(..8)?;
    let rest = &line[8..];
    (head.eq_ignore_ascii_case("%include") && rest.chars().next().is_none_or(char::is_whitespace))
        .then_some(rest)
}

pub(super) fn unterminated_quote(line: &str) -> bool {
    if line.starts_with(['/', '!', '#']) {
        return false;
    }
    let chars: Vec<char> = line.chars().collect();
    let comment = |i: usize| chars[i] == '/' && matches!(chars.get(i + 1), Some('/' | '*'));
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() {
            i += 1;
        } else if comment(i) {
            return false;
        } else if c == '\'' || c == '"' {
            match chars[i + 1..].iter().position(|&d| d == c) {
                Some(p) => i += p + 2,
                None => return true,
            }
        } else {
            while i < chars.len() && !chars[i].is_whitespace() && !comment(i) {
                i += 1;
            }
        }
    }
    false
}

fn statement(raw: &[String], up: &[String]) -> Option<(Target, Effect, Option<String>)> {
    let mut at = Cursor::new(raw, up, 0);
    let soft = at.keyword("SOFT");
    if !at.keyword("EXCLUDE") {
        return None;
    }
    let target = match at.one_of(&["BUS", "BRANCH", "LINE"])? {
        "BUS" => Target::Bus(at.number()?),
        _ => {
            let name = at.branch()?;
            if name.circuit.is_empty() {
                return None;
            }
            Target::Branch {
                buses: name.buses,
                circuit: name.circuit,
            }
        }
    };
    let comment = if at.keyword("COMMENT") {
        Some(at.value().filter(|s| !s.is_empty())?)
    } else {
        None
    };
    let case = if at.keyword("IN") {
        if !(at.keyword("CONTINGENCY") && at.keyword("NAME")) {
            return None;
        }
        Some(at.value().filter(|s| !s.is_empty())?)
    } else {
        None
    };
    if !at.done() {
        return None;
    }
    let (effect, ignored) = match (soft, comment, case, &target) {
        (true, Some(comment), None, _) => (Effect::Soft(comment), None),
        (false, None, None, _) => (Effect::Hard, None),
        (false, Some(comment), None, Target::Bus(_)) => (Effect::Hard, Some(comment)),
        (false, None, Some(name), Target::Bus(_)) => (Effect::InCase(name), None),
        _ => return None,
    };
    Some((target, effect, ignored))
}
/// Apply exclusions atomically, leaving the original selection intact on error.
pub fn apply(
    exclusions: &Exclusions,
    dc: &DcModel,
    monitored: &mut Monitored,
) -> Result<(), String> {
    monitored.validate(dc)?;
    let binder = dc.binding();
    let mut unfolded = Unfolded::unfold(monitored.clone(), &binder);
    exclude(exclusions, &binder, &mut unfolded);
    *monitored = unfolded.fold()?.bound(dc)?;
    Ok(())
}

pub(crate) fn exclude(exclusions: &Exclusions, binder: &Binder<'_>, read: &mut Unfolded) {
    let dc = binder.dc();
    let dense: HashMap<usize, usize> = dc
        .bus_ids
        .iter()
        .take(dc.n_source_buses)
        .enumerate()
        .map(|(k, &id)| (id, k))
        .collect();
    let monitored = &mut read.monitored;
    monitored.branches.resize(dc.m, false);
    monitored.branch_comments.resize(dc.m, None);
    monitored.bus_comments.resize(dc.n, None);
    monitored.notes.extend(exclusions.notes.iter().cloned());

    let mut at_bus: Vec<Vec<usize>> = vec![Vec::new(); dc.n];
    for e in 0..dc.m {
        at_bus[dc.br_from[e]].push(e);
        at_bus[dc.br_to[e]].push(e);
    }
    for (row, t) in dc.source().transformers_3w().iter().enumerate() {
        for w in &t.windings {
            if let Some(&k) = dense.get(&w.bus.0) {
                at_bus[k].extend(dc.transformer_3w_windings[row].iter().map(|&e| e as usize));
            }
        }
    }
    for branches in &mut at_bus {
        branches.sort_unstable();
        branches.dedup();
    }

    let position: HashMap<usize, usize> = read
        .buses
        .iter()
        .enumerate()
        .map(|(p, bus)| (bus.id, p))
        .collect();
    let mut carried: Vec<Vec<usize>> = vec![Vec::new(); dc.n];
    for (p, bus) in read.buses.iter().enumerate() {
        if let Some(k) = bus.dense {
            carried[k].push(p);
        }
    }

    let bus_of = |id: usize| -> Result<(usize, usize), String> {
        match binder.bus(id) {
            Err(_) => Err(format!("no bus {id}")),
            Ok(BusBound::Gone(why)) => Err(why),
            Ok(BusBound::Dense(k)) => Ok((position[&id], k)),
        }
    };
    let unbound = |x: &Exclusion, why: &str| {
        Note::new(
            "TARA.EXC.UNBOUND",
            format!("{}: excludes nothing: {why}", x.origin),
        )
    };
    let on_bus = |x: &&Exclusion| matches!(x.target, Target::Bus(_));

    let mut excluded = Vec::new();
    for x in exclusions.items.iter().filter(on_bus) {
        if let (Target::Bus(id), Effect::Hard) = (&x.target, &x.effect) {
            match bus_of(*id) {
                Ok((p, k)) => {
                    read.buses[p].clear();
                    excluded.push((x, *id, k));
                }
                Err(why) => monitored.notes.push(unbound(x, &why)),
            }
        }
    }
    for (x, id, k) in excluded {
        let left: Vec<usize> = carried[k]
            .iter()
            .map(|&q| &read.buses[q])
            .filter(|bus| bus.checked() || bus.base_band.is_some())
            .map(|bus| bus.id)
            .collect();
        if !left.is_empty() {
            monitored.notes.push(Note::new(
                "TARA.EXC.MERGED",
                format!(
                    "{}: excludes bus {id}'s checks only: the bus merge joins it to {}, whose checks stay on bus {}",
                    x.origin,
                    named(&left),
                    dc.bus_ids[k]
                ),
            ));
        }
    }

    let mut quieted: HashMap<&str, HashSet<usize>> = HashMap::new();
    for x in exclusions.items.iter().filter(on_bus) {
        if let (Target::Bus(id), Effect::InCase(name)) = (&x.target, &x.effect) {
            if let Ok((p, _)) = bus_of(*id) {
                quieted.entry(name.as_str()).or_default().insert(p);
            }
        }
    }
    let mut cased: HashSet<(String, u32)> = monitored.case_buses.iter().cloned().collect();
    for x in exclusions.items.iter().filter(on_bus) {
        let Target::Bus(id) = x.target else {
            continue;
        };
        let (k, others) = match (&x.effect, bus_of(id)) {
            (Effect::Hard, _) => continue,
            (_, Err(why)) => {
                monitored.notes.push(unbound(x, &why));
                continue;
            }
            (_, Ok((_, k))) => (k, carried[k].iter().map(|&q| &read.buses[q])),
        };
        match &x.effect {
            Effect::InCase(name) => {
                let quiet = &quieted[name.as_str()];
                let left: Vec<usize> = others
                    .filter(|bus| bus.checked() && !quiet.contains(&position[&bus.id]))
                    .map(|bus| bus.id)
                    .collect();
                if !left.is_empty() {
                    monitored.notes.push(Note::new(
                        "TARA.EXC.MERGED",
                        format!(
                            "{}: excludes nothing: the bus merge joins bus {id} to {}, whose checks stay on bus {} in case '{name}'",
                            x.origin,
                            named(&left),
                            dc.bus_ids[k]
                        ),
                    ));
                } else if cased.insert((name.clone(), k as u32)) {
                    monitored.case_buses.push((name.clone(), k as u32));
                }
            }
            Effect::Soft(comment) => {
                let left: Vec<usize> = others.map(|bus| bus.id).filter(|&b| b != id).collect();
                if !left.is_empty() {
                    monitored.notes.push(Note::new(
                        "TARA.EXC.MERGED",
                        format!(
                            "{}: excludes nothing: the bus merge joins bus {id} to {}, whose violations the comment would reach too",
                            x.origin,
                            named(&left)
                        ),
                    ));
                    continue;
                }
                monitored.bus_comments[k] = Some(comment.clone());
                for &e in &at_bus[k] {
                    if monitored.branch_comments[e].is_none() {
                        monitored.branch_comments[e] = Some(comment.clone());
                    }
                }
            }
            Effect::Hard => {}
        }
    }
    for x in exclusions.items.iter().filter(|x| !on_bus(x)) {
        let Target::Branch { buses, circuit } = &x.target else {
            continue;
        };
        let found = match binder.bind(&BranchName {
            buses: buses.clone(),
            circuit: circuit.clone(),
        }) {
            Ok(Bound::Branches(found)) => found,
            Ok(Bound::Gone(why)) | Err(why) => {
                monitored.notes.push(unbound(x, &why));
                continue;
            }
        };
        match &x.effect {
            Effect::Hard => {
                for &e in &found {
                    monitored.branches[e] = false;
                }
            }
            Effect::Soft(comment) => {
                for &e in &found {
                    monitored.branch_comments[e] = Some(comment.clone());
                }
            }
            Effect::InCase(_) => {}
        }
    }
}

fn named(ids: &[usize]) -> String {
    match ids {
        [one] => format!("bus {one}"),
        many => {
            let ids: Vec<String> = many.iter().map(usize::to_string).collect();
            format!("buses {}", ids.join(", "))
        }
    }
}
