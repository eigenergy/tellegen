//! Road-constrained radial feeder planning and circuit generation from a caller-supplied Overpass extract.
//! Every position is a (longitude, latitude) pair in WGS84 degrees.

#[cfg(feature = "distribution-pf")]
mod check;
mod circuit;
#[cfg(feature = "distribution-pf")]
mod design;
mod input;
mod profiles;
mod roads;
mod territories;
#[cfg(test)]
mod tests;

#[cfg(feature = "distribution-pf")]
pub use check::{Check, Limit, Quantity, Voltage, SERVICE_RANGE};
#[cfg(feature = "distribution-pf")]
pub use design::{Correction, FeederReport, Progress, Reason, Report, Session};
pub use profiles::{Demand, LoadClass};

use powerio::BalancedNetwork;
use serde::{Deserialize, Serialize};

use crate::report::OsmProvenance;
use crate::{Region, SynthError};

type Point = (f64, f64);

/// Maximum UTF-8 size of the supplied Overpass extract.
pub const MAX_EXTRACT_BYTES: usize = 8 * 1024 * 1024;

/// Supported US primary distribution classes, line to line.
pub const PRIMARY_KV: [f64; 4] = [4.16, 12.47, 13.2, 24.9];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "schema", schemars(rename = "DistributionRequest"))]
pub struct Request {
    pub region: Region,
    pub seed: u64,
    #[serde(default)]
    pub settings: Settings,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(default, deny_unknown_fields)]
#[cfg_attr(feature = "schema", schemars(rename = "DistributionSettings"))]
pub struct Settings {
    /// Capacity of each station, including synthetic ones.
    pub station_kw: f64,
    pub feeder_kw: f64,
    /// Low side where no supported distribution voltage is tagged.
    pub primary_kv: f64,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            station_kw: 20_000.0,
            feeder_kw: 5_000.0,
            primary_kv: 12.47,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Plan {
    pub request: Request,
    pub osm: OsmProvenance,
    /// Hash of the in-region candidate buses before street attachment.
    pub upstream_sites_sha256: Option<String>,
    pub synth_version: String,
    pub powerio_version: String,
    /// Street intersections, way points and projected attachments.
    pub vertices: Vec<Point>,
    pub stations: Vec<Station>,
    pub buildings: Vec<Building>,
    pub feeders: Vec<Feeder>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[cfg_attr(feature = "schema", schemars(rename = "DistributionStation"))]
pub struct Station {
    pub source: StationSource,
    pub position: Point,
    pub vertex: usize,
    pub high_kv: Option<f64>,
    pub primary_kv: f64,
    pub primary_tagged: bool,
    pub peak_kw: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "schema", schemars(rename = "DistributionStationSource"))]
pub enum StationSource {
    Bus(usize),
    Osm { kind: String, id: i64 },
    Synthetic,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Building {
    pub way: i64,
    pub position: Point,
    pub vertex: usize,
    pub kind: String,
    /// Accepted building:levels value. Missing values imply one floor.
    pub levels: Option<f64>,
    pub floor_m2: f64,
    pub watts_per_m2: f64,
    pub peak_kw: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Feeder {
    /// Index in Plan::stations. Feeders sharing a street have separate circuits.
    pub station: usize,
    pub peak_kw: f64,
    /// Indices in Plan::buildings.
    pub buildings: Vec<usize>,
    /// Parent before child, rooted at the station's street vertex.
    pub spans: Vec<Span>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Span {
    pub from: usize,
    pub to: usize,
    pub way: i64,
    pub arterial: bool,
    pub length_m: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    Inputs,
    Territories,
    Route { feeder: usize },
    Done,
    Failed,
}

/// An owned session. A host can yield between stages or cancel by dropping it.
pub struct Planner {
    plan: Plan,
    stage: Stage,
    roads: roads::Graph,
    osm: String,
    upstream: Option<BalancedNetwork>,
}

impl Planner {
    pub fn new(
        request: Request,
        overpass: &str,
        upstream: Option<&BalancedNetwork>,
    ) -> Result<Self, SynthError> {
        input::validate(&request, overpass, upstream)?;
        Ok(Self {
            plan: Plan {
                request,
                osm: OsmProvenance::default(),
                upstream_sites_sha256: None,
                synth_version: crate::VERSION.into(),
                powerio_version: powerio::VERSION.into(),
                vertices: Vec::new(),
                stations: Vec::new(),
                buildings: Vec::new(),
                feeders: Vec::new(),
            },
            stage: Stage::Inputs,
            roads: roads::Graph::default(),
            osm: overpass.to_owned(),
            upstream: upstream.cloned(),
        })
    }

    /// The next unit of work, or Done after the last route.
    pub fn stage(&self) -> Stage {
        self.stage
    }

    /// Advance one stage or route a single feeder.
    pub fn step(&mut self) -> Result<Stage, SynthError> {
        if matches!(self.stage, Stage::Done | Stage::Failed) {
            return Err(SynthError::State(
                "distribution planner already stopped".into(),
            ));
        }
        self.stage = match std::mem::replace(&mut self.stage, Stage::Failed) {
            Stage::Inputs => {
                self.roads = input::read(&mut self.plan, &self.osm, self.upstream.as_ref())?;
                self.osm = String::new();
                self.upstream = None;
                Stage::Territories
            }
            Stage::Territories => {
                territories::assign(&mut self.plan, &self.roads)?;
                Stage::Route { feeder: 0 }
            }
            Stage::Route { feeder } => {
                let circuit = &self.plan.feeders[feeder];
                let root = self.plan.stations[circuit.station].vertex;
                let taps = circuit
                    .buildings
                    .iter()
                    .map(|&i| self.plan.buildings[i].vertex);
                self.plan.feeders[feeder].spans = self.roads.route(root, taps)?;
                if feeder + 1 == self.plan.feeders.len() {
                    Stage::Done
                } else {
                    Stage::Route { feeder: feeder + 1 }
                }
            }
            Stage::Done | Stage::Failed => unreachable!(),
        };
        Ok(self.stage)
    }

    /// Run any remaining stages and take the complete plan.
    pub fn finish(mut self) -> Result<Plan, SynthError> {
        while self.stage != Stage::Done {
            self.step()?;
        }
        Ok(self.plan)
    }
}

/// Run the same pipeline as the incremental planner.
pub fn plan(
    request: Request,
    overpass: &str,
    upstream: Option<&BalancedNetwork>,
) -> Result<Plan, SynthError> {
    Planner::new(request, overpass, upstream)?.finish()
}
