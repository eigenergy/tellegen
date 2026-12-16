//! File, case and annotated exclusions for transmission monitoring.

use super::lex::{tokens, upper, Cursor};
use crate::contingency::list::{check_size, Note};
use std::collections::BTreeMap;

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

fn unterminated_quote(line: &str) -> bool {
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
