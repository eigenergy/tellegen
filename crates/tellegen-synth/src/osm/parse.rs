//! Overpass JSON documents and the OSM power tags the grid build reads. The
//! tag parsers are written by hand (no regular expressions) to keep the wasm
//! small, and accept the spellings real OpenStreetMap data carries.

use std::collections::BTreeMap;

use serde::Deserialize;
use sha2::{Digest, Sha256};

use crate::error::SynthError;
use crate::report::OsmProvenance;
use crate::request::Fuel;

#[derive(Deserialize)]
#[serde(bound(deserialize = "Nodes: Deserialize<'de>"))]
struct Document<Nodes> {
    #[serde(default)]
    osm3s: Option<Osm3s>,
    #[serde(default)]
    elements: Vec<Element<Nodes>>,
}

#[derive(Deserialize)]
struct Osm3s {
    #[serde(default)]
    timestamp_osm_base: Option<String>,
    #[serde(default)]
    copyright: Option<String>,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
pub(crate) struct LatLon {
    pub lat: f64,
    pub lon: f64,
}

#[derive(Deserialize, PartialEq)]
pub(crate) struct Element<Nodes> {
    #[serde(rename = "type")]
    pub kind: String,
    pub id: i64,
    // Distribution roads join on node identity. Transmission callers skip this column.
    pub nodes: Option<Nodes>,
    #[serde(default)]
    lat: Option<f64>,
    #[serde(default)]
    lon: Option<f64>,
    #[serde(default)]
    center: Option<LatLon>,
    /// `out geom` geometry of a way; Overpass writes `null` for a node it
    /// could not resolve.
    #[serde(default)]
    pub geometry: Vec<Option<LatLon>>,
    #[serde(default)]
    tags: BTreeMap<String, String>,
    /// A relation's members (`out body`).
    #[serde(default)]
    members: Vec<Member>,
}

/// One member of a relation.
#[derive(Deserialize, PartialEq)]
pub(crate) struct Member {
    #[serde(rename = "type")]
    kind: String,
    #[serde(rename = "ref")]
    id: i64,
    #[serde(default)]
    role: String,
}

impl<Nodes> Element<Nodes> {
    /// A node's own position, or the centre `out center` gives a way or
    /// relation: `(lon, lat)`.
    pub(crate) fn point(&self) -> Option<(f64, f64)> {
        match (self.lon, self.lat, self.center) {
            (Some(lon), Some(lat), _) => Some((lon, lat)),
            (_, _, Some(c)) => Some((c.lon, c.lat)),
            _ => None,
        }
    }

    pub(crate) fn tag(&self, key: &str) -> &str {
        self.tags.get(key).map(String::as_str).unwrap_or("")
    }
}

/// A substation site with every voltage level its tags list, in kV, highest
/// first; empty when it states none.
#[derive(Clone, Debug, PartialEq)]
pub struct OsmSubstation {
    pub id: i64,
    pub lon: f64,
    pub lat: f64,
    pub kvs: Vec<f64>,
}

/// A transmission line or cable way.
#[derive(Clone, Debug, PartialEq)]
pub struct OsmLine {
    /// The way ids stitched into this line.
    pub ids: Vec<i64>,
    /// `(lon, lat)` polyline.
    pub geometry: Vec<(f64, f64)>,
    /// Highest level the way carries circuits at, kV; 0 when untagged
    /// (inferred later).
    pub kv: f64,
    /// The levels the voltage tag lists, kV, highest first, with the circuits
    /// the way carries at each ([`line_circuits`]); empty when untagged. A way
    /// on shared towers (`"400000;220000"`) carries circuits at each of them.
    pub levels: Vec<(f64, u32)>,
    pub circuits: u32,
    /// The rule that set `circuits`.
    pub circuit_source: CircuitSource,
    /// `power=cable`: an underground or submarine cable.
    pub is_cable: bool,
    /// A cable tagged `location=underwater` (or `submarine=yes`).
    pub is_submarine: bool,
    /// `frequency=0` on the way or, when the way states no frequency, on
    /// every circuit relation it is a section of: a DC line.
    pub is_dc: bool,
}

/// The rule that set a mapped way's circuit count, in the order the rules
/// are tried ([`line_circuits`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum CircuitSource {
    /// The way's `circuits` tag.
    Tag,
    /// One circuit per value of the way's `voltage` tag (`66000;66000;33000`
    /// is three circuits).
    VoltageList,
    /// One circuit per circuit relation the way is a section of.
    Relation,
    /// `cables / 3`: three conductors per three-phase AC circuit.
    Cables,
    /// None of the above: one circuit.
    #[default]
    Default,
}

impl CircuitSource {
    pub const ALL: [CircuitSource; 5] = [
        CircuitSource::Tag,
        CircuitSource::VoltageList,
        CircuitSource::Relation,
        CircuitSource::Cables,
        CircuitSource::Default,
    ];

    /// The OSM count key that reports the circuits this rule set.
    pub fn count_key(self) -> &'static str {
        match self {
            CircuitSource::Tag => "circuits_from_tag",
            CircuitSource::VoltageList => "circuits_from_voltage_list",
            CircuitSource::Relation => "circuits_from_relation",
            CircuitSource::Cables => "circuits_from_cables",
            CircuitSource::Default => "circuits_default",
        }
    }
}

/// Circuits counted by each [`CircuitSource`], in [`CircuitSource::ALL`]
/// order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CircuitSources(pub [u32; 5]);

impl CircuitSources {
    /// `circuits` circuits, all set by `source`.
    pub fn of(source: CircuitSource, circuits: u32) -> Self {
        let mut out = Self::default();
        out.0[source as usize] = circuits;
        out
    }

    pub fn total(&self) -> u32 {
        self.0.iter().sum()
    }

    /// Add `other`, then remove circuits beyond `cap`, from the last rule in
    /// the order backwards, as a corridor's count is capped.
    pub fn add_capped(&mut self, other: &Self, cap: u32) {
        for (a, b) in self.0.iter_mut().zip(other.0) {
            *a = a.saturating_add(b);
        }
        let mut excess = self.total().saturating_sub(cap);
        for a in self.0.iter_mut().rev() {
            let cut = excess.min(*a);
            *a -= cut;
            excess -= cut;
        }
    }
}

/// A power plant or generator.
#[derive(Clone, Debug, PartialEq)]
pub struct OsmPlant {
    pub id: i64,
    pub lon: f64,
    pub lat: f64,
    pub fuel: Fuel,
    /// Tagged electrical output, MW; `None` when untagged.
    pub capacity_mw: Option<f64>,
    /// `power=generator`: one unit, often inside a mapped `power=plant`.
    pub is_generator: bool,
}

/// An HVDC converter station.
#[derive(Clone, Debug, PartialEq)]
pub struct OsmConverter {
    pub id: i64,
    pub lon: f64,
    pub lat: f64,
    pub kv: f64,
}

/// What a set of Overpass documents holds for the grid build.
pub struct ParsedDocument {
    pub provenance: OsmProvenance,
    pub substations: Vec<OsmSubstation>,
    pub lines: Vec<OsmLine>,
    pub plants: Vec<OsmPlant>,
    pub converters: Vec<OsmConverter>,
}

/// Parse one Overpass JSON document or the two documents from an
/// antimeridian-crossing request. Elements seen twice are kept once. Reject
/// oversized inputs before creating the mapped graph.
pub fn parse_document(text: &str) -> Result<ParsedDocument, SynthError> {
    parse_document_with_limits(
        text,
        crate::osm::MAX_OSM_DOCUMENT_BYTES,
        crate::osm::MAX_OSM_ELEMENTS,
    )
}

/// Decode Overpass elements and retain the source notice before deduplication.
pub(crate) fn read_elements<Nodes: serde::de::DeserializeOwned>(
    text: &str,
    max_document_bytes: usize,
    max_elements: usize,
) -> Result<(OsmProvenance, impl Iterator<Item = Element<Nodes>>), SynthError> {
    if text.len() > max_document_bytes {
        return Err(SynthError::Osm(format!(
            "document is {} bytes, over the {} byte safety limit",
            text.len(),
            max_document_bytes
        )));
    }
    let trimmed = text.trim_start();
    let documents: Vec<Document<Nodes>> = if trimmed.starts_with('[') {
        serde_json::from_str(trimmed)
    } else {
        serde_json::from_str(trimmed).map(|d| vec![d])
    }
    .map_err(|e| SynthError::Osm(format!("cannot parse the Overpass JSON: {e}")))?;
    let element_count: usize = documents.iter().map(|d| d.elements.len()).sum();
    if element_count > max_elements {
        return Err(SynthError::Osm(format!(
            "response contains {element_count} elements, over the {max_elements} element safety limit"
        )));
    }
    let copyright = documents
        .iter()
        .find_map(|d| d.osm3s.as_ref().and_then(|o| o.copyright.clone()));
    let licence = copyright
        .as_deref()
        .and_then(osm_licence_from_copyright)
        .map(str::to_owned);
    let provenance = OsmProvenance {
        generator: "overpass".to_owned(),
        timestamp_osm_base: documents
            .iter()
            .find_map(|d| d.osm3s.as_ref().and_then(|o| o.timestamp_osm_base.clone())),
        copyright,
        licence,
        document_sha256: Sha256::digest(text.as_bytes())
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect(),
        elements: 0,
        counts: BTreeMap::new(),
    };
    Ok((provenance, documents.into_iter().flat_map(|d| d.elements)))
}

/// Parse an Overpass document under the host's explicit resource limits.
pub fn parse_document_with_limits(
    text: &str,
    max_document_bytes: usize,
    max_elements: usize,
) -> Result<ParsedDocument, SynthError> {
    let (provenance, elements) =
        read_elements::<serde::de::IgnoredAny>(text, max_document_bytes, max_elements)?;
    let mut seen = std::collections::BTreeSet::new();
    let mut out = ParsedDocument {
        provenance,
        substations: Vec::new(),
        lines: Vec::new(),
        plants: Vec::new(),
        converters: Vec::new(),
    };
    // Line ways wait for the circuit relations, which Overpass writes last.
    let mut ways: Vec<Element<serde::de::IgnoredAny>> = Vec::new();
    let mut circuits: Vec<CircuitRelation> = Vec::new();
    // `power=line_section` relations: the ways each groups.
    let mut sections: BTreeMap<i64, Vec<i64>> = BTreeMap::new();
    let mut busbars = 0u64;
    for el in elements {
        if !seen.insert((el.kind.clone(), el.id)) {
            continue;
        }
        out.provenance.elements += 1;
        if el.kind == "relation" {
            let power = el.tag("power");
            if power == "circuit" || el.tag("route") == "power" {
                circuits.push(CircuitRelation::new(&el));
                continue;
            }
            if power == "line_section" {
                let members = el.members.iter().filter(|m| {
                    m.kind == "way" && matches!(m.role.as_str(), "" | "line" | "section")
                });
                sections.insert(el.id, members.map(|m| m.id).collect());
                continue;
            }
        }
        match el.tag("power") {
            "substation" => {
                let (Some((lon, lat)), kvs) = (el.point(), parse_voltages(el.tag("voltage")))
                else {
                    continue;
                };
                // Kept without a voltage too: the site stage takes it from the
                // lines ending there.
                out.substations.push(OsmSubstation {
                    id: el.id,
                    lon,
                    lat,
                    kvs,
                });
            }
            "line" | "cable" => {
                // Busbars and bays are wiring inside a substation.
                if matches!(el.tag("line"), "busbar" | "bay") {
                    busbars += 1;
                    continue;
                }
                if el.geometry.iter().flatten().nth(1).is_some() {
                    ways.push(el);
                }
            }
            power @ ("plant" | "generator") => {
                let Some((lon, lat)) = el.point() else {
                    continue;
                };
                let output = match el.tag("plant:output:electricity") {
                    "" => el.tag("generator:output:electricity"),
                    s => s,
                };
                let source = match el.tag("plant:source") {
                    "" => el.tag("generator:source"),
                    s => s,
                };
                out.plants.push(OsmPlant {
                    id: el.id,
                    lon,
                    lat,
                    fuel: parse_fuel(source),
                    capacity_mw: parse_power_mw(output),
                    is_generator: power == "generator",
                });
            }
            "converter" => {
                let Some((lon, lat)) = el.point() else {
                    continue;
                };
                out.converters.push(OsmConverter {
                    id: el.id,
                    lon,
                    lat,
                    kv: parse_voltage(el.tag("voltage")),
                });
            }
            _ => {}
        }
    }
    // The circuit relations each way is a section of, directly or through a
    // `power=line_section` relation.
    let mut way_circuits: BTreeMap<i64, Vec<usize>> = BTreeMap::new();
    for (k, circuit) in circuits.iter().enumerate() {
        let mut members: Vec<i64> = Vec::new();
        for &(is_relation, id) in &circuit.sections {
            match is_relation {
                false => members.push(id),
                true => members.extend(sections.get(&id).into_iter().flatten()),
            }
        }
        members.sort_unstable();
        members.dedup();
        for id in members {
            way_circuits.entry(id).or_default().push(k);
        }
    }
    let mut traction = 0u64;
    let mut voltage_from = [0u64; 3];
    for el in ways {
        let relations: Vec<&CircuitRelation> = way_circuits
            .get(&el.id)
            .map(|ks| ks.iter().map(|&k| &circuits[k]).collect())
            .unwrap_or_default();
        let Some(line) = read_line(&el, &relations) else {
            traction += 1;
            continue;
        };
        voltage_from[line.1 as usize] += 1;
        out.lines.push(line.0);
    }
    let counts = &mut out.provenance.counts;
    counts.insert(
        "substations_tagged".to_owned(),
        out.substations.iter().filter(|s| !s.kvs.is_empty()).count() as u64,
    );
    counts.insert("lines_tagged".to_owned(), out.lines.len() as u64);
    counts.insert("lines_traction_dropped".to_owned(), traction);
    counts.insert("lines_busbar_bay_dropped".to_owned(), busbars);
    counts.insert("circuit_relations".to_owned(), circuits.len() as u64);
    for (key, n) in [
        "line_voltage_tagged",
        "line_voltage_from_relation",
        "line_voltage_untagged",
    ]
    .into_iter()
    .zip(voltage_from)
    {
        counts.insert(key.to_owned(), n);
    }
    counts.insert("plants_tagged".to_owned(), out.plants.len() as u64);
    counts.insert("converters_tagged".to_owned(), out.converters.len() as u64);
    Ok(out)
}

/// Return the recognized licence identifier in an Overpass attribution notice.
///
/// Keep the source notice verbatim as well; this field is only a machine-readable hint.
fn osm_licence_from_copyright(copyright: &str) -> Option<&'static str> {
    let notice = copyright.to_ascii_lowercase();
    if notice.contains("opendatacommons.org/licenses/odbl") || notice.contains("under odbl") {
        Some("ODbL-1.0")
    } else {
        None
    }
}

/// The numbers in a voltage tag, in volts: `"380000;220000"`, `"110000"`.
fn voltage_values(tag: &str) -> impl Iterator<Item = f64> + '_ {
    tag.split([';', ',', '/', ' '])
        .filter_map(|part| part.trim().parse::<f64>().ok())
        .filter(|v| v.is_finite() && *v > 0.0)
}

/// The highest voltage a tag lists, kV; 0 when nothing parses.
pub fn parse_voltage(tag: &str) -> f64 {
    voltage_values(tag).fold(0.0, f64::max) / 1000.0
}

/// Every distinct voltage level a tag lists, kV, highest first. The caller
/// applies its voltage floor.
pub fn parse_voltages(tag: &str) -> Vec<f64> {
    let mut kvs: Vec<f64> = voltage_values(tag).map(|v| v / 1000.0).collect();
    kvs.sort_by(|a, b| b.partial_cmp(a).unwrap());
    kvs.dedup_by(|a, b| (*a - *b).abs() < 1e-9);
    kvs
}

/// Most circuits one mapped way, or one corridor of joined ways, may carry.
/// Real lines carry a handful; anything above this is a tagging error, and
/// every circuit becomes a branch row.
pub const MAX_OSM_CIRCUITS: u32 = 12;

/// The circuits a `circuits` tag states, between one and [`MAX_OSM_CIRCUITS`].
fn circuits_tag(circuits: &str) -> Option<u32> {
    circuits
        .trim()
        .parse::<u32>()
        .ok()
        .map(|c| c.clamp(1, MAX_OSM_CIRCUITS))
}

/// Circuits on a line with one voltage level or none and no circuit
/// relation: the `circuits` tag, else `cables / 3`, else one.
pub fn parse_circuits(circuits: &str, cables: &str) -> u32 {
    line_circuits(&[], circuits_tag(circuits), &[], cables, false).1
}

/// The levels a line's voltage tag lists, kV, highest first, with the
/// circuits the way carries at each, for a way that is no circuit
/// relation's section ([`line_circuits`]). An untagged way has no levels.
pub fn parse_levels(voltage: &str, circuits: &str, cables: &str) -> Vec<(f64, u32)> {
    let kvs: Vec<f64> = voltage_values(voltage).map(|v| v / 1000.0).collect();
    line_circuits(&kvs, circuits_tag(circuits), &[], cables, false).0
}

/// A way's circuits, the levels they run at (kV, highest first) and the rule
/// that counted them. The rules are tried in order:
///
/// 1. the `circuits` tag (`circuits`);
/// 2. one circuit per value of a voltage tag that lists two or more
///    (`kvs`, in tag order: `66000;66000;33000` is three circuits);
/// 3. one circuit per circuit relation the way is a section of
///    (`relation_kvs`, 0 for a relation that states no voltage);
/// 4. `cables / 3` for a three-phase AC line (`cables`; OpenStreetMap no
///    longer recommends deriving circuits from it, and it is often wrong);
/// 5. one.
///
/// The voltages name one level per circuit, so the circuits are shared among
/// the levels in proportion to how often each is listed: the way's own
/// voltages, else those of its relations. Largest remainders round the
/// shares, ties going to the higher level, so the levels carry exactly the
/// way's circuits, and a level whose share rounds to none is left out. A
/// relation that states no voltage runs at the way's.
pub fn line_circuits(
    kvs: &[f64],
    circuits: Option<u32>,
    relation_kvs: &[f64],
    cables: &str,
    is_dc: bool,
) -> (Vec<(f64, u32)>, u32, CircuitSource) {
    if let Some(c) = circuits {
        let known: Vec<f64> = relation_kvs.iter().copied().filter(|k| *k > 0.0).collect();
        let from = if kvs.is_empty() { &known[..] } else { kvs };
        return (share_levels(from, c), c, CircuitSource::Tag);
    }
    if kvs.len() >= 2 {
        let c = (kvs.len() as u32).min(MAX_OSM_CIRCUITS);
        return (share_levels(kvs, c), c, CircuitSource::VoltageList);
    }
    let own = kvs.first().copied();
    if !relation_kvs.is_empty() {
        let c = (relation_kvs.len() as u32).min(MAX_OSM_CIRCUITS);
        let from: Vec<f64> = relation_kvs
            .iter()
            .map(|&k| if k > 0.0 { k } else { own.unwrap_or(0.0) })
            .filter(|k| *k > 0.0)
            .collect();
        return (share_levels(&from, c), c, CircuitSource::Relation);
    }
    let (c, source) = match cables.trim().parse::<f64>() {
        Ok(n) if n.is_finite() && !is_dc => (
            ((n / 3.0).round() as u32).clamp(1, MAX_OSM_CIRCUITS),
            CircuitSource::Cables,
        ),
        _ => (1, CircuitSource::Default),
    };
    (own.map(|kv| vec![(kv, c)]).unwrap_or_default(), c, source)
}

/// Share `total` circuits among the levels `kvs` lists, in proportion to how
/// often each is listed ([`line_circuits`]).
fn share_levels(kvs: &[f64], total: u32) -> Vec<(f64, u32)> {
    let mut kvs = kvs.to_vec();
    kvs.sort_by(|a, b| b.total_cmp(a));
    // (level, times listed)
    let mut listed: Vec<(f64, u32)> = Vec::new();
    for kv in kvs {
        match listed.last_mut() {
            Some((last, times)) if (*last - kv).abs() < 1e-9 => *times += 1,
            _ => listed.push((kv, 1)),
        }
    }
    if listed.len() < 2 {
        return listed.into_iter().map(|(kv, _)| (kv, total)).collect();
    }
    let n: u32 = listed.iter().map(|l| l.1).sum();
    let mut shares: Vec<u32> = listed.iter().map(|&(_, m)| total * m / n).collect();
    let left = total - shares.iter().sum::<u32>();
    // Largest remainder first; the stable sort keeps the higher level first
    // on a tie.
    let mut order: Vec<usize> = (0..listed.len()).collect();
    order.sort_by_key(|&k| std::cmp::Reverse(total * listed[k].1 % n));
    for &k in order.iter().take(left as usize) {
        shares[k] += 1;
    }
    listed
        .iter()
        .zip(shares)
        .filter(|&(_, c)| c > 0)
        .map(|(&(kv, _), c)| (kv, c))
        .collect()
}

/// Where a way's voltage came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum VoltageSource {
    Way = 0,
    Relation = 1,
    Untagged = 2,
}

/// The kinds of system a frequency tag names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Frequency {
    Ac,
    /// `0`: HVDC.
    Dc,
    /// 16.7 Hz (16.67): a railway traction network.
    Traction,
}

/// Each value of a frequency tag in order, `None` where one does not parse;
/// empty for an untagged element.
fn frequencies(tag: &str) -> Vec<Option<Frequency>> {
    if tag.trim().is_empty() {
        return Vec::new();
    }
    tag.split(';')
        .map(|v| {
            let v = v.trim();
            let v = v.strip_suffix("Hz").unwrap_or(v).trim();
            let f = v.replace(',', ".").parse::<f64>().ok()?;
            Some(if f == 0.0 {
                Frequency::Dc
            } else if (f - 16.7).abs() < 0.05 {
                Frequency::Traction
            } else {
                Frequency::Ac
            })
        })
        .collect()
}

/// What a circuit relation (`power=circuit`, or the older `route=power`)
/// states about the ways it runs on.
struct CircuitRelation {
    /// `power=circuit` rather than `route=power`.
    current: bool,
    /// The highest voltage it lists, kV; 0 when untagged.
    kv: f64,
    /// Its frequency, when every value it lists is of one kind.
    frequency: Option<Frequency>,
    /// Its sections: `(is a relation, id)`. A `power=line_section` relation
    /// groups the ways of one section.
    sections: Vec<(bool, i64)>,
}

impl CircuitRelation {
    fn new<N>(el: &Element<N>) -> Self {
        let current = el.tag("power") == "circuit";
        let sections = el
            .members
            .iter()
            .filter(|m| match m.kind.as_str() {
                // `line` is the role of the older form and of early circuits.
                "way" => matches!(m.role.as_str(), "" | "line" | "section"),
                "relation" => current && m.role == "section",
                _ => false,
            })
            .map(|m| (m.kind == "relation", m.id))
            .collect();
        let kinds = frequencies(el.tag("frequency"));
        let frequency = match kinds.first() {
            Some(&Some(f)) if kinds.iter().all(|k| *k == Some(f)) => Some(f),
            _ => None,
        };
        Self {
            current,
            kv: parse_voltage(el.tag("voltage")),
            frequency,
            sections,
        }
    }
}

/// A line or cable way read with the circuit relations it is a section of,
/// and where its voltage came from; `None` for a railway traction line.
///
/// A traction circuit is one at 16.7 Hz, on the way's frequency tag (a value
/// per voltage when it lists as many as the voltage tag) or, when the way
/// states none, on its relation. A way whose circuits are all traction is
/// dropped; otherwise its traction circuits are taken out of its voltages
/// and its `circuits` tag. `frequency=0` on the way, or on every relation
/// when the way states none, makes a DC line. A way in both relation forms
/// counts only its `power=circuit` relations, so a circuit mapped twice
/// while the older form is replaced counts once.
fn read_line<N>(
    el: &Element<N>,
    relations: &[&CircuitRelation],
) -> Option<(OsmLine, VoltageSource)> {
    let current = relations.iter().any(|r| r.current);
    let mut relations: Vec<&CircuitRelation> = relations
        .iter()
        .copied()
        .filter(|r| r.current == current)
        .collect();
    let mut kvs: Vec<f64> = voltage_values(el.tag("voltage"))
        .map(|v| v / 1000.0)
        .collect();
    let tagged_voltage = !kvs.is_empty();
    let rail = Some(Frequency::Traction);
    let own = frequencies(el.tag("frequency"));
    let tagged = el.tag("circuits").trim().parse::<u32>().ok();
    // A `circuits` tag less its traction circuits: one per traction
    // relation, or the traction values' share of the way's frequency list.
    let circuits: Option<u32>;
    let is_dc;
    let rails: u32;
    if own.is_empty() {
        let (rails_of, rest): (Vec<&CircuitRelation>, Vec<&CircuitRelation>) =
            relations.iter().copied().partition(|r| r.frequency == rail);
        if !rails_of.is_empty() && rest.is_empty() {
            return None;
        }
        for r in &rails_of {
            if let Some(i) = kvs.iter().position(|kv| (kv - r.kv).abs() < 1e-9) {
                kvs.remove(i);
            }
        }
        rails = rails_of.len() as u32;
        circuits = tagged.map(|c| c.saturating_sub(rails));
        is_dc = !rest.is_empty() && rest.iter().all(|r| r.frequency == Some(Frequency::Dc));
        relations = rest;
    } else {
        if own.iter().all(|f| *f == rail) {
            return None;
        }
        let n = own.len() as u32;
        rails = own.iter().filter(|f| **f == rail).count() as u32;
        if own.len() == kvs.len() {
            kvs = kvs
                .into_iter()
                .zip(&own)
                .filter(|(_, f)| **f != rail)
                .map(|(kv, _)| kv)
                .collect();
        }
        // `voltage=380000;110000`, `frequency=50;16.7`, `circuits=4`: two
        // of the four are traction circuits.
        circuits = tagged.map(|c| {
            let share = (f64::from(c) * f64::from(rails) / f64::from(n)).round();
            c.saturating_sub(share as u32)
        });
        is_dc = own
            .iter()
            .filter(|f| **f != rail)
            .all(|f| *f == Some(Frequency::Dc));
        relations.retain(|r| r.frequency != rail);
    }
    let circuits = circuits.map(|c| c.clamp(1, MAX_OSM_CIRCUITS));
    let relation_kvs: Vec<f64> = relations.iter().map(|r| r.kv).collect();
    let voltage = if tagged_voltage {
        VoltageSource::Way
    } else if relation_kvs.iter().any(|k| *k > 0.0) {
        VoltageSource::Relation
    } else {
        VoltageSource::Untagged
    };
    // The cables of a way with traction circuits include theirs.
    let cables = if rails > 0 { "" } else { el.tag("cables") };
    let (levels, circuits, circuit_source) =
        line_circuits(&kvs, circuits, &relation_kvs, cables, is_dc);
    let is_cable = el.tag("power") == "cable";
    let line = OsmLine {
        ids: vec![el.id],
        geometry: el
            .geometry
            .iter()
            .flatten()
            .map(|p| (p.lon, p.lat))
            .collect(),
        kv: levels.first().map_or(0.0, |l| l.0),
        levels,
        circuits,
        circuit_source,
        is_cable,
        is_submarine: is_cable
            && (el
                .tag("location")
                .split(';')
                .any(|v| v.trim() == "underwater")
                || el.tag("submarine") == "yes"),
        is_dc,
    };
    Some((line, voltage))
}

/// A plant or generator source tag as a fuel family; the first listed source
/// counts. Oil, geothermal, biomass, waste and unknown sources map to gas,
/// the dispatchable thermal family they price like.
pub fn parse_fuel(source: &str) -> Fuel {
    let s = source
        .split([';', ','])
        .next()
        .unwrap_or("")
        .trim()
        .to_lowercase();
    if s.is_empty() {
        Fuel::Gas
    } else if s.contains("coal") || s == "lignite" {
        Fuel::Coal
    } else if s == "solar" || s == "photovoltaic" {
        Fuel::Solar
    } else if s == "wind" {
        Fuel::Wind
    } else if matches!(s.as_str(), "hydro" | "water" | "tidal" | "wave" | "stream") {
        Fuel::Hydro
    } else if s == "nuclear" {
        Fuel::Nuclear
    } else if s == "battery" || s.contains("storage") {
        Fuel::Storage
    } else {
        Fuel::Gas
    }
}

/// An OSM power value in MW: `"1300 MW"`, `"1.3 GW"`, `"600 kW"`, `"1300
/// megawatt"`, `"1300 MVA"` (read as MW for a nameplate estimate), `"1,300
/// MW"`, `"1.5e3 W"`, and `"2x600 MW"` for identical units. A bare number is
/// watts, OSM's base unit. `None` for `"yes"`, blank or unparseable values.
pub fn parse_power_mw(value: &str) -> Option<f64> {
    let s: String = value
        .trim()
        .to_lowercase()
        .chars()
        .filter(|c| *c != ',')
        .collect();
    if s.is_empty() || s == "yes" {
        return None;
    }
    let mut rest = s.as_str();
    let mut multiplier = 1.0;
    // "NxM": N identical units of M.
    let digits = rest.chars().take_while(|c| c.is_ascii_digit()).count();
    if digits > 0 {
        let after = rest[digits..].trim_start();
        if let Some(tail) = after.strip_prefix('x').or_else(|| after.strip_prefix('×')) {
            multiplier = rest[..digits].parse::<f64>().ok()?;
            rest = tail.trim_start();
        }
    }
    let (number, tail) = leading_number(rest)?;
    let tail = tail.trim_start();
    let (factor, unit_len) = [
        ("giga", 1000.0),
        ("mega", 1.0),
        ("kilo", 0.001),
        ("g", 1000.0),
        ("m", 1.0),
        ("k", 0.001),
        ("", 1e-6),
    ]
    .iter()
    .find_map(|&(prefix, factor)| {
        let after = tail.strip_prefix(prefix)?;
        ["watt", "va", "w"]
            .iter()
            .find(|unit| after.starts_with(*unit))
            .map(|unit| (factor, prefix.len() + unit.len()))
    })
    .unwrap_or((1e-6, 0));
    // The unit must end the word ("mw" yes, "mwh" no).
    if tail[unit_len..]
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic())
    {
        return None;
    }
    let mw = multiplier * number * factor;
    mw.is_finite().then_some(mw)
}

/// A leading decimal number with an optional sign, fraction and exponent,
/// and the text after it.
fn leading_number(s: &str) -> Option<(f64, &str)> {
    let bytes = s.as_bytes();
    let mut i = 0;
    if i < bytes.len() && (bytes[i] == b'-' || bytes[i] == b'+') {
        i += 1;
    }
    let start_digits = i;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
    }
    if i < bytes.len() && bytes[i] == b'.' {
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
    }
    if i == start_digits || (i == start_digits + 1 && bytes[start_digits] == b'.') {
        return None;
    }
    if i < bytes.len() && bytes[i] == b'e' {
        let mut j = i + 1;
        if j < bytes.len() && (bytes[j] == b'-' || bytes[j] == b'+') {
            j += 1;
        }
        let exp_start = j;
        while j < bytes.len() && bytes[j].is_ascii_digit() {
            j += 1;
        }
        if j > exp_start {
            i = j;
        }
    }
    s[..i].parse::<f64>().ok().map(|v| (v, &s[i..]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn voltage_tags() {
        assert_eq!(parse_voltage("220000;110000"), 220.0);
        assert_eq!(parse_voltage("400000"), 400.0);
        assert_eq!(parse_voltage(""), 0.0);
        assert_eq!(parse_voltage("high"), 0.0);
        assert_eq!(parse_voltages("380000;220000;220000"), vec![380.0, 220.0]);
        assert_eq!(parse_voltages("110000 / 20000"), vec![110.0, 20.0]);
    }

    #[test]
    fn levels_share_the_circuits_by_how_often_each_is_listed() {
        // One voltage per circuit, tagged or not.
        assert_eq!(
            parse_levels("380000;110000;110000", "3", ""),
            [(380.0, 1), (110.0, 2)]
        );
        assert_eq!(
            parse_levels("380000;110000;110000", "", ""),
            [(380.0, 1), (110.0, 2)]
        );
        // The voltage list counts the circuits before the cables do.
        assert_eq!(
            parse_levels("380000;110000;110000", "", "18"),
            [(380.0, 1), (110.0, 2)]
        );
        assert_eq!(
            parse_levels("400000;220000", "4", ""),
            [(400.0, 2), (220.0, 2)]
        );
        // An odd circuit goes to the higher level on a tie.
        assert_eq!(
            parse_levels("400000;220000", "3", ""),
            [(400.0, 2), (220.0, 1)]
        );
        // Fewer circuits than levels: never more than tagged.
        assert_eq!(parse_levels("400000;220000", "1", ""), [(400.0, 1)]);
        assert_eq!(
            parse_levels("380000;110000;110000;110000", "1", ""),
            [(110.0, 1)]
        );
        // A level listed twice is two circuits; one level keeps the way's
        // circuits; an untagged way has none.
        assert_eq!(parse_levels("110000;110000", "", ""), [(110.0, 2)]);
        assert_eq!(parse_levels("110000;110000", "", "3"), [(110.0, 2)]);
        assert_eq!(parse_levels("110000", "", "6"), [(110.0, 2)]);
        assert_eq!(parse_levels("220000", "2", ""), [(220.0, 2)]);
        assert!(parse_levels("", "2", "").is_empty());
        for voltage in [
            "400000;220000",
            "380000;110000;110000",
            "380000;220000;110000;110000;110000",
        ] {
            for c in 1..=MAX_OSM_CIRCUITS {
                let levels = parse_levels(voltage, &c.to_string(), "");
                assert_eq!(levels.iter().map(|l| l.1).sum::<u32>(), c, "{voltage} {c}");
            }
        }
        // A line's voltage is the highest level it carries circuits at.
        let parsed = parse_document(
            r#"{"elements":[{"type":"way","id":1,
                "geometry":[{"lon":8.2,"lat":50.0},{"lon":8.9,"lat":50.05}],
                "tags":{"power":"line","voltage":"380000;110000;110000;110000","circuits":"1"}}]}"#,
        )
        .unwrap();
        assert_eq!(parsed.lines[0].kv, 110.0);
        assert_eq!(parsed.lines[0].levels, [(110.0, 1)]);
    }

    /// A line way `id` with `tags`, two points long.
    fn way(id: i64, tags: &str) -> String {
        format!(
            r#"{{"type":"way","id":{id},"geometry":[{{"lat":50.0,"lon":8.0}},{{"lat":50.1,"lon":8.2}}],"tags":{{{tags}}}}}"#
        )
    }

    fn document(elements: &[String]) -> ParsedDocument {
        parse_document(&format!(r#"{{"elements":[{}]}}"#, elements.join(","))).unwrap()
    }

    fn line(parsed: &ParsedDocument, id: i64) -> &OsmLine {
        parsed
            .lines
            .iter()
            .find(|l| l.ids == [id])
            .expect("line kept")
    }

    #[test]
    fn circuit_relations_count_the_circuits_a_way_does_not_tag() {
        let parsed = document(&[
            // Two circuits, one naming the way directly, one through a
            // line section relation.
            way(1, r#""power":"line","voltage":"220000""#),
            r#"{"type":"relation","id":90,"tags":{"type":"power","power":"line_section"},
                "members":[{"type":"way","ref":1,"role":""}]}"#
                .to_owned(),
            r#"{"type":"relation","id":91,"tags":{"type":"power","power":"circuit","voltage":"220000"},
                "members":[{"type":"relation","ref":90,"role":"section"},{"type":"node","ref":5,"role":"substation"}]}"#
                .to_owned(),
            r#"{"type":"relation","id":92,"tags":{"type":"power","power":"circuit"},
                "members":[{"type":"way","ref":1,"role":"section"},{"type":"way","ref":2,"role":"section"},
                           {"type":"way","ref":3,"role":"section"}]}"#
                .to_owned(),
            // The way's own count wins over its relations.
            way(2, r#""power":"line","voltage":"220000","circuits":"1""#),
            // An untagged way takes its relation's voltage.
            way(3, r#""power":"line""#),
            // The older form: role `line`, and a circuit mapped in both
            // forms counts once.
            way(4, r#""power":"line","voltage":"110000""#),
            r#"{"type":"relation","id":93,"tags":{"type":"route","route":"power","voltage":"110000"},
                "members":[{"type":"way","ref":4,"role":"line"},{"type":"way","ref":5,"role":"line"}]}"#
                .to_owned(),
            r#"{"type":"relation","id":94,"tags":{"type":"route","route":"power","voltage":"110000"},
                "members":[{"type":"way","ref":4,"role":"line"}]}"#
                .to_owned(),
            way(5, r#""power":"line","voltage":"110000""#),
            r#"{"type":"relation","id":95,"tags":{"type":"power","power":"circuit","voltage":"110000"},
                "members":[{"type":"way","ref":5,"role":"section"}]}"#
                .to_owned(),
        ]);
        let one = line(&parsed, 1);
        assert_eq!(
            (one.circuits, one.circuit_source),
            (2, CircuitSource::Relation)
        );
        assert_eq!(one.levels, [(220.0, 2)]);
        let two = line(&parsed, 2);
        assert_eq!((two.circuits, two.circuit_source), (1, CircuitSource::Tag));
        // Relation 92 states no voltage: it runs at the way's, and way 3
        // has none, so its voltage is left to inference.
        let three = line(&parsed, 3);
        assert_eq!((three.kv, three.circuits), (0.0, 1));
        assert_eq!(three.circuit_source, CircuitSource::Relation);
        let four = line(&parsed, 4);
        assert_eq!(
            (four.circuits, four.circuit_source),
            (2, CircuitSource::Relation)
        );
        let five = line(&parsed, 5);
        assert_eq!(
            (five.circuits, five.circuit_source),
            (1, CircuitSource::Relation)
        );
        let counts = &parsed.provenance.counts;
        assert_eq!(counts["circuit_relations"], 5);
        assert_eq!(counts["line_voltage_tagged"], 4);
        assert_eq!(counts["line_voltage_untagged"], 1);
        assert_eq!(counts["line_voltage_from_relation"], 0);
    }

    #[test]
    fn a_way_without_a_voltage_takes_its_circuits_voltages() {
        let parsed = document(&[
            way(1, r#""power":"line""#),
            r#"{"type":"relation","id":91,"tags":{"type":"power","power":"circuit","voltage":"380000"},
                "members":[{"type":"way","ref":1,"role":"section"}]}"#
                .to_owned(),
            r#"{"type":"relation","id":92,"tags":{"type":"power","power":"circuit","voltage":"220000"},
                "members":[{"type":"way","ref":1,"role":"section"}]}"#
                .to_owned(),
        ]);
        let one = line(&parsed, 1);
        assert_eq!(one.kv, 380.0);
        assert_eq!(one.levels, [(380.0, 1), (220.0, 1)]);
        assert_eq!(parsed.provenance.counts["line_voltage_from_relation"], 1);
    }

    #[test]
    fn circuit_counts_follow_the_rule_order() {
        let parsed = document(&[
            way(
                1,
                r#""power":"line","voltage":"66000;66000;33000","cables":"3""#,
            ),
            way(2, r#""power":"cable","voltage":"110000","cables":"6""#),
            way(3, r#""power":"line","voltage":"110000""#),
            way(
                4,
                r#""power":"line","voltage":"110000;110000","circuits":"1""#,
            ),
            // Cables do not count the circuits of a DC line.
            way(
                5,
                r#""power":"cable","voltage":"320000","frequency":"0","cables":"2""#,
            ),
        ]);
        let one = line(&parsed, 1);
        assert_eq!(
            (one.circuits, one.circuit_source),
            (3, CircuitSource::VoltageList)
        );
        assert_eq!(one.levels, [(66.0, 2), (33.0, 1)]);
        let two = line(&parsed, 2);
        assert_eq!(
            (two.circuits, two.circuit_source),
            (2, CircuitSource::Cables)
        );
        let three = line(&parsed, 3);
        assert_eq!(
            (three.circuits, three.circuit_source),
            (1, CircuitSource::Default)
        );
        let four = line(&parsed, 4);
        assert_eq!(
            (four.circuits, four.circuit_source),
            (1, CircuitSource::Tag)
        );
        let five = line(&parsed, 5);
        assert!(five.is_dc);
        assert_eq!(
            (five.circuits, five.circuit_source),
            (1, CircuitSource::Default)
        );
    }

    #[test]
    fn railway_traction_lines_are_dropped() {
        let parsed = document(&[
            way(1, r#""power":"line","voltage":"110000","frequency":"16.7""#),
            way(2, r#""power":"line","voltage":"110000","frequency":"16.67""#),
            // Shared towers: the traction circuit leaves, the others stay.
            way(
                3,
                r#""power":"line","voltage":"220000;110000;110000","frequency":"50;50;16.7","circuits":"3""#,
            ),
            way(
                7,
                r#""power":"line","voltage":"380000;110000","frequency":"50;16.7","circuits":"4","cables":"10""#,
            ),
            // A way whose only circuit is a traction circuit.
            way(4, r#""power":"line","voltage":"110000""#),
            r#"{"type":"relation","id":91,"tags":{"type":"power","power":"circuit","voltage":"110000","frequency":"16.7"},
                "members":[{"type":"way","ref":4,"role":"section"},{"type":"way","ref":5,"role":"section"}]}"#
                .to_owned(),
            // A way carrying a traction circuit and a 50 Hz one.
            way(5, r#""power":"line","voltage":"110000;110000""#),
            r#"{"type":"relation","id":92,"tags":{"type":"power","power":"circuit","voltage":"110000","frequency":"50"},
                "members":[{"type":"way","ref":5,"role":"section"}]}"#
                .to_owned(),
            way(6, r#""power":"line","voltage":"400000","frequency":"0""#),
        ]);
        assert!(parsed.lines.iter().all(|l| ![1, 2, 4].contains(&l.ids[0])));
        let three = line(&parsed, 3);
        assert_eq!(three.levels, [(220.0, 1), (110.0, 1)]);
        assert_eq!(
            (three.circuits, three.circuit_source),
            (2, CircuitSource::Tag)
        );
        let five = line(&parsed, 5);
        assert_eq!(five.levels, [(110.0, 1)]);
        assert_eq!(five.circuits, 1);
        let six = line(&parsed, 6);
        assert!(six.is_dc, "frequency=0 is HVDC, not traction");
        // Two values, one of them traction: half the four circuits go.
        let seven = line(&parsed, 7);
        assert_eq!(seven.levels, [(380.0, 2)]);
        assert_eq!(
            (seven.circuits, seven.circuit_source),
            (2, CircuitSource::Tag)
        );
        let counts = &parsed.provenance.counts;
        assert_eq!(counts["lines_traction_dropped"], 3);
        assert_eq!(counts["lines_tagged"], 4);
    }

    #[test]
    fn busbars_and_bays_are_dropped_and_submarine_cables_marked() {
        let parsed = document(&[
            way(1, r#""power":"line","voltage":"220000","line":"busbar""#),
            way(2, r#""power":"line","voltage":"220000","line":"bay""#),
            way(3, r#""power":"cable","voltage":"220000","line":"busbar""#),
            way(
                4,
                r#""power":"cable","voltage":"220000","location":"underwater""#,
            ),
            way(
                5,
                r#""power":"cable","voltage":"220000","location":"underground""#,
            ),
            way(6, r#""power":"line","voltage":"220000""#),
        ]);
        assert_eq!(parsed.provenance.counts["lines_busbar_bay_dropped"], 3);
        assert_eq!(parsed.lines.len(), 3);
        let four = line(&parsed, 4);
        assert!(four.is_cable && four.is_submarine);
        let five = line(&parsed, 5);
        assert!(five.is_cable && !five.is_submarine);
        assert!(!line(&parsed, 6).is_cable);
    }

    #[test]
    fn capped_sources_keep_the_earlier_rules() {
        let mut sources = CircuitSources::of(CircuitSource::Tag, 8);
        sources.add_capped(&CircuitSources::of(CircuitSource::Default, 3), 12);
        sources.add_capped(&CircuitSources::of(CircuitSource::Cables, 4), 12);
        assert_eq!(sources.total(), 12);
        assert_eq!(sources.0, [8, 0, 0, 4, 0]);
    }

    #[test]
    fn circuits_and_fuels() {
        assert_eq!(parse_circuits("2", ""), 2);
        assert_eq!(parse_circuits("", "6"), 2);
        assert_eq!(parse_circuits("", "3"), 1);
        assert_eq!(parse_circuits("0", ""), 1);
        assert_eq!(parse_circuits("", ""), 1);
        assert_eq!(parse_circuits("", "inf"), 1);
        assert_eq!(parse_fuel("coal;gas"), Fuel::Coal);
        assert_eq!(parse_fuel("lignite"), Fuel::Coal);
        assert_eq!(parse_fuel("photovoltaic"), Fuel::Solar);
        assert_eq!(parse_fuel("Wind"), Fuel::Wind);
        assert_eq!(parse_fuel("water"), Fuel::Hydro);
        assert_eq!(parse_fuel("nuclear"), Fuel::Nuclear);
        assert_eq!(parse_fuel("battery"), Fuel::Storage);
        assert_eq!(parse_fuel("biomass"), Fuel::Gas);
        assert_eq!(parse_fuel(""), Fuel::Gas);
    }

    #[test]
    fn power_values() {
        let close = |v: Option<f64>, x: f64| v.is_some_and(|v| (v - x).abs() < 1e-9);
        assert!(close(parse_power_mw("1300 MW"), 1300.0));
        assert!(close(parse_power_mw("1.3 GW"), 1300.0));
        assert!(close(parse_power_mw("600 kW"), 0.6));
        assert!(close(parse_power_mw("1300 megawatt"), 1300.0));
        assert!(close(parse_power_mw("1300 MVA"), 1300.0));
        assert!(close(parse_power_mw("1,300 MW"), 1300.0));
        assert!(close(parse_power_mw("1.5e3 W"), 0.0015));
        assert!(close(parse_power_mw("2x600 MW"), 1200.0));
        assert!(close(parse_power_mw("2 × 600 MW"), 1200.0));
        assert!(close(parse_power_mw("50000000"), 50.0));
        assert!(close(parse_power_mw("-5 MW"), -5.0));
        assert_eq!(parse_power_mw("yes"), None);
        assert_eq!(parse_power_mw(""), None);
        assert_eq!(parse_power_mw("lots"), None);
        assert_eq!(parse_power_mw("5 MWh"), None);
    }

    #[test]
    fn oversized_raw_document_is_refused_before_json_parsing() {
        let oversized = " ".repeat(crate::osm::MAX_OSM_DOCUMENT_BYTES + 1);
        let err = match parse_document(&oversized) {
            Err(err) => err,
            Ok(_) => panic!("oversized document was accepted"),
        };
        assert!(err.to_string().contains("safety limit"), "{err}");
    }

    #[test]
    fn host_resource_limits_are_enforced() {
        let document = r#"{"elements":[]}"#;
        assert!(parse_document_with_limits(document, 1, 10)
            .err()
            .expect("oversized document should fail")
            .to_string()
            .contains("byte safety limit"));

        let document = r#"{"elements":[{"type":"node","id":1},{"type":"node","id":2}]}"#;
        assert!(parse_document_with_limits(document, 1024, 1)
            .err()
            .expect("too many elements should fail")
            .to_string()
            .contains("element safety limit"));
    }

    #[test]
    fn osm_licence_is_extracted_without_replacing_the_original_notice() {
        let doc =
            r#"{"osm3s":{"copyright":"The data is made available under ODbL."},"elements":[]}"#;
        let parsed = parse_document(doc).unwrap();
        assert_eq!(parsed.provenance.licence.as_deref(), Some("ODbL-1.0"));
        assert_eq!(
            parsed.provenance.copyright.as_deref(),
            Some("The data is made available under ODbL.")
        );

        let unknown = r#"{"osm3s":{"copyright":"Attribution notice with no known licence identifier."},"elements":[]}"#;
        let parsed = parse_document(unknown).unwrap();
        assert_eq!(parsed.provenance.licence, None);
        assert_eq!(
            parsed.provenance.copyright.as_deref(),
            Some("Attribution notice with no known licence identifier.")
        );
    }

    #[test]
    fn documents_and_arrays_of_documents() {
        let doc = r#"{"osm3s":{"timestamp_osm_base":"2026-10-01T00:00:00Z","copyright":"The data included in this document is from www.openstreetmap.org. The data is made available under ODbL."},"elements":[
            {"type":"node","id":1,"lat":40.0,"lon":1.0,"tags":{"power":"substation","voltage":"220000;110000"}},
            {"type":"way","id":2,"center":{"lat":40.5,"lon":1.5},"tags":{"power":"plant","plant:source":"wind","plant:output:electricity":"2x50 MW"}},
            {"type":"way","id":3,"geometry":[{"lat":40.0,"lon":1.0},null,{"lat":40.5,"lon":1.5}],"tags":{"power":"line","voltage":"220000","circuits":"2"}},
            {"type":"node","id":4,"lat":40.2,"lon":1.2,"tags":{"power":"converter","voltage":"320000"}},
            {"type":"node","id":5,"lat":40.2,"lon":1.2,"tags":{"amenity":"cafe"}}
        ]}"#;
        let parsed = parse_document(doc).unwrap();
        assert_eq!(
            parsed.provenance.timestamp_osm_base.as_deref(),
            Some("2026-10-01T00:00:00Z")
        );
        assert!(parsed
            .provenance
            .copyright
            .as_deref()
            .is_some_and(|c| c.ends_with("under ODbL.")));
        assert_eq!(parsed.provenance.elements, 5);
        assert_eq!(parsed.substations[0].kvs, vec![220.0, 110.0]);
        assert_eq!(parsed.plants[0].fuel, Fuel::Wind);
        assert_eq!(parsed.plants[0].capacity_mw, Some(100.0));
        assert_eq!(parsed.lines[0].geometry.len(), 2);
        assert_eq!(parsed.lines[0].circuits, 2);
        assert_eq!(parsed.converters[0].kv, 320.0);
        let both = format!("[{doc},{doc}]");
        let parsed = parse_document(&both).unwrap();
        assert_eq!(
            parsed.provenance.elements, 5,
            "duplicates across halves count once"
        );
        assert!(parse_document("{not json").is_err());
    }
}
