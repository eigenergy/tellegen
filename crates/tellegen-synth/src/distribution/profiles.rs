//! Representative, local-clock daily profiles. Peak design uses the sum of
//! individual peaks, irrespective of the hour at which each profile peaks.
mod hourly;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::{Building, SynthError};

/// The demand class assigned to a customer from its use and floor area.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum LoadClass {
    Residential,
    Office,
    Industrial,
}

impl Building {
    /// Return a profile class, using floor area for unclassified buildings.
    pub fn load_class(&self) -> LoadClass {
        match self.kind.to_ascii_lowercase().as_str() {
            "industrial" | "warehouse" | "factory" => LoadClass::Industrial,
            "office" | "commercial" | "retail" | "school" | "public" => LoadClass::Office,
            "house" | "detached" | "apartments" | "residential" | "terrace" => {
                LoadClass::Residential
            }
            _ if self.floor_m2 >= 1000. => LoadClass::Office,
            _ => LoadClass::Residential,
        }
    }
}

impl LoadClass {
    /// P and Q as fractions of this customer's peak, from midnight through 23:00.
    pub fn profile(self) -> [f64; 24] {
        match self {
            Self::Residential => hourly::RESIDENTIAL,
            Self::Office => hourly::OFFICE,
            Self::Industrial => hourly::INDUSTRIAL,
        }
        .map(|x| f64::from(x) / 1_000_000.)
    }
}

/// Select a uniform fraction of each customer's peak or a local clock hour.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "schema", schemars(rename = "DistributionDemand"))]
pub enum Demand {
    Fraction(f64),
    Hour(u8),
}

impl Demand {
    pub(super) fn validate(self) -> Result<(), SynthError> {
        match self {
            Self::Fraction(k) if (0.0..=1.0).contains(&k) => Ok(()),
            Self::Hour(0..=23) => Ok(()),
            _ => Err(SynthError::InvalidRequest(
                "use a loading in [0, 1] or an integer hour from 0 to 23".into(),
            )),
        }
    }

    pub(super) fn factor(self, b: &Building) -> f64 {
        match self {
            Self::Fraction(k) => k,
            Self::Hour(h) => b.load_class().profile()[usize::from(h)],
        }
    }
}

pub(super) fn attribution() -> Value {
    json!({
        "source":"Open Power System Data. 2020. Data Package Household Data. Version 2020-04-15. Primary data from CoSSMic.",
        "url":"https://data.open-power-system-data.org/household_data/2020-04-15/",
        "license":"https://creativecommons.org/licenses/by/4.0/",
        "sha256":hourly::SHA256,
        "changes":"2016 hourly differences averaged by local clock hour, normalized per meter and per class"
    })
}
