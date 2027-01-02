//! tellegen: differentiable optimal power flow and sensitivities.
//!
//! Solves PowerIO problem instances and stored modules as DC power flow, DC OPF,
//! AC power flow, or the SOCWR conic relaxation. The non-default native `acopf`
//! feature also provides exact polar AC OPF through POUNCE. Dense solver
//! workspaces are private implementation details; portable input and persistence
//! use PowerIO.
//!
//! [`solve_instance`] is the typed DC OPF entry. [`Study`] accepts a stored
//! PowerIO balanced network module for interactive browser work.
//!
//! ```ignore
//! use tellegen::{solve_instance, SolveRequest};
//!
//! let module = tellegen::ir::deserialize_module(&module_json)?;
//! use powerio::IntoTypedModule;
//! let instance_module: powerio::PioModule<powerio::DcOpfInstance> =
//!     module.into_typed()?;
//! let response = solve_instance(instance_module.value(), &SolveRequest::default())?;
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

/// Tellegen engine package version embedded by Cargo.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

pub mod ac_dc;
mod api;
pub use api::load_service;
#[cfg(all(feature = "acopf", feature = "sensitivity"))]
pub mod ac_scenario;
#[cfg(feature = "rms-experimental")]
pub mod case_edit;
mod dc_formula;
pub use dc_formula::{DcFormula, StudyOptions};
mod content_id;
#[cfg(feature = "contingency")]
pub mod contingency;
pub mod dc_grid;
pub mod dist_export;
#[cfg(feature = "distribution-opf")]
pub mod distribution_opf;
#[cfg(feature = "sensitivity")]
pub mod document;
mod emit;
mod error;
pub use error::{EngineError, ErrorCode};
pub mod equipment;
#[cfg(feature = "sensitivity")]
pub mod exploration;
mod formulation;
pub mod geo;
#[cfg(feature = "sensitivity")]
mod history;
pub mod ir;
#[cfg(feature = "mc-opf")]
pub mod mc_opf;
#[cfg(feature = "mc-pf")]
pub mod mc_pf;
#[cfg(feature = "mc-opf")]
pub use mc_opf::{
    calc_mc_opf_zone_table, mc_opf_initial_point_from_pf, solve_mc_ac_opf_instance,
    solve_mc_ac_opf_instance_cancellable, solve_mc_ac_opf_instance_controlled,
    solve_mc_ac_opf_module_json, validate_mc_opf_input_diagnostics, McOpfActiveRank,
    McOpfAmpacityBases, McOpfBranchEnd, McOpfBranchResult, McOpfCoilAxis, McOpfConstraintDual,
    McOpfConstraintId, McOpfDeviceAxis, McOpfDeviceResult, McOpfDiagnostic, McOpfDualReport,
    McOpfEdit, McOpfError, McOpfErrorKind, McOpfFlowQuantity, McOpfKktResiduals,
    McOpfLinearProfile, McOpfLinearSolveDiagnostics, McOpfMarginalStatus, McOpfMarginalValue,
    McOpfOmittedConstraint, McOpfOptions, McOpfOutcome, McOpfOutputDerivative, McOpfOutputUnit,
    McOpfOutputWeight, McOpfParameter, McOpfParameterDerivative, McOpfParameterDirection,
    McOpfParameterKind, McOpfParameterOwner, McOpfParameterUnit, McOpfPortResult,
    McOpfPowerBaseRule, McOpfProfile, McOpfRankDiagnostics, McOpfRankOutcome, McOpfResiduals,
    McOpfResult, McOpfRowOmission, McOpfScaling, McOpfScalingZone, McOpfSensitivities,
    McOpfSensitivityDiagnostics, McOpfSensitivityError, McOpfSensitivityErrorKind,
    McOpfSensitivityOutput, McOpfSession, McOpfSessionOutcome, McOpfSessionResult,
    McOpfShuntResult, McOpfStage, McOpfStart, McOpfStartUsed, McOpfStopped, McOpfTerminalId,
    McOpfTerminalVoltage, McOpfTransformerAxis, McOpfTransformerResult, McOpfViolation,
    McOpfVoltageBaseRule, McOpfVoltagePart, McOpfZone, McOpfZoneTable, MC_OPF_RESULT_EXTENSION,
};
pub mod control;
mod model;
mod network_edit;
pub use control::{
    Accuracy, Flow, PounceValue, SolveControl, SolveEvent, SolverSettings, StopReason,
    POUNCE_OPTION_ALLOWLIST,
};
#[cfg(feature = "acopf")]
mod nlp;
#[cfg(feature = "sensitivity")]
pub mod objective;
#[cfg(feature = "ots")]
pub mod ots;
#[cfg(feature = "sensitivity")]
pub mod plan;
mod problem;
pub mod ratings;
pub mod regulation;
#[cfg(feature = "rms")]
pub mod rms;
/// Schematic layouts for multiconductor graphs.
pub mod schematic;
#[cfg(any(feature = "sensitivity", feature = "mc-opf"))]
mod sens;
pub mod settings;
mod solve;
/// Sparse stress layout for graphs without coordinates.
pub mod stress;
#[cfg(feature = "sensitivity")]
pub mod study;
#[cfg(feature = "sensitivity")]
pub mod study_ops;
#[cfg(all(feature = "sensitivity", not(target_arch = "wasm32")))]
pub mod study_storage;
/// Substation grouping for balanced network diagrams.
pub mod substations;
/// Substation overview layouts for balanced network diagrams.
pub mod tx_schematic;

pub use api::{
    capabilities_json, solve_instance, solve_instance_cancellable, solve_instance_output,
    solve_instance_output_cancellable, solve_module_controlled, solve_module_controlled_json,
    solve_module_json, solve_module_output_json, validate_canonical_identity, AcOpfResiduals,
    AcPfInitialization, AcPfOptions, AcPfQLimit, AcPfQLimitSide, AcPfStartStrategy,
    BranchConstraintResult, BranchFlow, BranchLoading, BranchScalar, BusInjection, BusScalar,
    ConstraintResult, ConstraintTerm, ConstraintTermKind, ControlledRequest, Edits, ElementKey,
    GenDispatch, Iterations, LazyLimits, LimitKind, LimitOptions, LimitRound, LimitViolation,
    LinearConstraint, LoadingBasis, LoadingEnd, ObjectiveKind, OpfObjective, OpfStart, PointStatus,
    PowerFlowStart, PreparedModule, Problem, ProblemCaps, RatingSource, SoftLimits, SolveOutcome,
    SolveOutput, SolveRequest, SolveResponse, SolveStatus, StoppedPoint, StoppedSolve,
    ThermalLimits,
};
#[cfg(feature = "conic")]
pub use api::{solve_ac_instance, solve_ac_instance_output};
#[cfg(feature = "acopf")]
pub use api::{
    solve_ac_opf_instance, solve_ac_opf_instance_cancellable, solve_ac_opf_instance_controlled,
    solve_ac_opf_instance_output, solve_ac_opf_instance_output_cancellable,
    solve_ac_opf_with_settings,
};
#[cfg(feature = "sensitivity")]
pub use api::{
    solve_ac_pf_instance, solve_ac_pf_instance_output, solve_ac_pf_with_settings, SensRequest,
};
pub use emit::solve_dc_opf_instance;
#[cfg(feature = "acopf")]
pub use emit::{solve_ac_opf_instance_to_solution, solve_ac_opf_instance_to_solution_cancellable};
#[cfg(feature = "mc-pf")]
pub use mc_pf::{
    mc_unpowered_islands, parse_bmopf_instance, prepare_mc_energized_network,
    prepare_mc_energized_network_json, prepare_mc_fixed_controls,
    prepare_mc_fixed_controls_energized_network, replay_mc_study_json, set_mc_pf_profile_clock,
    solve_bmopf_json, solve_mc_ac_pf_instance, solve_mc_module_json, solve_mc_study_json,
    validate_bmopf_json, validate_mc_module, validate_mc_module_json, McChannel, McComplex,
    McElementPort, McExcludedEquipment, McExcludedIsland, McLoadBranchState, McLoadModelAssessment,
    McLoadModelChange, McLoadModelStatus, McLoadPowerEdit, McNetworkScope, McPfDetail,
    McPfDetailQuery, McPfOptions, McPfProfile, McPfResult, McPfResultTables, McPfSession,
    McPfSummary, McPowerExtreme, McQuantity, McRecording, McSimulationChunk, McSimulationOptions,
    McSimulationSession, McSimulationStatus, McSimulationStep, McSimulationTotals,
    McSourceReaction, McStepFailure, McStepStatus, McStudySnapshot, McTerminalResult,
    McVoltageExtreme, McVoltageViolation, FIXED_CONTROLS_EXTENSION,
};
#[cfg(feature = "sensitivity")]
pub use plan::{
    plan_capacity, plan_capacity_cancellable, BusWeight, CapacityPlanExecution,
    CapacityPlanIteration, CapacityPlanOutcome, CapacityPlanResultSummary, CapacityPlanSpec,
    GradientEntry, ImplicitObjective, RatingChange,
};
#[cfg(feature = "sensitivity")]
pub use sens::{
    Axis, Bound, ColMeta, CostTerm, ElementId, End, Mode, Operand, Parameter, Power, RowMeta,
    Selector, SensError, SensitivityMatrix, SolveSpec, TapKind, VoltageKind, GB,
};
pub use solve::SolveIteration;
#[cfg(feature = "sensitivity")]
pub use study::{
    apply_network_edits, ExportedCase, NetworkEdit, Preview, PreviewColumn, PreviewValue, Study,
};

pub mod preparation;
