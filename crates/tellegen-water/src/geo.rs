//! Geographic layers joined onto a water network: points onto nodes, routes
//! onto links.
//!
//! Layers arrive as PowerIO's canonical `.geo.json` (what the main engine's
//! tolerant reader writes for any GeoJSON or CSV sidecar): a GeoJSON
//! FeatureCollection whose `powerio_geo` member states the coordinate space
//! and, when known, the coordinate system; each feature's properties give
//! its `target` (`bus` for points, `branch` for routes), `uid`, `id`,
//! `name`, and a route's `from` and `to`. Power and water share that
//! vocabulary: a bus is a node and a branch a link here.
//!
//! A point matches the node whose ID equals its `id`, `uid`, or `name`
//! (exactly, else ignoring case, as EPANET's IDs are compared); a route
//! matches a link the same way, else the one link joining its `from` and
//! `to` nodes either way round. A matched route gives its link's interior
//! vertices, and its ends locate end nodes that have no position yet.

use std::collections::HashMap;

use serde_json::Value;

/// How a layer's coordinates relate to the earth.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Space {
    /// Longitude and latitude, on the named system (WGS 84 when unnamed).
    Geographic(Option<String>),
    /// Projected, in the named system when stated.
    Projected(Option<String>),
    /// A drawing with no earth referent.
    Diagram,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Key {
    pub uid: Option<String>,
    pub id: Option<String>,
    pub name: Option<String>,
}

#[derive(Clone, Debug)]
pub(crate) struct Route {
    pub key: Key,
    pub from: Option<String>,
    pub to: Option<String>,
    pub path: Vec<[f64; 2]>,
}

/// One or more layers, read and merged.
#[derive(Clone, Debug)]
pub(crate) struct Layer {
    pub space: Space,
    pub points: Vec<(Key, [f64; 2])>,
    pub routes: Vec<Route>,
}

fn string(props: &serde_json::Map<String, Value>, key: &str) -> Option<String> {
    match props.get(key)? {
        Value::String(s) if !s.trim().is_empty() => Some(s.trim().to_owned()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

fn pair(v: &Value) -> Option<[f64; 2]> {
    let a = v.as_array()?;
    let (x, y) = (a.first()?.as_f64()?, a.get(1)?.as_f64()?);
    (x.is_finite() && y.is_finite()).then_some([x, y])
}

/// Read canonical `.geo.json` layers and merge them. Their spaces must
/// agree: two files in different coordinate systems cannot both be placed.
pub(crate) fn read_layers(texts: &[String]) -> Result<Layer, String> {
    let mut merged: Option<Layer> = None;
    for text in texts {
        let doc: Value =
            serde_json::from_str(text).map_err(|e| format!("geographic layer: {e}"))?;
        let member = doc.get("powerio_geo");
        let crs = member
            .and_then(|m| m.get("crs"))
            .and_then(Value::as_str)
            .map(str::to_owned);
        let space = match member.and_then(|m| m.get("space")).and_then(Value::as_str) {
            Some("projected") => Space::Projected(crs),
            Some("diagram") => Space::Diagram,
            _ => Space::Geographic(crs),
        };
        let mut layer = Layer {
            space,
            points: Vec::new(),
            routes: Vec::new(),
        };
        let features = doc
            .get("features")
            .and_then(Value::as_array)
            .ok_or("geographic layer: no features")?;
        for f in features {
            let empty = serde_json::Map::new();
            let props = f
                .get("properties")
                .and_then(Value::as_object)
                .unwrap_or(&empty);
            let key = Key {
                uid: string(props, "uid"),
                id: string(props, "id"),
                name: string(props, "name"),
            };
            let geometry = f.get("geometry");
            let coords = geometry.and_then(|g| g.get("coordinates"));
            match geometry.and_then(|g| g.get("type")).and_then(Value::as_str) {
                Some("Point") => {
                    if let Some(p) = coords.and_then(pair) {
                        layer.points.push((key, p));
                    }
                }
                Some("LineString") => {
                    let path: Vec<[f64; 2]> = coords
                        .and_then(Value::as_array)
                        .map(|a| a.iter().filter_map(pair).collect())
                        .unwrap_or_default();
                    if path.len() >= 2 {
                        layer.routes.push(Route {
                            key,
                            from: string(props, "from"),
                            to: string(props, "to"),
                            path,
                        });
                    }
                }
                _ => {}
            }
        }
        merged = Some(match merged {
            None => layer,
            Some(mut m) => {
                if m.space != layer.space {
                    return Err(format!(
                        "the geographic files disagree on their coordinates ({} and {})",
                        describe(&m.space),
                        describe(&layer.space)
                    ));
                }
                m.points.extend(layer.points);
                m.routes.extend(layer.routes);
                m
            }
        });
    }
    merged.ok_or_else(|| "no geographic layer".to_owned())
}

pub(crate) fn describe(space: &Space) -> String {
    match space {
        Space::Geographic(c) => format!(
            "longitude and latitude ({})",
            c.as_deref().unwrap_or("WGS 84")
        ),
        Space::Projected(Some(c)) => format!("projected ({c})"),
        Space::Projected(None) => "projected, system unnamed".to_owned(),
        Space::Diagram => "a drawing".to_owned(),
    }
}

/// IDs resolved exactly, else ignoring case.
pub(crate) struct Ids<'a> {
    exact: HashMap<&'a str, usize>,
    folded: HashMap<String, Option<usize>>,
}

impl<'a> Ids<'a> {
    pub fn new(ids: impl IntoIterator<Item = &'a str>) -> Self {
        let mut exact = HashMap::new();
        let mut folded: HashMap<String, Option<usize>> = HashMap::new();
        for (i, id) in ids.into_iter().enumerate() {
            exact.insert(id, i);
            folded
                .entry(id.to_lowercase())
                .and_modify(|e| *e = None) // ambiguous ignoring case
                .or_insert(Some(i));
        }
        Self { exact, folded }
    }

    pub fn find(&self, id: &str) -> Option<usize> {
        self.exact
            .get(id)
            .copied()
            .or_else(|| self.folded.get(&id.to_lowercase()).copied().flatten())
    }

    pub fn key(&self, key: &Key) -> Option<usize> {
        [&key.id, &key.uid, &key.name]
            .into_iter()
            .flatten()
            .find_map(|k| self.find(k))
    }
}

/// What a join matched, for the import log.
#[derive(Clone, Debug, Default, serde::Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct GeoReport {
    pub matched_nodes: usize,
    pub matched_links: usize,
    pub unmatched_features: usize,
    /// Nodes left without a position (their links are not drawn).
    pub unlocated_nodes: usize,
    /// The layer's coordinate system, adopted for the file's own
    /// coordinates because none was named.
    pub crs_adopted: Option<String>,
    pub notes: Vec<String>,
}
