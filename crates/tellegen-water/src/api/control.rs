//! Checked wire options for the existing simulation and optimization calls.

use crate::{Observer, SolveControl};
use serde::{Deserialize, Deserializer};
use std::time::{Duration, Instant};

/// An omitted setting uses the default. A supplied value must have the
/// advertised type, so a malformed limit cannot turn into an unlimited run.
pub(crate) fn supplied<'de, D, T>(value: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    T::deserialize(value).map(Some)
}

/// Optional controls for a complete water run.
#[derive(Default, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(default, deny_unknown_fields)]
pub struct WaterSolveControl {
    /// Positive wall clock budget in seconds.
    #[serde(deserialize_with = "supplied")]
    #[cfg_attr(feature = "schema", schemars(with = "f64"))]
    pub time_limit_s: Option<f64>,
    /// Positive total POUNCE iteration budget.
    #[serde(deserialize_with = "supplied")]
    #[cfg_attr(feature = "schema", schemars(with = "u32"))]
    pub max_iterations: Option<u32>,
    /// Minimum seconds between diagnostic checkpoints. Defaults to two.
    #[serde(deserialize_with = "supplied")]
    #[cfg_attr(feature = "schema", schemars(with = "f64"))]
    pub checkpoint_interval_s: Option<f64>,
}

impl WaterSolveControl {
    pub(crate) fn build(self, observer: Option<Observer>) -> Result<SolveControl, String> {
        let start = Instant::now();
        let mut control = SolveControl::new().started_at(start);
        if let Some(seconds) = self.time_limit_s {
            let deadline = Duration::try_from_secs_f64(seconds)
                .ok()
                .filter(|d| !d.is_zero())
                .and_then(|d| start.checked_add(d))
                .ok_or("time_limit_s must be a positive, representable duration")?;
            control = control.with_deadline(deadline);
        }
        if let Some(limit) = self.max_iterations {
            if limit == 0 || limit > i32::MAX as u32 {
                return Err("max_iterations must be an integer from 1 to 2147483647".into());
            }
            control = control.with_max_iterations(limit as usize);
        }
        let interval = Duration::try_from_secs_f64(self.checkpoint_interval_s.unwrap_or(2.0))
            .map_err(|_| "checkpoint_interval_s must be a nonnegative, representable duration")?;
        if let Some(report) = observer {
            control = control.with_observer(report).with_checkpoints(interval);
        }
        Ok(control)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::control::{controlled, StopReason, WaterOutcome};

    #[test]
    fn preparation_counts_toward_the_reported_elapsed_time() {
        let budget = Duration::from_millis(5);
        let control = WaterSolveControl {
            time_limit_s: Some(budget.as_secs_f64()),
            ..Default::default()
        }
        .build(None)
        .unwrap();
        // The adapter reads the network after setting the deadline.
        std::thread::sleep(budget);
        let outcome = controlled(control, None, "Simulation", false, |_| Ok(())).unwrap();
        let WaterOutcome::Stopped { stopped, .. } = outcome else {
            panic!("expected the preparation to use the time budget");
        };
        assert_eq!(stopped.reason, StopReason::TimeLimit);
        assert!(stopped.elapsed_s >= budget.as_secs_f64());
    }
}
