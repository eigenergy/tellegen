use std::ops::Range;

use powerio::contingency::DispatchLevel;
use powerio::{BusId, ContingencyAction, ContingencySet, UnresolvedReason};

use super::lex::{con_spans, con_tokens, upper, Cursor, Span};
use crate::contingency::list::{ContingencyList, Note};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum TextAction {
    OpenWinding {
        buses: [BusId; 3],
        circuit: String,
        winding: usize,
    },

    Close,
}

pub(crate) fn text_action(text: &str) -> Option<TextAction> {
    let raw = con_tokens(text);
    let up = upper(&raw);
    match up.first().map(String::as_str) {
        Some("CLOSE") => Some(TextAction::Close),
        Some("OPEN" | "TRIP" | "DISCONNECT") if up.get(1).is_some_and(|w| w == "WND") => {
            let mut at = Cursor::new(&raw, &up, 2);
            let winding: usize = at.number()?;
            let name = at.branch()?;
            if !at.done() || !(1..=3).contains(&winding) || name.buses.len() != 3 {
                return None;
            }
            Some(TextAction::OpenWinding {
                buses: [
                    BusId(name.buses[0]),
                    BusId(name.buses[1]),
                    BusId(name.buses[2]),
                ],
                circuit: name.circuit,
                winding,
            })
        }
        _ => None,
    }
}

fn statement_text(line: &str) -> Option<&str> {
    let spans = con_spans(line);
    Some(&line[spans.first()?.start..spans.last()?.end])
}

fn read_statement(statement: &str) -> Option<ContingencyAction> {
    let set = ContingencySet::parse(&format!("CONTINGENCY 'S'\n{statement}\nEND\n"))
        .ok()?
        .set;
    let action = set.cases.into_iter().next()?.actions.into_iter().next()?;
    (!matches!(action, ContingencyAction::Unrecognized { .. })).then_some(action)
}

fn action_buses(action: &ContingencyAction) -> Vec<BusId> {
    match action {
        ContingencyAction::OpenBranch { from, to, .. } => vec![*from, *to],
        ContingencyAction::OpenThreeWinding { buses, .. } => buses.to_vec(),
        ContingencyAction::DisconnectBus { bus }
        | ContingencyAction::RemoveMachine { bus, .. }
        | ContingencyAction::AddMachine { bus, .. }
        | ContingencyAction::RemoveShunt { bus, .. }
        | ContingencyAction::RemoveSwitchedShunt { bus }
        | ContingencyAction::RemoveLoad { bus, .. }
        | ContingencyAction::ChangeLoad { bus, .. }
        | ContingencyAction::ChangeGeneration { bus, .. } => vec![*bus],
        ContingencyAction::Unrecognized { text } => match text_action(text) {
            Some(TextAction::OpenWinding { buses, .. }) => buses.to_vec(),
            _ => Vec::new(),
        },
        _ => Vec::new(),
    }
}

fn replace(text: &str, ranges: &[Range<usize>], with: impl Fn(usize) -> String) -> String {
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    for (k, range) in ranges.iter().enumerate() {
        out.push_str(&text[at..range.start]);
        out.push_str(&with(k));
        at = range.end;
    }
    out.push_str(&text[at..]);
    out
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct NamedBuses {
    text: String,

    names: Vec<Range<usize>>,

    pub(crate) stated: ContingencyAction,
}

impl NamedBuses {
    pub(crate) fn restate(
        &self,
        mut bus: impl FnMut(&str) -> Result<BusId, UnresolvedReason>,
    ) -> Result<ContingencyAction, UnresolvedReason> {
        let mut numbers = Vec::with_capacity(self.names.len());
        for range in &self.names {
            numbers.push(bus(&self.text[range.clone()])?.0.to_string());
        }
        let numbered = replace(&self.text, &self.names, |k| numbers[k].clone());
        if let Some(action) = read_statement(&numbered) {
            return Ok(action);
        }
        match text_action(&numbered) {
            Some(TextAction::OpenWinding { .. }) => {
                Ok(ContingencyAction::Unrecognized { text: numbered })
            }
            _ => Err(UnresolvedReason::Unrecognized),
        }
    }
}

struct Quoted<'a> {
    text: &'a str,

    spans: Vec<Span<'a>>,

    up: Vec<String>,
}

impl<'a> Quoted<'a> {
    fn new(text: &'a str) -> Option<Self> {
        if text.contains('\n') || !text.contains(['\'', '"']) {
            return None;
        }
        let spans = con_spans(text);
        let (start, end) = (spans.first()?.start, spans.last()?.end);
        let spans: Vec<Span<'a>> = spans
            .into_iter()
            .map(|s| Span {
                start: s.start - start,
                end: s.end - start,
                ..s
            })
            .collect();
        let up = spans.iter().map(|s| s.text.to_ascii_uppercase()).collect();
        Some(Quoted {
            text: &text[start..end],
            spans,
            up,
        })
    }

    fn named_buses(&self) -> Option<NamedBuses> {
        if opens_block(&self.up) {
            return None;
        }
        let quoted: Vec<Range<usize>> = (1..self.spans.len())
            .filter(|&k| {
                self.spans[k].quoted
                    && self.spans[k].text.parse::<usize>().is_err()
                    && BUS_OPERAND_AFTER.contains(&self.up[k - 1].as_str())
            })
            .map(|k| self.spans[k].start..self.spans[k].end)
            .collect();
        if quoted.is_empty() {
            return None;
        }
        let placeholder = |k: usize| BusId(usize::MAX - k);
        let probe = replace(self.text, &quoted, |k| placeholder(k).0.to_string());
        let stated = read_statement(&probe).or_else(|| match text_action(&probe) {
            Some(TextAction::OpenWinding { .. }) => Some(ContingencyAction::Unrecognized {
                text: probe.clone(),
            }),
            _ => None,
        })?;
        let buses = action_buses(&stated);
        let names: Vec<Range<usize>> = quoted
            .into_iter()
            .enumerate()
            .filter(|&(k, _)| buses.contains(&placeholder(k)))
            .map(|(_, range)| range)
            .collect();
        (!names.is_empty()).then(|| NamedBuses {
            text: self.text.to_string(),
            names,
            stated,
        })
    }

    fn names_branch(&self) -> bool {
        let up = &self.up;
        let quoted: Vec<usize> = (0..up.len()).filter(|&k| self.spans[k].quoted).collect();
        matches!(
            up.first().map(String::as_str),
            Some("OPEN" | "TRIP" | "DISCONNECT")
        ) && quoted == [up.len() - 1]
            && (up.len() == 2 || (up.len() == 3 && matches!(up[1].as_str(), "BRANCH" | "LINE")))
    }
}

const BUS_OPERAND_AFTER: [&str; 8] = [
    "BUS", "FROM", "TO", "AT", "INCREASE", "RAISE", "DECREASE", "SET",
];

pub(crate) fn named_buses(text: &str) -> Option<NamedBuses> {
    Quoted::new(text)?.named_buses()
}

pub(crate) fn names_branch(text: &str) -> bool {
    Quoted::new(text).is_some_and(|q| q.names_branch())
}

fn by_name(line: &str) -> Option<&str> {
    let quoted = Quoted::new(line)?;
    (quoted.names_branch() || quoted.named_buses().is_some()).then_some(quoted.text)
}

pub(crate) fn dispatch_opening(text: &str) -> Option<String> {
    let first = text.lines().find_map(statement_text)?;
    opens_block(&upper(&con_tokens(first)))
        .then(|| first.split_whitespace().collect::<Vec<_>>().join(" "))
}

fn change_statement(line: &str, up: &[String]) -> Option<String> {
    if up.len() < 5 || up[0] != "CHANGE" || up[1] != "BUS" {
        return None;
    }
    let bus = match up[2].parse::<usize>() {
        Ok(bus) => bus.to_string(),
        Err(_) => {
            let spans = con_spans(line);
            let name = spans.get(2).filter(|s| s.quoted)?;
            line[name.start..name.end].to_string()
        }
    };
    let target = match up[3].as_str() {
        "GENERATION" | "LOAD" => up[3].as_str(),
        _ => return None,
    };
    let joined = up[4].strip_prefix("BY")?;
    let mut rest = up[5..].iter().map(String::as_str);
    let stated = if joined.is_empty() {
        rest.next()?
    } else {
        joined
    };
    let (amount, unit) = match stated.strip_suffix('%') {
        Some(head) => (head, "PERCENT"),
        None => (
            stated,
            match rest.next()? {
                "MW" => "MW",
                "PERCENT" | "%" => "PERCENT",
                _ => return None,
            },
        ),
    };
    let x: f64 = amount.parse().ok()?;
    if rest.next().is_some() || !x.is_finite() {
        return None;
    }
    let op = if x < 0.0 { "DECREASE" } else { "INCREASE" };
    Some(format!("{op} BUS {bus} {target} BY {} {unit}", x.abs()))
}

fn opens_block(up: &[String]) -> bool {
    up.last().is_some_and(|w| w == "DISPATCH")
        || (up.first().is_some_and(|w| w == "DEFAULT")
            && up.get(1).is_some_and(|w| w == "DISPATCH"))
}

/// Read a contingency file with named elements, individual windings and
/// signed load or generator changes. Preserve unsupported actions and
/// attach findings for blocks that a fixed-dispatch screen cannot apply.
pub fn read_con(text: &str) -> Result<ContingencyList, String> {
    enum At {
        File,
        Block { name: &'static str, opened: usize },
        Case,
        Ended,
        PassThrough { in_case: bool },
    }
    super::super::list::check_size(text)?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut at = At::File;
    let mut lines: Vec<String> = Vec::new();
    let mut notes = Vec::new();

    let mut held: Vec<(usize, usize, String)> = Vec::new();
    let mut cases = 0usize;
    let mut position = 0usize;
    for (i, line) in text.lines().enumerate() {
        let number = i + 1;
        let raw = con_tokens(line);
        let up = upper(&raw);

        let comment = line
            .split_whitespace()
            .next()
            .is_some_and(|w| w.eq_ignore_ascii_case("COM"));
        if up.is_empty() || comment {
            lines.push(line.to_string());
            continue;
        }
        let end = up.len() == 1 && up[0] == "END";
        match at {
            At::Ended => return Err(format!("line {number}: text follows the file END")),
            At::File => {
                if end {
                    at = At::Ended;
                    lines.push(line.to_string());
                    continue;
                }
                let block = match (up[0].as_str(), up.get(1).map(String::as_str)) {
                    ("LOAD", Some("THROWOVER")) => Some("LOAD THROWOVER"),
                    ("GEN", Some("THROWOVER")) => Some("GEN THROWOVER"),
                    ("CONTINGENCY_TYPE", _) => Some("CONTINGENCY_TYPE"),
                    _ => None,
                };
                if let Some(name) = block {
                    at = At::Block {
                        name,
                        opened: number,
                    };
                    lines.push(String::new());
                    continue;
                }

                if up.len() == 1
                    && matches!(up[0].as_str(), "BUSNAMES" | "BUSNUMBERS" | "BRANCHNAMES")
                {
                    lines.push(String::new());
                    continue;
                }
                if up[0] == "CONTINGENCY" {
                    cases += 1;
                    position = 0;
                    at = At::Case;
                } else if opens_block(&up) || (up.len() == 1 && up[0] == "SKIP") {
                    at = At::PassThrough { in_case: false };
                }
                lines.push(line.to_string());
            }
            At::Block { name, opened } => {
                if end {
                    notes.push(Note::new(
                        "TARA.CON.BLOCK_DROPPED",
                        format!(
                            "lines {opened} to {number}: {name} block omitted from the outage list"
                        ),
                    ));
                    at = At::File;
                }
                lines.push(String::new());
            }
            At::PassThrough { in_case } => {
                if end {
                    at = if in_case { At::Case } else { At::File };
                }
                lines.push(line.to_string());
            }
            At::Case => {
                if end {
                    at = At::File;
                    lines.push(line.to_string());
                    continue;
                }
                if opens_block(&up) {
                    at = At::PassThrough { in_case: true };
                    lines.push(line.to_string());
                } else if let Some(statement) = change_statement(line, &up) {
                    if named_buses(&statement).is_some() {
                        held.push((cases - 1, position, statement));
                        lines.push(String::new());
                    } else {
                        lines.push(statement);
                    }
                } else if text_action(line).is_some() {
                    // Preserve quoting. A circuit identifier can contain a
                    // slash or spaces that have meaning outside quotes.
                    let text = statement_text(line).unwrap_or(line);
                    held.push((cases - 1, position, text.to_owned()));
                    lines.push(String::new());
                } else if let Some(statement) = by_name(line) {
                    held.push((cases - 1, position, statement.to_string()));
                    lines.push(String::new());
                } else {
                    lines.push(line.to_string());
                }
                position += 1;
            }
        }
    }
    if let At::Block { name, opened } = at {
        return Err(format!("line {opened}: the {name} block has no END"));
    }
    let mut list = ContingencyList::parse_con(&lines.join("\n"))?;
    if let Some(statement) = list.set.retained.iter().find(|r| r.after_end) {
        return Err(format!(
            "line {}: text follows the file END",
            statement.line
        ));
    }
    if list.set.cases.len() != cases {
        return Err(format!(
            "expected {cases} named contingencies and read {}",
            list.set.cases.len()
        ));
    }
    // Reconstruct each case once. Inserting repeatedly at the front of a
    // long action list can otherwise require quadratic work.
    let mut held = held.into_iter().peekable();
    for (row, case) in list.set.cases.iter_mut().enumerate() {
        if held.peek().is_none_or(|item| item.0 != row) {
            continue;
        }
        let mut source = std::mem::take(&mut case.actions).into_iter();
        while held.peek().is_some_and(|item| item.0 == row) {
            let (_, position, text) = held.next().unwrap();
            case.actions.extend(
                source
                    .by_ref()
                    .take(position.saturating_sub(case.actions.len())),
            );
            case.actions.push(ContingencyAction::Unrecognized { text });
        }
        case.actions.extend(source);
    }
    note_default_dispatch(&mut list);
    notes.append(&mut list.notes);
    list.notes = notes;
    list.dialect = Some(super::DIALECT.to_string());
    Ok(list)
}

fn note_default_dispatch(list: &mut ContingencyList) {
    for block in list.set.calc_default_dispatch() {
        let level = match block.level {
            DispatchLevel::Up => " UP",
            DispatchLevel::Down => " DOWN",
            DispatchLevel::FirstLevel => " FIRSTLEVEL",
            _ => "",
        };
        let note = Note::new(
            "TARA.CON.DISPATCH_NOT_MODELED",
            format!(
                "line {}: DEFAULT DISPATCH{level} block cannot change a fixed dispatch",
                block.line
            ),
        );
        let kept = format!("line {}: dispatch block kept as text", block.line);
        match list.notes.iter().position(|n| {
            n.code == "READ.CON.STATEMENT_UNRECOGNIZED" && n.message.starts_with(&kept)
        }) {
            Some(at) => list.notes[at] = note,
            None => list.notes.push(note),
        }
    }
}
