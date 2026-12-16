//! Restore a case progressively, leaving the model at its last accepted state.

use super::{
    power_flow, AcModel, AcSolution, Adjust, Basis, BusRole, ControlCap, Controls, PfOptions,
    PfStatus, QLimits, Result, Start,
};

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[non_exhaustive]
pub struct StageReport {
    /// Device group enabled at this stage.
    pub stage: String,
    pub status: PfStatus,
    pub iterations: u32,

    pub max_mismatch: f64,

    /// Voltage changes from the original stored state in per unit.
    pub rms_dv: f64,
    pub max_dv: f64,
    pub max_dtheta_deg: f64,

    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unsettled: Vec<ControlCap>,
}

impl StageReport {
    /// A converged solve without a control cap or a stalled retry.
    /// A frozen device outside its band alone does not block this stage.
    pub fn came_up(&self) -> bool {
        self.status == PfStatus::Converged && !self.unsettled.iter().any(|c| c.is_cap())
    }
}

/// Solve the stored point with device moves locked. Then restore the
/// case settings for switched shunts followed by taps and phase shifts.
/// Each report compares with the original voltages, even after a restart.
pub fn staged_power_flow(
    model: &mut AcModel,
    basis: &Basis,
    tolerance: f64,
) -> Result<Vec<StageReport>> {
    let stored = (model.buses.vm0.clone(), model.buses.va0.clone());
    let live: Vec<usize> = (0..model.dc.n)
        .filter(|&k| !matches!(model.buses.role[k], BusRole::Isolated))
        .collect();
    let report = |stage: &str, solution: &AcSolution| {
        let dv: Vec<f64> = live
            .iter()
            .map(|&k| (solution.vm[k] - stored.0[k]).abs())
            .collect();
        let max_dtheta_deg = live
            .iter()
            .map(|&k| {
                let d = (solution.va[k] - stored.1[k]).to_degrees();
                ((d + 180.0).rem_euclid(360.0) - 180.0).abs()
            })
            .fold(0.0, f64::max);
        StageReport {
            stage: stage.to_string(),
            status: solution.status,
            iterations: solution.iterations,
            max_mismatch: solution.max_mismatch,
            rms_dv: (dv.iter().map(|x| x * x).sum::<f64>() / dv.len().max(1) as f64).sqrt(),
            max_dv: dv.iter().copied().fold(0.0, f64::max),
            max_dtheta_deg,
            unsettled: solution.unsettled.clone(),
        }
    };
    let locked = Controls {
        switched_shunts: Adjust::Locked,
        taps: Adjust::Locked,
        phase_shifters: Adjust::Locked,
    };
    let mut options = PfOptions {
        tolerance,
        start: Start::Solved,
        q_limits: QLimits::Immediately,
        controls: locked,
        ..PfOptions::default()
    };
    let mut reports = Vec::new();
    let first = power_flow(model, basis, &options)?;
    let initial = report("stored state", &first);
    let ready = initial.came_up();
    reports.push(initial);
    if !ready {
        return Ok(reports);
    }
    model.start_from(&first)?;
    type Enable = fn(&mut PfOptions);
    let stages: [(&str, Enable); 2] = [
        ("switched shunts", |o| {
            o.controls.switched_shunts = Adjust::Case
        }),
        ("taps", |o| {
            o.controls.taps = Adjust::Case;
            o.controls.phase_shifters = Adjust::Case;
        }),
    ];
    for (stage, enable) in stages {
        enable(&mut options);
        let solution = power_flow(model, basis, &options)?;
        let current = report(stage, &solution);
        let ready = current.came_up();
        reports.push(current);
        if !ready {
            break;
        }
        model.start_from(&solution)?;
    }
    Ok(reports)
}

#[cfg(test)]
mod tests;
