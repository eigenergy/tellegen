//! Incremental planning and peak/light voltage and thermal calibration.
use std::collections::BTreeMap;

use powerio::{BalancedNetwork, MulticonductorNetwork};
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::{
    check, circuit::Upgrades, Check, Demand, OsmProvenance, Planner, Request, Stage, Station,
    SynthError, SERVICE_RANGE,
};

const MAX_CORRECTIONS: usize = 3;
const LIGHT: f64 = 0.3;

/// The next unit of work. A solve stage runs one feeder at one loading.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(tag = "stage", rename_all = "snake_case")]
#[cfg_attr(feature = "schema", schemars(rename = "DistributionProgress"))]
pub enum Progress {
    Inputs,
    Territories,
    Route { feeder: usize },
    Peak { feeder: usize, revision: usize },
    Light { feeder: usize, revision: usize },
    Done,
    Failed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "schema", schemars(rename = "DistributionReason"))]
pub enum Reason {
    LowVoltage,
    LineCurrent,
    WindingRating,
}

/// Each line upgrade doubles the number of equivalent parallel conductors.
/// Each transformer upgrade advances by one available catalogue size.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[cfg_attr(feature = "schema", schemars(rename = "DistributionCorrection"))]
pub struct Correction {
    pub after_check: usize,
    pub reason: Reason,
    pub bus: String,
    pub lines: usize,
    pub transformer: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[cfg_attr(feature = "schema", schemars(rename = "DistributionFeederReport"))]
pub struct FeederReport {
    pub feeder: usize,
    pub station: usize,
    pub customers: usize,
    pub peak_kw: f64,
    /// Chronological. A change invalidates both prior operating points.
    pub checks: Vec<Check>,
    pub corrections: Vec<Correction>,
    pub passed: bool,
    pub stopped: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[cfg_attr(feature = "schema", schemars(rename = "DistributionReport"))]
pub struct Report {
    pub request: Request,
    pub osm: OsmProvenance,
    pub upstream_sites_sha256: Option<String>,
    pub synth_version: String,
    pub powerio_version: String,
    pub stations: Vec<Station>,
    pub feeders: Vec<FeederReport>,
    pub passed: bool,
    pub heuristics: Vec<String>,
    pub limitations: Vec<String>,
}

#[derive(Default)]
struct Trial {
    upgrades: Upgrades,
    checks: Vec<Check>,
    corrections: Vec<Correction>,
}

impl Trial {
    fn raise(&mut self, n: &MulticonductorNetwork, index: usize) -> Option<String> {
        let xf = &n.transformers()[index];
        if xf.extras["synth"]["upgrade_available"] != true {
            return None;
        }
        *self.upgrades.transformers.entry(index).or_default() += 1;
        Some(xf.name.clone())
    }

    fn reinforce(&mut self, c: &Check, n: &MulticonductorNetwork) -> Option<Correction> {
        let mut change = Correction {
            after_check: self.checks.len(),
            reason: Reason::LowVoltage,
            bus: c.min_service.bus.clone(),
            lines: 0,
            transformer: None,
        };
        if c.line.ratio > 1. {
            let line = n.lines().iter().find(|l| l.name == c.line.element)?;
            *self.upgrades.lines.entry(line.bus_to.clone()).or_default() += 1;
            change.reason = Reason::LineCurrent;
            change.bus = c.line.bus.clone();
            change.lines = 1;
        } else if c.winding.ratio > 1. {
            let i = n
                .transformers()
                .iter()
                .position(|t| t.name == c.winding.element)?;
            change.reason = Reason::WindingRating;
            change.bus = c.winding.bus.clone();
            change.transformer = Some(self.raise(n, i)?);
        } else if c.min_service.pu < SERVICE_RANGE[0] {
            let mut parents = BTreeMap::new();
            for l in n.lines() {
                parents.insert(&l.bus_to, (&l.bus_from, None));
            }
            for (i, t) in n.transformers().iter().enumerate() {
                parents.insert(&t.windings[1].bus, (&t.windings[0].bus, Some(i)));
            }
            // The topology gate guarantees one path from this meter to the source.
            let mut bus = &c.min_service.bus;
            while let Some(&(from, xf)) = parents.get(bus) {
                if let Some(i) = xf {
                    change.transformer = self.raise(n, i);
                } else {
                    *self.upgrades.lines.entry(bus.clone()).or_default() += 1;
                    change.lines += 1;
                }
                bus = from;
            }
        } else {
            return None;
        }
        Some(change)
    }
}

/// An owned session with one compact route plan and the selected upgrades.
/// Drop the session between steps to cancel. Electrical networks are built
/// one at a time, including when returning a completed feeder to the caller.
pub struct Session {
    planner: Planner,
    next: Progress,
    trial: Trial,
    upgrades: Vec<Upgrades>,
    reports: Vec<FeederReport>,
}

impl Session {
    pub fn new(
        request: Request,
        overpass: &str,
        upstream: Option<&BalancedNetwork>,
    ) -> Result<Self, SynthError> {
        Ok(Self {
            planner: Planner::new(request, overpass, upstream)?,
            next: Progress::Inputs,
            trial: Trial::default(),
            upgrades: Vec::new(),
            reports: Vec::new(),
        })
    }

    pub fn progress(&self) -> Progress {
        self.next
    }

    /// Plan, route one feeder or solve one operating point.
    pub fn step(&mut self) -> Result<Progress, SynthError> {
        if matches!(self.next, Progress::Done | Progress::Failed) {
            return Err(SynthError::State(
                "distribution session already stopped".into(),
            ));
        }
        self.next = match std::mem::replace(&mut self.next, Progress::Failed) {
            Progress::Inputs | Progress::Territories | Progress::Route { .. } => {
                match self.planner.step()? {
                    Stage::Territories => Progress::Territories,
                    Stage::Route { feeder } => Progress::Route { feeder },
                    Stage::Done => Progress::Peak {
                        feeder: 0,
                        revision: 0,
                    },
                    _ => return Err(SynthError::State("distribution planner stopped".into())),
                }
            }
            Progress::Peak { feeder, .. } => self.solve(feeder, false)?,
            Progress::Light { feeder, .. } => self.solve(feeder, true)?,
            _ => unreachable!(),
        };
        Ok(self.next)
    }

    fn solve(&mut self, feeder: usize, light: bool) -> Result<Progress, SynthError> {
        let plan = &self.planner.plan;
        let f = &plan.feeders[feeder];
        let demand = Demand::Fraction(if light { LIGHT } else { 1. });
        let trial = &mut self.trial;
        let net = plan.build(feeder, demand, &trial.upgrades)?;
        let (c, case) = match check::run(f, net, demand) {
            Ok(result) => result,
            Err(SynthError::Engine(reason)) => {
                let point = if light { "light" } else { "peak" };
                return Ok(self.record(feeder, Some(format!("{point} solve failed: {reason}"))));
            }
            Err(error) => return Err(error),
        };
        let revision = trial.corrections.len();
        let stopped = if c.passed() {
            if !light {
                trial.checks.push(c);
                return Ok(Progress::Light { feeder, revision });
            }
            None
        } else if !c.converged || !c.original_loads {
            Some("No converged original-law solution.")
        } else if revision == MAX_CORRECTIONS {
            Some("Voltage or thermal violation remains after three revisions.")
        } else if let Some(change) = trial.reinforce(&c, case.network()) {
            trial.checks.push(c);
            trial.corrections.push(change);
            return Ok(Progress::Peak {
                feeder,
                revision: revision + 1,
            });
        } else {
            Some("No supported equipment change for this violation.")
        };
        trial.checks.push(c);
        Ok(self.record(feeder, stopped.map(str::to_owned)))
    }

    fn record(&mut self, feeder: usize, stopped: Option<String>) -> Progress {
        let plan = &self.planner.plan;
        let f = &plan.feeders[feeder];
        let trial = std::mem::take(&mut self.trial);
        self.upgrades.push(trial.upgrades);
        self.reports.push(FeederReport {
            feeder,
            station: f.station,
            customers: f.buildings.len(),
            peak_kw: f.peak_kw,
            checks: trial.checks,
            corrections: trial.corrections,
            passed: stopped.is_none(),
            stopped,
        });
        if feeder + 1 == plan.feeders.len() {
            Progress::Done
        } else {
            Progress::Peak {
                feeder: feeder + 1,
                revision: 0,
            }
        }
    }

    /// Run all remaining stages to completion.
    pub fn finish(&mut self) -> Result<Report, SynthError> {
        while self.next != Progress::Done {
            self.step()?;
        }
        self.report()
    }

    /// Return the design result, including any rejected feeders.
    pub fn report(&self) -> Result<Report, SynthError> {
        if self.next != Progress::Done {
            return Err(SynthError::State(
                "distribution session is incomplete".into(),
            ));
        }
        let p = &self.planner.plan;
        Ok(Report {
            request: p.request.clone(),
            osm: p.osm.clone(),
            upstream_sites_sha256: p.upstream_sites_sha256.clone(),
            synth_version: p.synth_version.clone(),
            powerio_version: p.powerio_version.clone(),
            stations: p.stations.clone(),
            feeders: self.reports.clone(),
            passed: self.reports.iter().all(|r| r.passed),
            heuristics: vec![
                "Street-distance capacity assignment, angular sectors and a radial Steiner approximation.".into(),
                "Peak demand by use and floor area, constant 0.95 lagging power factor and three normalized hourly profiles.".into(),
                "Contiguous split services, seeded phases targeting 5–15% head-current unbalance and an assumed 80/20 transformer size mix.".into(),
                "Original-law power flow at peak and 30%, service voltage 0.95–1.05 pu and thermal limits.".into(),
            ],
            limitations: vec![
                "The ideal station and solid grounds omit upstream impedance and neutral voltage rise.".into(),
                "Equipment, shipment mix, loading and phase assignment are synthetic. They cannot identify installed equipment or forecast demand.".into(),
                "Two snapshots cannot establish annual compliance, reliability, protection or hosting capacity. Check other operating points separately.".into(),
            ],
        })
    }

    /// Reconstruct a qualified design at the requested demand. Only peak and
    /// light load are checked automatically, including after each correction.
    pub fn snapshot(
        &self,
        feeder: usize,
        demand: Demand,
    ) -> Result<MulticonductorNetwork, SynthError> {
        if self.next != Progress::Done {
            return Err(SynthError::State(
                "distribution session is incomplete".into(),
            ));
        }
        let result = self
            .reports
            .get(feeder)
            .ok_or_else(|| SynthError::InvalidRequest(format!("unknown feeder {feeder}")))?;
        if !result.passed {
            return Err(SynthError::Engine(format!(
                "feeder {feeder} failed its design checks"
            )));
        }
        let mut net = self
            .planner
            .plan
            .build(feeder, demand, &self.upgrades[feeder])?;
        net.extras_mut().get_mut("synth").expect("generated feeder")["corrections"] =
            json!(result.corrections);
        Ok(net)
    }
}

#[cfg(test)]
mod tests;
