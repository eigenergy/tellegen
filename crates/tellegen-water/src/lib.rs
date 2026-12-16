//! Water network flow formulations over PowerIO water networks.
//!
//! The first formulation is the **content model** of steady hydraulics: with
//! every control fixed, the flows of a water network minimise
//!
//! ```text
//! Σ_links Φ_l(q_l) − Σ_fixed-head nodes H_s · (net outflow of s)
//! s.t. mass balance at every junction,
//! ```
//!
//! where `Φ_l` is the integral of the link's head loss law. Each `Φ_l` is
//! convex (pipe and minor losses are odd and increasing; pump, check valve,
//! and emitter laws hold only for `q ≥ 0`), so the program has one optimum,
//! and the junction heads are the multipliers of the mass balance rows. This
//! is the hydraulic instance of Tellegen's theorem. The power terms
//! `|q|^p` are power cone epigraphs, so Clarabel solves the program to its
//! global optimum.
//!
//! [`solve_water_flow`] builds and solves the program for one
//! [`HydraulicSnapshot`], polishes the conic optimum with Newton steps on the
//! hydraulic equations (the global gradient algorithm, with the conic
//! solve's active set), and checks the answer against the head loss laws
//! independently of either solver.
//!
//! [`solve_water_flow_nlp`] states the same laws as the nonconvex
//! formulations of WaterModels.jl, NC (signed flows, head loss
//! equalities) and NCD (direction-split flows with `q⁺ ⟂ q⁻`), and solves
//! them on POUNCE's MPCC driver. Check valves, pumps, and emitters are
//! complementarity pairs in both, and so are the set points of active
//! pressure reducing, pressure sustaining, flow control, and pressure
//! breaker valves, which the content model refuses. With fixed controls
//! they reach the content model's state; they are also the constraint sets
//! for optimisation problems whose decisions make the program nonconvex.
//!
//! [`optimize_pump_energy`] is the first such problem: minimum pump power
//! at one instant, with pump speeds as continuous decisions under the
//! affinity laws and pressure floors at the junctions.
//! [`optimize_pump_schedule`] extends it over the network's hydraulic time
//! steps, with tank levels carried between periods by EPANET's explicit
//! volume balance and the energy priced per period. Both take pump
//! efficiencies from the network's `[ENERGY]` curves when asked, and the
//! schedule can price energy from `[ENERGY]` and charge for the water each
//! reservoir supplies.
//!
//! [`pump_energy_lower_bound`] and [`pump_schedule_lower_bound`] bound both
//! problems from below with WaterModels.jl's CRD relaxation (direction and
//! status binaries relaxed) priced through Tellegen's theorem, on Clarabel:
//! a global statement beside POUNCE's local optimum, and a certificate of
//! infeasibility when the relaxation has no point.

pub mod api;
mod content;
pub mod control;
pub mod geo;
mod gga;
mod newton;
mod nonconvex;
mod progress;
mod relaxation;
mod residuals;
mod simulation;
// For the benchmark harness (`examples/water_bench.rs`): POUNCE option
// overrides are an experiment, not configuration, so they stay out of the
// documented API.
#[cfg(feature = "pounce")]
#[doc(hidden)]
pub mod tuning;

pub use content::{solve_water_flow, WaterFlowError, WaterFlowOptions, WaterFlowSolution};
pub use control::{
    Flow, Observer, SolveControl, SolveEvent, StopReason, WaterOutcome, WaterStopped,
};
pub use gga::{solve_gga, GgaOptions, GgaSolution, GgaStart};
pub use nonconvex::{
    optimize_pump_energy, optimize_pump_energy_controlled, optimize_pump_energy_with,
    optimize_pump_schedule, optimize_pump_schedule_controlled, optimize_pump_schedule_with,
    solve_water_flow_nlp, solve_water_flow_nlp_controlled, solve_water_flow_nlp_with,
    EfficiencyModel, EnergyPrices, NlpFormulation, PeriodState, PumpEnergyProblem,
    PumpEnergySolution, PumpScheduleProblem, PumpScheduleSolution, PumpSpeedRange, TankTrajectory,
    WaterNlpOptions, WaterNlpSolution, WATER_DENSITY,
};
pub use progress::{Progress, ProgressSink};
pub use relaxation::{pump_energy_lower_bound, pump_schedule_lower_bound, EnergyBound};
pub use residuals::{check_solution, HydraulicResiduals};
pub use simulation::{
    simulate, simulate_controlled, simulate_streamed, simulate_with, InstantMethod, Simulation,
    SimulationEvent, SimulationOptions, SimulationStep, StepSolver,
};

pub use powerio_water::hydraulics::HydraulicSnapshot;

/// The PowerIO water crate this one formulates over, for callers (the wasm
/// adapter) that read networks without a dependency of their own.
pub use powerio_water;
