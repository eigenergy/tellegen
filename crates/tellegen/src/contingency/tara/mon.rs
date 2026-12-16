//! Bind branch and voltage scopes while retaining individual file buses.

use std::collections::{HashMap, HashSet};

use powerio::SubsystemSet;

use super::lex::{tokens, upper, Cursor};
use super::{Binder, Bound, BusBound, FileElement};
use crate::contingency::list::Note;
use crate::contingency::model::DcModel;
use crate::contingency::monitor::{BranchFilter, KvRange, Monitored, MonitoredInterface};

const KV_TOLERANCE: f64 = 1e-6;
const GRAMMAR: &str = "statement outside the grammar";

struct Element {
    file: FileElement,
    buses: Vec<usize>,
    bound: Bound,
}

fn elements(binder: &Binder<'_>, position: &HashMap<usize, usize>) -> Vec<Element> {
    let net = binder.parsed();
    let at = |ids: &mut dyn Iterator<Item = usize>| -> Vec<usize> {
        ids.filter_map(|id| position.get(&id).copied()).collect()
    };
    let mut out: Vec<Element> = net
        .branches()
        .iter()
        .enumerate()
        .filter(|(_, b)| b.in_service)
        .map(|(row, b)| {
            let file = FileElement::Branch(row);
            Element {
                file,
                buses: at(&mut [b.from.0, b.to.0].into_iter()),
                bound: binder.place(file),
            }
        })
        .collect();
    for (row, switch) in net.switches().iter().enumerate() {
        if !switch.closed {
            continue;
        }
        let file = FileElement::Switch(row);
        out.push(Element {
            file,
            buses: at(&mut [switch.from.0, switch.to.0].into_iter()),
            bound: binder.place(file),
        });
    }
    for (row, t) in net.transformers_3w().iter().enumerate() {
        if !t.in_service {
            continue;
        }
        let file = FileElement::Transformer3w(row);
        out.push(Element {
            file,
            buses: at(&mut t.windings.iter().map(|w| w.bus.0)),
            bound: binder.place(file),
        });
    }
    out
}

fn subsystem(
    binder: &Binder<'_>,
    sub: &SubsystemSet,
    name: &str,
    position: &HashMap<usize, usize>,
) -> Result<Vec<bool>, String> {
    let found = sub
        .get(name)
        .ok_or_else(|| format!("subsystem '{name}' is not in the .sub file"))?;
    let mut inside = vec![false; position.len()];
    for bus in found.select_buses(binder.parsed()) {
        if let Some(&p) = position.get(&bus.0) {
            inside[p] = true;
        }
    }
    if !inside.contains(&true) {
        return Err(format!("subsystem '{name}' holds no bus of the network"));
    }
    Ok(inside)
}

#[allow(clippy::too_many_arguments)]
fn select(
    dc: &DcModel,
    elements: &[Element],
    inside: &[bool],
    ties: bool,
    range: Option<(f64, f64)>,
    kv: &[f64],
    out: &mut [bool],
    gone: &mut Vec<(FileElement, String)>,
) -> usize {
    let filter = BranchFilter::new(range.map(|(low, high)| KvRange { low, high }), None);
    let within = |v: f64| filter.kv.is_none_or(|range| range.contains(v));
    let mut count = 0;
    for element in elements {
        let held = element.buses.iter().filter(|&&p| inside[p]).count();
        let in_scope = if ties {
            held > 0 && held < element.buses.len()
        } else {
            held == element.buses.len()
        };
        if !in_scope {
            continue;
        }
        match &element.bound {
            Bound::Branches(branches) => {
                for &e in branches {
                    if filter.keeps(dc, e) {
                        out[e] = true;
                        count += 1;
                    }
                }
            }

            Bound::Gone(why) => {
                let file = |&p: &usize| within(kv[p]);
                let shown = match element.file {
                    FileElement::Branch(_) | FileElement::Switch(_) => {
                        element.buses.iter().all(file)
                    }
                    FileElement::Transformer3w(_) => element.buses.iter().any(file),
                };
                if shown {
                    gone.push((element.file, why.clone()));
                }
            }
        }
    }
    count
}

#[derive(Default)]
struct Bands {
    bands: Vec<Option<(f64, f64)>>,
    lines: Vec<(usize, usize)>,
}

impl Bands {
    fn narrow(
        &mut self,
        n: usize,
        buses: &[usize],
        (lo, hi): (f64, f64),
        line: usize,
    ) -> Result<(), (usize, usize)> {
        if buses.is_empty() {
            return Ok(());
        }
        self.bands.resize(n, None);
        self.lines.resize(n, (0, 0));
        for &k in buses {
            let (a, b) = self.bands[k].unwrap_or((lo, hi));
            let (la, lb) = if self.bands[k].is_none() {
                (line, line)
            } else {
                self.lines[k]
            };
            if lo > b {
                return Err((k, lb));
            }
            if hi < a {
                return Err((k, la));
            }
            self.bands[k] = Some((a.max(lo), b.min(hi)));
            self.lines[k] = (
                if lo > a { line } else { la },
                if hi < b { line } else { lb },
            );
        }
        Ok(())
    }
}

fn deviate(
    deviations: &mut [Option<(f64, Option<f64>)>],
    buses: &[usize],
    drop: f64,
    rise: Option<f64>,
) {
    for &k in buses {
        deviations[k] = Some(match deviations[k] {
            None => (drop, rise),
            Some((d, r)) => (
                d.min(drop),
                match (r, rise) {
                    (Some(a), Some(b)) => Some(a.min(b)),
                    (a, b) => a.or(b),
                },
            ),
        });
    }
}

type Stated = ((f64, f64), (usize, usize));

fn own(bus_scopes: &Bands, subsystems: &Bands, n: usize) -> Vec<Option<Stated>> {
    let pick = |b: &Bands, p: usize| {
        b.bands
            .get(p)
            .copied()
            .flatten()
            .map(|band| (band, b.lines[p]))
    };
    (0..n)
        .map(|p| pick(bus_scopes, p).or_else(|| pick(subsystems, p)))
        .collect()
}

#[derive(Clone, Debug)]
pub(crate) struct FileBus {
    pub(crate) id: usize,
    pub(crate) dense: Option<usize>,
    pub(crate) band: Option<Stated>,
    pub(crate) base_band: Option<Stated>,
    pub(crate) deviation: Option<(f64, Option<f64>)>,
}

impl FileBus {
    pub(crate) fn checked(&self) -> bool {
        self.band.is_some() || self.deviation.is_some()
    }

    pub(crate) fn clear(&mut self) {
        (self.band, self.base_band, self.deviation) = (None, None, None);
    }
}

pub(crate) struct Unfolded {
    pub(crate) monitored: Monitored,

    pub(crate) buses: Vec<FileBus>,

    pub(crate) n: usize,
}

impl Unfolded {
    pub(crate) fn unfold(monitored: Monitored, binder: &Binder<'_>) -> Unfolded {
        let n = binder.dc().n;
        let stated = |checks: &[Option<(f64, f64)>], k: usize| {
            checks.get(k).copied().flatten().map(|band| (band, (0, 0)))
        };
        let buses = binder
            .parsed()
            .buses()
            .iter()
            .map(|b| {
                let dense = match binder.bus(b.id.0) {
                    Ok(BusBound::Dense(k)) => Some(k),
                    _ => None,
                };
                FileBus {
                    id: b.id.0,
                    dense,
                    band: dense.and_then(|k| stated(&monitored.bands, k)),
                    base_band: dense.and_then(|k| stated(&monitored.base_bands, k)),
                    deviation: dense.and_then(|k| monitored.deviations.get(k).copied().flatten()),
                }
            })
            .collect();
        Unfolded {
            monitored,
            buses,
            n,
        }
    }

    pub(crate) fn fold(self) -> Result<Monitored, String> {
        let mut out = self.monitored;
        out.bands = fold(&self.buses, self.n, "contingency", |b| b.band)?;
        let base = fold(&self.buses, self.n, "base case", |b| b.base_band)?;

        out.base_bands = if base.iter().any(Option::is_some) {
            base
        } else {
            Vec::new()
        };
        out.deviations = vec![None; self.n];
        for bus in &self.buses {
            if let (Some((drop, rise)), Some(k)) = (bus.deviation, bus.dense) {
                deviate(&mut out.deviations, &[k], drop, rise);
            }
        }
        Ok(out)
    }
}

fn fold(
    buses: &[FileBus],
    n: usize,
    what: &str,
    band: impl Fn(&FileBus) -> Option<Stated>,
) -> Result<Vec<Option<(f64, f64)>>, String> {
    let mut ends: Vec<Option<[(f64, usize, usize); 2]>> = vec![None; n];
    for (p, bus) in buses.iter().enumerate() {
        let (Some(((lo, hi), (lo_line, hi_line))), Some(k)) = (band(bus), bus.dense) else {
            continue;
        };
        ends[k] = Some(match ends[k] {
            None => [(lo, lo_line, p), (hi, hi_line, p)],
            Some([low, high]) => {
                let clash = |line: usize, (_, other, q): (f64, usize, usize)| {
                    format!(
                        "line {line}: the {what} band this line states for bus {} and the one line {other} states for bus {} overlap in nothing, and the bus merge joins the two",
                        buses[p].id, buses[q].id
                    )
                };
                if lo > high.0 {
                    return Err(clash(lo_line, high));
                }
                if hi < low.0 {
                    return Err(clash(hi_line, low));
                }
                [
                    if lo > low.0 { (lo, lo_line, p) } else { low },
                    if hi < high.0 { (hi, hi_line, p) } else { high },
                ]
            }
        });
    }
    Ok(ends
        .iter()
        .map(|end| end.map(|[low, high]| (low.0, high.0)))
        .collect())
}

fn kv_range(at: &mut Cursor<'_>) -> Option<Option<(f64, f64)>> {
    if !at.keyword("KVRANGE") {
        return Some(None);
    }
    let lo: f64 = at.number()?;
    let hi: f64 = at.number()?;
    (lo.is_finite() && hi.is_finite() && lo >= 0. && lo <= hi).then_some(Some((lo, hi)))
}

pub fn read_mon(dc: &DcModel, text: &str, sub: &SubsystemSet) -> Result<Monitored, String> {
    read(&dc.binding(), text, sub)?.fold()?.bound(dc)
}

pub(crate) fn read(
    binder: &Binder<'_>,
    text: &str,
    sub: &SubsystemSet,
) -> Result<Unfolded, String> {
    crate::contingency::list::check_size(text)?;
    let dc = binder.dc();

    let file = binder.parsed().buses();
    let n = file.len();
    let ids: Vec<usize> = file.iter().map(|b| b.id.0).collect();
    let position: HashMap<usize, usize> = ids.iter().enumerate().map(|(p, &id)| (id, p)).collect();
    let kv: Vec<f64> = file
        .iter()
        .map(|b| {
            if b.base_kv.is_finite() {
                b.base_kv
            } else {
                0.0
            }
        })
        .collect();
    let carrier: Vec<Option<usize>> = ids
        .iter()
        .map(|&id| match binder.bus(id) {
            Ok(BusBound::Dense(k)) => Some(k),
            _ => None,
        })
        .collect();
    let elements = elements(binder, &position);
    let mut out = Monitored {
        branches: vec![false; dc.m],
        ..Monitored::default()
    };

    let mut reported: HashSet<FileElement> = HashSet::new();
    let mut report = |out: &mut Monitored, number: usize, file: FileElement, why: &str| {
        if reported.insert(file) {
            out.unmonitored
                .push(format!("line {number}: {}: {why}", binder.name(file)));
        }
    };

    let mut deviations: Vec<Option<(f64, Option<f64>)>> = vec![None; n];
    let mut bands = Bands {
        bands: vec![None; n],
        lines: vec![(0, 0); n],
    };

    let mut base_bands = Bands::default();

    let (mut bus_bands, mut bus_base_bands) = (Bands::default(), Bands::default());

    let mut interface: Option<(usize, MonitoredInterface)> = None;
    let mut ended = false;
    for (i, line) in text.lines().enumerate() {
        let number = i + 1;
        if super::exc::unterminated_quote(line.trim()) {
            return Err(format!("line {number}: unterminated quote"));
        }
        let raw = tokens(line);
        if raw.is_empty() {
            continue;
        }
        let up = upper(&raw);
        let fail = |what: &str| format!("line {number}: {what}: {}", line.trim());
        let end = up.len() == 1 && up[0] == "END";
        if ended {
            if end {
                continue;
            }
            return Err(fail("text after the file END"));
        }
        let mut at = Cursor::new(&raw, &up, 0);
        if let Some((_, open)) = interface.as_mut() {
            if end {
                if let Some((_, done)) = interface.take() {
                    out.interfaces.push(done);
                }
                continue;
            }
            if !(at.keyword("MONITOR") && at.one_of(&["BRANCH", "LINE"]).is_some()) {
                return Err(fail("an interface holds MONITOR BRANCH lines only"));
            }
            let name = match at.branch() {
                Some(name) if at.done() => name,
                _ => return Err(fail(GRAMMAR)),
            };
            let element = binder.find(&name).map_err(|e| fail(&e))?;
            let stored_from = match element {
                FileElement::Branch(row) => binder.parsed().branches()[row].from.0,
                FileElement::Switch(row) => binder.parsed().switches()[row].from.0,
                FileElement::Transformer3w(_) => {
                    return Err(fail(&format!(
                        "interface '{}': {} needs a winding terminal",
                        open.name,
                        binder.name(element)
                    )))
                }
            };
            match binder.place(element) {
                Bound::Branches(branches) => {
                    let sign = if name.buses[0] == stored_from {
                        1.0
                    } else {
                        -1.0
                    };
                    open.members
                        .extend(branches.into_iter().map(|e| (e as u32, sign)));
                }
                Bound::Gone(why) => {
                    return Err(fail(&format!(
                        "interface '{}': {}: {why}",
                        open.name,
                        binder.name(element)
                    )))
                }
            }
            continue;
        }
        if end {
            ended = true;
            continue;
        }
        if at.keyword("VERSION") {
            continue;
        }
        if !at.keyword("MONITOR") {
            return Err(fail(GRAMMAR));
        }
        let what = at
            .one_of(&[
                "BRANCHES",
                "LINES",
                "TIES",
                "BRANCH",
                "LINE",
                "VOLTAGE",
                "INTERFACE",
            ])
            .ok_or_else(|| fail(GRAMMAR))?;
        match what {
            "BRANCHES" | "LINES" | "TIES" => {
                let ties = what == "TIES";
                if !at.keyword(if ties { "FROM" } else { "IN" }) {
                    return Err(fail(GRAMMAR));
                }
                let inside = match at.one_of(&["SUBSYSTEM", "AREA"]) {
                    Some("SUBSYSTEM") => {
                        let name = at.value().ok_or_else(|| fail(GRAMMAR))?;
                        subsystem(binder, sub, &name, &position).map_err(|e| fail(&e))?
                    }
                    Some(_) if ties => {
                        let a: usize = at.number().ok_or_else(|| fail(GRAMMAR))?;
                        let inside: Vec<bool> = file.iter().map(|b| b.area == a).collect();
                        if !inside.contains(&true) {
                            return Err(fail(&format!("area {a} holds no bus of the network")));
                        }
                        inside
                    }
                    _ => return Err(fail(GRAMMAR)),
                };
                let range = kv_range(&mut at).ok_or_else(|| fail(GRAMMAR))?;
                if !at.done() {
                    return Err(fail(GRAMMAR));
                }
                let mut gone = Vec::new();
                let count = select(
                    dc,
                    &elements,
                    &inside,
                    ties,
                    range,
                    &kv,
                    &mut out.branches,
                    &mut gone,
                );
                for (file, why) in gone {
                    report(&mut out, number, file, &why);
                }
                if count == 0 {
                    out.notes.push(Note::new(
                        "TARA.MON.SCOPE_EMPTY",
                        fail("monitors no branch"),
                    ));
                }
            }
            "BRANCH" | "LINE" => {
                let name = match at.branch() {
                    Some(name) if at.done() => name,
                    _ => return Err(fail(GRAMMAR)),
                };
                let element = binder.find(&name).map_err(|e| fail(&e))?;
                match binder.place(element) {
                    Bound::Branches(branches) => {
                        for e in branches {
                            out.branches[e] = true;
                        }
                    }
                    Bound::Gone(why) => report(&mut out, number, element, &why),
                }
            }
            "VOLTAGE" => {
                let kind = at
                    .one_of(&["RANGE", "DEVIATION"])
                    .ok_or_else(|| fail(GRAMMAR))?;
                let scope = at.one_of(&["SUBSYSTEM", "BUS"]);
                let (bands, base_bands) = if scope == Some("BUS") {
                    (&mut bus_bands, &mut bus_base_bands)
                } else {
                    (&mut bands, &mut base_bands)
                };
                let buses: Vec<usize> = match scope {
                    Some("SUBSYSTEM") => {
                        let name = at.value().ok_or_else(|| fail(GRAMMAR))?;
                        let level: Option<f64> = if at.keyword("KV") {
                            let kv: f64 = at.number().ok_or_else(|| fail(GRAMMAR))?;
                            if !kv.is_finite() || kv < 0. {
                                return Err(fail("monitor kV must be finite and nonnegative"));
                            }
                            Some(kv)
                        } else {
                            None
                        };
                        let inside =
                            subsystem(binder, sub, &name, &position).map_err(|e| fail(&e))?;
                        (0..n)
                            .filter(|&p| {
                                inside[p] && level.is_none_or(|v| (kv[p] - v).abs() <= KV_TOLERANCE)
                            })
                            .collect()
                    }
                    Some(_) => {
                        let id: usize = at.number().ok_or_else(|| fail(GRAMMAR))?;
                        let p = position
                            .get(&id)
                            .copied()
                            .ok_or_else(|| fail(&format!("bus {id} is not in the network")))?;
                        vec![p]
                    }
                    None => return Err(fail(GRAMMAR)),
                };
                let values: Vec<f64> = at
                    .rest()
                    .iter()
                    .map(|t| t.parse::<f64>())
                    .collect::<Result<_, _>>()
                    .map_err(|_| fail(GRAMMAR))?;
                if values.iter().any(|&x| !x.is_finite() || x < 0.) {
                    return Err(fail("voltage limits must be finite and nonnegative"));
                }
                if buses.iter().all(|&p| carrier[p].is_none()) {
                    out.notes
                        .push(Note::new("TARA.MON.SCOPE_EMPTY", fail("checks no bus")));
                }
                let ordered = |lo: f64, hi: f64| {
                    if lo <= hi {
                        Ok((lo, hi))
                    } else {
                        Err(fail("a band states its low end first"))
                    }
                };
                let overlap = |what: &str, (k, other): (usize, usize)| {
                    fail(&format!(
                        "this {what} band and the one line {other} states leave bus {} no band",
                        ids[k]
                    ))
                };
                match (kind, values.as_slice()) {
                    ("RANGE", &[a, b]) => bands
                        .narrow(n, &buses, ordered(a, b)?, number)
                        .map_err(|e| overlap("contingency", e))?,
                    ("RANGE", &[a, b, c, d]) => {
                        let (band, base) = (ordered(a, b)?, ordered(c, d)?);
                        bands
                            .narrow(n, &buses, band, number)
                            .map_err(|e| overlap("contingency", e))?;
                        base_bands
                            .narrow(n, &buses, base, number)
                            .map_err(|e| overlap("base case", e))?;
                    }
                    ("DEVIATION", &[drop]) => deviate(&mut deviations, &buses, drop, None),
                    ("DEVIATION", &[drop, rise]) => {
                        deviate(&mut deviations, &buses, drop, Some(rise))
                    }
                    _ => return Err(fail(GRAMMAR)),
                }
            }
            _ => {
                let name = at.value().ok_or_else(|| fail(GRAMMAR))?;
                let mut ratings: Vec<f64> = Vec::new();
                if at.one_of(&["RATING", "RATINGS"]).is_some() {
                    while let Some(x) = at.number::<f64>() {
                        if !x.is_finite() || x < 0.0 {
                            return Err(fail("an interface rating must be finite and nonnegative"));
                        }
                        ratings.push(x);
                    }
                    if ratings.is_empty() {
                        return Err(fail(GRAMMAR));
                    }
                    at.keyword("MW");
                }
                if !at.done() {
                    return Err(fail(GRAMMAR));
                }
                if ratings.len() > 1 {
                    out.notes.push(Note::new(
                        "TARA.MON.INTERFACE_RATINGS",
                        format!(
                            "line {number}: interface '{name}' states {} ratings; its flow is checked against the first, {} MW",
                            ratings.len(),
                            ratings[0]
                        ),
                    ));
                }
                interface = Some((
                    number,
                    MonitoredInterface {
                        name,
                        rating_mw: ratings.first().copied(),
                        members: Vec::new(),
                    },
                ));
            }
        }
    }
    if let Some((opened, open)) = interface {
        return Err(format!(
            "line {opened}: interface '{}' has no END",
            open.name
        ));
    }
    let (band, base_band) = (
        own(&bus_bands, &bands, n),
        own(&bus_base_bands, &base_bands, n),
    );
    let buses = (0..n)
        .map(|p| FileBus {
            id: ids[p],
            dense: carrier[p],
            band: band[p],
            base_band: base_band[p],
            deviation: deviations[p],
        })
        .collect();
    Ok(Unfolded {
        monitored: out,
        buses,
        n: dc.n,
    })
}
