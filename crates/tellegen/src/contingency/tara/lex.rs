pub(crate) fn tokens(line: &str) -> Vec<String> {
    tokenize(line, false)
}

pub(crate) fn con_tokens(line: &str) -> Vec<String> {
    tokenize(line, true)
}

fn tokenize(line: &str, slash_ends: bool) -> Vec<String> {
    let line = line.trim();
    if line.starts_with(['/', '!', '#']) {
        return Vec::new();
    }
    let chars: Vec<char> = line.chars().collect();
    let comment = |i: usize| chars[i] == '/' && matches!(chars.get(i + 1), Some('/' | '*'));
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        if comment(i) || (slash_ends && c == '/' && !out.is_empty()) {
            break;
        }
        if c == '\'' || c == '"' {
            let close = chars[i + 1..]
                .iter()
                .position(|&d| d == c)
                .map(|p| i + 1 + p);
            let end = close.unwrap_or(chars.len());
            out.push(
                chars[i + 1..end]
                    .iter()
                    .collect::<String>()
                    .trim()
                    .to_string(),
            );
            i = close.map_or(chars.len(), |p| p + 1);
            continue;
        }
        let start = i;
        while i < chars.len() && !chars[i].is_whitespace() && !comment(i) {
            i += 1;
        }
        out.push(chars[start..i].iter().collect());
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Span<'a> {
    pub text: &'a str,

    pub quoted: bool,

    pub start: usize,

    pub end: usize,
}

pub(crate) fn con_spans(line: &str) -> Vec<Span<'_>> {
    let bytes = line.as_bytes();
    let trimmed = line.trim_start();
    if trimmed.is_empty() || trimmed.starts_with(['/', '!', '#']) {
        return Vec::new();
    }
    let mut out: Vec<Span<'_>> = Vec::new();
    let mut at = 0;
    while at < line.len() {
        while at < line.len() && bytes[at].is_ascii_whitespace() {
            at += 1;
        }
        if at >= line.len() {
            break;
        }
        let quote = bytes[at];
        if quote == b'\'' || quote == b'"' {
            let start = at + 1;
            let Some(end) = closing_quote(line, start, quote) else {
                let text = line[start..].trim_end();
                out.push(Span {
                    text,
                    quoted: true,
                    start: at,
                    end: start + text.len(),
                });
                break;
            };
            out.push(Span {
                text: &line[start..end],
                quoted: true,
                start: at,
                end: end + 1,
            });
            at = end + 1;
            continue;
        }
        let start = at;
        while at < line.len() && !bytes[at].is_ascii_whitespace() {
            at += 1;
        }
        let text = &line[start..at];
        if !out.is_empty() && text.starts_with('/') {
            break;
        }
        out.push(Span {
            text,
            quoted: false,
            start,
            end: at,
        });
    }
    let comment = out
        .first()
        .is_some_and(|t| !t.quoted && t.text.eq_ignore_ascii_case("COM"));
    if comment {
        out.clear();
    }
    out
}

fn closing_quote(line: &str, start: usize, quote: u8) -> Option<usize> {
    let quote = quote as char;
    let last = line.rfind(quote)?;
    let mut search = start;
    loop {
        let at = search + line[search..].find(quote)?;
        if at >= last {
            return Some(at);
        }
        match line[at + 1..].chars().next() {
            None => return Some(at),
            Some(next) if next.is_whitespace() => return Some(at),
            Some(_) => search = at + 1,
        }
    }
}

pub(crate) fn upper(tokens: &[String]) -> Vec<String> {
    tokens.iter().map(|t| t.to_ascii_uppercase()).collect()
}

pub(crate) fn join(tokens: &[String]) -> String {
    tokens
        .iter()
        .map(|t| {
            if t.is_empty() || t.contains(char::is_whitespace) {
                format!("'{t}'")
            } else {
                t.clone()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct BranchName {
    pub buses: Vec<usize>,
    pub circuit: String,
}

pub(crate) struct Cursor<'a> {
    raw: &'a [String],
    up: &'a [String],
    at: usize,
}

impl<'a> Cursor<'a> {
    pub(crate) fn new(raw: &'a [String], up: &'a [String], at: usize) -> Self {
        Cursor { raw, up, at }
    }

    pub(crate) fn keyword(&mut self, word: &str) -> bool {
        let hit = self.up.get(self.at).is_some_and(|t| t.as_str() == word);
        self.at += usize::from(hit);
        hit
    }

    pub(crate) fn one_of(&mut self, words: &[&'static str]) -> Option<&'static str> {
        let next = self.up.get(self.at)?;
        let hit = words.iter().copied().find(|w| next.as_str() == *w)?;
        self.at += 1;
        Some(hit)
    }

    pub(crate) fn value(&mut self) -> Option<String> {
        let t = self.raw.get(self.at)?.clone();
        self.at += 1;
        Some(t)
    }

    pub(crate) fn number<T: std::str::FromStr>(&mut self) -> Option<T> {
        let t = self.raw.get(self.at)?.parse().ok()?;
        self.at += 1;
        Some(t)
    }

    pub(crate) fn done(&self) -> bool {
        self.at >= self.raw.len()
    }

    pub(crate) fn branch(&mut self) -> Option<BranchName> {
        if !(self.keyword("FROM") && self.keyword("BUS")) {
            return None;
        }
        let mut buses = vec![self.number()?];
        while self.keyword("TO") {
            self.keyword("BUS");
            buses.push(self.number()?);
        }
        if !(2..=3).contains(&buses.len()) {
            return None;
        }
        let circuit = match self.one_of(&["CIRCUIT", "CKT", "CIRCUITS"]) {
            Some(_) => self.value()?,
            None => "1".to_string(),
        };
        Some(BranchName { buses, circuit })
    }
}
