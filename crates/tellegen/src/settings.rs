//! Calculation settings shared by native, WASM, CLI and HTTP callers.
//! Display preferences and network edits are deliberately separate contracts.
use crate::error::{coded, EngineError, ErrorCode, WithCode};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

pub type Options = Map<String, Value>;

/// A calculation the common settings API resolves and runs. Each variant's
/// JSON name is the wire value every interface accepts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub enum Calculation {
    #[serde(rename = "mc_ac_pf")]
    McAcPf,
    #[serde(rename = "dcopf")]
    DcOpf,
    #[serde(rename = "acpf")]
    AcPf,
    #[serde(rename = "dcpf")]
    DcPf,
    #[serde(rename = "socwr")]
    Socwr,
    #[serde(rename = "acopf")]
    AcOpf,
}

impl Calculation {
    /// Every calculation, in the order [`describe`] lists them.
    const ALL: [Calculation; 6] = [
        Calculation::McAcPf,
        Calculation::DcOpf,
        Calculation::AcPf,
        Calculation::DcPf,
        Calculation::Socwr,
        Calculation::AcOpf,
    ];

    /// The wire name, e.g. `"mc_ac_pf"` or `"dcopf"`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Calculation::McAcPf => "mc_ac_pf",
            Calculation::DcOpf => "dcopf",
            Calculation::AcPf => "acpf",
            Calculation::DcPf => "dcpf",
            Calculation::Socwr => "socwr",
            Calculation::AcOpf => "acopf",
        }
    }

    /// The balanced formulation this calculation runs, if it is one.
    pub(crate) fn problem(self) -> Option<crate::Problem> {
        match self {
            Calculation::McAcPf => None,
            Calculation::DcOpf => Some(crate::Problem::DcOpf),
            Calculation::AcPf => Some(crate::Problem::AcPf),
            Calculation::DcPf => Some(crate::Problem::DcPf),
            Calculation::Socwr => Some(crate::Problem::Socwr),
            Calculation::AcOpf => Some(crate::Problem::Acopf),
        }
    }
}

impl std::fmt::Display for Calculation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl std::str::FromStr for Calculation {
    type Err = String;

    fn from_str(name: &str) -> Result<Self, String> {
        Calculation::ALL
            .into_iter()
            .find(|calculation| calculation.as_str() == name)
            .ok_or_else(|| format!("unknown calculation {name:?}"))
    }
}

impl From<crate::Problem> for Calculation {
    fn from(problem: crate::Problem) -> Self {
        match problem {
            crate::Problem::DcPf => Calculation::DcPf,
            crate::Problem::DcOpf => Calculation::DcOpf,
            crate::Problem::AcPf => Calculation::AcPf,
            crate::Problem::Socwr => Calculation::Socwr,
            crate::Problem::Acopf => Calculation::AcOpf,
        }
    }
}

/// Which calculation to configure, and the option layers over its defaults.
/// Build one with [`SettingsRequest::new`] and the `with_*` methods.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub struct SettingsRequest {
    pub calculation: Calculation,
    /// Case or study defaults, applied over the engine defaults.
    #[serde(default)]
    pub baseline: Options,
    /// The caller's explicit choices, applied last.
    #[serde(default)]
    pub overrides: Options,
}

impl SettingsRequest {
    /// Engine defaults for `calculation`, with no baseline or overrides.
    pub fn new(calculation: Calculation) -> Self {
        Self {
            calculation,
            baseline: Options::new(),
            overrides: Options::new(),
        }
    }

    /// Replace the case or study baseline.
    #[must_use]
    pub fn with_baseline(mut self, baseline: Options) -> Self {
        self.baseline = baseline;
        self
    }

    /// Replace the explicit overrides.
    #[must_use]
    pub fn with_overrides(mut self, overrides: Options) -> Self {
        self.overrides = overrides;
        self
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct ResolvedSettings {
    pub version: u32,
    pub calculation: Calculation,
    pub engine_defaults: Options,
    pub baseline: Options,
    pub overrides: Options,
    pub effective: Options,
}

/// A stateless calculation over one input module. Build one with
/// [`CalculationRequest::new`] and the `with_*` methods.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub struct CalculationRequest {
    pub module_json: String,
    pub settings: SettingsRequest,
    /// Source-less islands are excluded only by this explicit selection.
    #[serde(default)]
    pub energized_only: bool,
    #[serde(default)]
    pub edits: crate::Edits,
}

impl CalculationRequest {
    /// Calculate `module_json` with `settings`, over every island and with no edits.
    pub fn new(module_json: impl Into<String>, settings: SettingsRequest) -> Self {
        Self {
            module_json: module_json.into(),
            settings,
            energized_only: false,
            edits: crate::Edits::default(),
        }
    }

    /// Leave out islands with no source (multiconductor AC power flow only).
    #[must_use]
    pub fn with_energized_only(mut self, energized_only: bool) -> Self {
        self.energized_only = energized_only;
        self
    }

    /// Apply demand and rating edits before solving (balanced calculations only).
    #[must_use]
    pub fn with_edits(mut self, edits: crate::Edits) -> Self {
        self.edits = edits;
        self
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub struct CalculationResult {
    pub settings: ResolvedSettings,
    pub result: Value,
}

fn defaults(calculation: Calculation) -> Result<Options, String> {
    let value = match calculation {
        #[cfg(feature = "mc-pf")]
        Calculation::McAcPf => {
            serde_json::to_value(crate::McPfOptions::default()).map_err(|e| e.to_string())?
        }
        Calculation::DcOpf => {
            serde_json::to_value(crate::LimitOptions::default()).map_err(|e| e.to_string())?
        }
        Calculation::AcPf if cfg!(feature = "sensitivity") => {
            serde_json::to_value(crate::AcPfOptions::default()).map_err(|e| e.to_string())?
        }
        Calculation::DcPf if cfg!(feature = "sensitivity") => json!({}),
        Calculation::Socwr if cfg!(feature = "conic") => json!({}),
        // Described in every build: the browser's AC OPF runs in a separate
        // worker, so the main engine resolves its settings without solving.
        Calculation::AcOpf => json!({
            "opf_start": "case",
            "soft_limits": false,
            "soft_limit_penalty": crate::SoftLimits::DEFAULT_PENALTY,
            "angle_difference": true,
            "thermal": "all",
            "objective": "cost",
            "accuracy": "standard",
            "recovery": true,
            "time_limit_s": null,
        }),
        _ => {
            return Err(format!(
                "calculation {:?} is unavailable in this build",
                calculation.as_str()
            ))
        }
    };
    let mut options = value
        .as_object()
        .cloned()
        .ok_or("settings defaults must be an object")?;
    if calculation == Calculation::AcPf {
        options.insert("start".into(), json!("flat"));
    }
    // A disabled optional algorithm has an explicit value in the common API.
    if calculation == Calculation::DcOpf {
        options.insert("lazy".into(), Value::Null);
    }
    if matches!(calculation, Calculation::DcOpf | Calculation::DcPf) {
        // Null inherits a typed instance; a network keeps the legacy default.
        options.insert("branch_susceptance_formula".into(), Value::Null);
    }
    Ok(options)
}

/// The same resolved physical and numerical settings drive normal, retained,
/// and load-service calculations.
pub(crate) fn apply_balanced_settings(
    req: &mut crate::SolveRequest,
    settings: &ResolvedSettings,
) -> Result<(), EngineError> {
    let effective = &settings.effective;
    if settings.calculation != req.formulation.into() {
        return Err(coded(
            ErrorCode::InvalidRequest,
            "Settings belong to a different calculation",
        ));
    }
    if matches!(
        req.formulation,
        crate::Problem::DcOpf | crate::Problem::DcPf
    ) {
        req.branch_susceptance_formula = dc_formula(effective).code(ErrorCode::InvalidRequest)?;
    }
    if req.formulation == crate::Problem::DcOpf {
        req.limits = Some(dc_limits(effective).code(ErrorCode::InvalidRequest)?);
    }
    if req.formulation == crate::Problem::AcPf {
        req.start =
            serde_json::from_value(effective["start"].clone()).code(ErrorCode::InvalidRequest)?;
    }
    Ok(())
}

pub(crate) fn ac_options(options: &Options) -> Result<crate::AcPfOptions, String> {
    let mut values = options.clone();
    values.remove("start");
    let options: crate::AcPfOptions =
        serde_json::from_value(Value::Object(values)).map_err(|e| e.to_string())?;
    options.validate()?;
    Ok(options)
}

pub(crate) fn dc_formula(options: &Options) -> Result<Option<crate::DcFormula>, String> {
    serde_json::from_value(
        options
            .get("branch_susceptance_formula")
            .cloned()
            .unwrap_or(Value::Null),
    )
    .map_err(|e| e.to_string())
}

pub(crate) fn dc_limits(options: &Options) -> Result<crate::LimitOptions, String> {
    let mut limits = options.clone();
    limits.remove("branch_susceptance_formula");
    serde_json::from_value(Value::Object(limits)).map_err(|e| e.to_string())
}

/// The starts the AC OPF settings offer (an earlier solution goes in a
/// request, not in settings).
const OPF_STARTS: [&str; 4] = ["case", "flat", "power_flow", "dc_opf"];

/// The objectives the AC OPF settings offer.
const OPF_OBJECTIVES: [&str; 3] = ["cost", "losses", "feasibility"];
/// The accuracy levels the AC OPF settings offer.
const ACCURACIES: [&str; 2] = ["standard", "tight"];

/// The AC OPF request fields that resolved settings stand for. A setting at
/// its default leaves its request field out, so a request reads the same to
/// an engine that predates the setting.
#[derive(Clone, Debug, Default)]
pub(crate) struct AcOpfSettings {
    pub(crate) start: Option<crate::OpfStart>,
    pub(crate) soft: Option<crate::SoftLimits>,
    pub(crate) limits: Option<crate::LimitOptions>,
    pub(crate) objective: Option<crate::OpfObjective>,
    pub(crate) accuracy: Option<crate::Accuracy>,
    pub(crate) recovery: Option<bool>,
    pub(crate) time_limit_s: Option<f64>,
}

impl AcOpfSettings {
    /// Write these settings into `req`, over its own `solver` settings.
    pub(crate) fn apply(self, req: &mut crate::ControlledRequest) {
        req.opf_start = self.start;
        req.soft_limits = self.soft;
        req.request.limits = self.limits;
        req.objective = self.objective;
        if self.accuracy.is_some() || self.recovery.is_some() || self.time_limit_s.is_some() {
            let solver = req.solver.get_or_insert_with(Default::default);
            solver.accuracy = self.accuracy.or(solver.accuracy);
            solver.recovery = self.recovery.or(solver.recovery);
            if let Some(limit) = self.time_limit_s {
                // A host can impose a shorter deadline on the request.
                solver.time_limit_s = Some(solver.time_limit_s.map_or(limit, |s| s.min(limit)));
            }
        }
    }

    /// The same fields in a JSON request.
    #[cfg(test)]
    fn write_json(&self, req: &mut Value) -> Result<(), String> {
        if let Some(start) = &self.start {
            req["opf_start"] = to_json(start)?;
        }
        if let Some(soft) = &self.soft {
            req["soft_limits"] = to_json(soft)?;
        }
        if let Some(limits) = &self.limits {
            req["limits"] = to_json(limits)?;
        }
        if let Some(objective) = &self.objective {
            req["objective"] = to_json(objective)?;
        }
        let solver = crate::SolverSettings {
            accuracy: self.accuracy,
            recovery: self.recovery,
            time_limit_s: self.time_limit_s,
            ..Default::default()
        };
        if !solver.is_default() {
            req["solver"] = to_json(&solver)?;
        }
        Ok(())
    }
}

#[cfg(test)]
fn to_json(value: &impl Serialize) -> Result<Value, String> {
    serde_json::to_value(value).map_err(|e| e.to_string())
}

/// Read one of `choices` at `key`; `None` when absent or null.
fn choice<'a>(
    options: &'a Options,
    key: &str,
    choices: &[&str],
) -> Result<Option<&'a str>, String> {
    match options.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(name)) if choices.contains(&name.as_str()) => Ok(Some(name)),
        Some(other) => Err(format!(
            "acopf.{key} must be one of {}, not {other}",
            choices.join(", ")
        )),
    }
}

/// Read a boolean at `key`; `default` when absent or null.
fn flag(options: &Options, key: &str, default: bool) -> Result<bool, String> {
    match options.get(key) {
        None | Some(Value::Null) => Ok(default),
        Some(Value::Bool(value)) => Ok(*value),
        Some(other) => Err(format!("acopf.{key} must be true or false, not {other}")),
    }
}

/// The AC OPF request fields that resolved settings stand for.
pub(crate) fn acopf_options(options: &Options) -> Result<AcOpfSettings, String> {
    let start = choice(options, "opf_start", &OPF_STARTS)?
        .map(|name| serde_json::from_value(json!({ "from": name })).map_err(|e| e.to_string()))
        .transpose()?;
    let soft = flag(options, "soft_limits", false)?;
    let penalty = match options.get("soft_limit_penalty") {
        None => None,
        Some(value) => match value.as_f64() {
            Some(p) if p.is_finite() && p > 0.0 => Some(p),
            _ => {
                return Err(format!(
                    "acopf.soft_limit_penalty must be a positive number, not {value}"
                ))
            }
        },
    };
    let limits = crate::LimitOptions {
        angle_difference: flag(options, "angle_difference", true)?,
        thermal: match options.get("thermal") {
            None | Some(Value::Null) => crate::ThermalLimits::All,
            Some(value) => {
                serde_json::from_value(value.clone()).map_err(|e| format!("acopf.thermal: {e}"))?
            }
        },
        lazy: None,
    };
    let objective = match choice(options, "objective", &OPF_OBJECTIVES)? {
        None | Some("cost") => None,
        Some(name) => Some(serde_json::from_value(json!(name)).map_err(|e| e.to_string())?),
    };
    let accuracy = match choice(options, "accuracy", &ACCURACIES)? {
        None | Some("standard") => None,
        Some(name) => Some(serde_json::from_value(json!(name)).map_err(|e| e.to_string())?),
    };
    let recovery = (!flag(options, "recovery", true)?).then_some(false);
    let time_limit_s = match options.get("time_limit_s") {
        None | Some(Value::Null) => None,
        Some(v) => {
            let seconds = v
                .as_f64()
                .filter(|s| *s >= 1e-9 && std::time::Duration::try_from_secs_f64(*s).is_ok())
                .ok_or("acopf.time_limit_s must be a duration of at least one nanosecond")?;
            Some(seconds)
        }
    };
    Ok(AcOpfSettings {
        start: start.filter(|start| !matches!(start, crate::OpfStart::Case {})),
        soft: soft.then(|| crate::SoftLimits {
            penalty,
            ..crate::SoftLimits::default()
        }),
        limits: (limits != crate::LimitOptions::default()).then_some(limits),
        objective,
        accuracy,
        recovery,
        time_limit_s,
    })
}

/// Resolve defaults, case/study baseline, then explicit overrides. Each layer
/// must itself be valid, so a later override cannot conceal corrupt saved data.
pub fn resolve(request: &SettingsRequest) -> Result<ResolvedSettings, String> {
    let engine_defaults = defaults(request.calculation)?;
    let merge = |base: &Options, layer: &Options| -> Result<Options, String> {
        let mut value = base.clone();
        for (key, item) in layer {
            if !engine_defaults.contains_key(key) {
                return Err(format!("unsupported setting {}.{key}", request.calculation));
            }
            value.insert(key.clone(), item.clone());
        }
        validate(request.calculation, &value)?;
        // Materialize nested defaults too, e.g. a partial lazy-enforcement object.
        if request.calculation == Calculation::DcOpf {
            let formula = value["branch_susceptance_formula"].clone();
            let typed = dc_limits(&value)?;
            let mut normalized = serde_json::to_value(typed)
                .map_err(|e| e.to_string())?
                .as_object()
                .cloned()
                .ok_or("invalid limit options")?;
            normalized.entry("lazy").or_insert(Value::Null);
            normalized.insert("branch_susceptance_formula".into(), formula);
            Ok(normalized)
        } else {
            Ok(value)
        }
    };
    let baseline = merge(&engine_defaults, &request.baseline)?;
    let effective = merge(&baseline, &request.overrides)?;
    Ok(ResolvedSettings {
        version: 1,
        calculation: request.calculation,
        engine_defaults,
        baseline,
        overrides: request.overrides.clone(),
        effective,
    })
}

fn validate(calculation: Calculation, options: &Options) -> Result<(), String> {
    if matches!(calculation, Calculation::DcOpf | Calculation::DcPf) {
        dc_formula(options)?;
    }
    #[cfg(feature = "mc-pf")]
    let value = Value::Object(options.clone());
    match calculation {
        #[cfg(feature = "mc-pf")]
        Calculation::McAcPf => {
            let options: crate::McPfOptions =
                serde_json::from_value(value).map_err(|e| e.to_string())?;
            if options.max_iterations > u32::MAX as usize {
                return Err("max_iterations exceeds portable integer range".into());
            }
            crate::mc_pf::validate_options(&options)
        }
        Calculation::DcOpf => {
            let options = dc_limits(options)?;
            if let Some(lazy) = options.lazy {
                if lazy.max_rounds == 0
                    || lazy.max_rounds > u32::MAX as usize
                    || !lazy.near_binding.is_finite()
                    || lazy.near_binding <= 0.0
                    || lazy.near_binding > 1.0
                {
                    return Err(
                        "lazy limits require max_rounds >= 1 and 0 < near_binding <= 1".into(),
                    );
                }
            }
            Ok(())
        }
        Calculation::AcPf => {
            serde_json::from_value::<crate::PowerFlowStart>(options["start"].clone())
                .map_err(|e| e.to_string())?;
            ac_options(options).map(|_| ())
        }
        Calculation::AcOpf => acopf_options(options).map(|_| ()),
        _ => Ok(()),
    }
}

/// How a saved Study module records the settings it was given.
#[cfg(feature = "sensitivity")]
pub(crate) mod record {
    use super::{defaults, Calculation, Options, SettingsRequest};
    use serde::Deserialize;
    use serde_json::{json, Value};

    /// PowerIO module extension in which a saved Study records its calculation settings.
    pub(crate) const EXTENSION: &str = "tellegen.calculation_settings";
    /// The record format this engine writes and reads.
    const VERSION: u32 = 1;

    /// Diagnostic code for a saved settings record, or part of one, that a Study
    /// could not apply.
    pub(crate) const SETTINGS_IGNORED: &str = "settings_ignored";

    /// The record a saved module carries: the calculation and only the options that
    /// differ from this engine's defaults. An engine that later adds an option or
    /// changes a default applies its own value to everything the user never chose.
    pub(crate) fn write(calculation: Calculation, effective: &Options) -> Result<Value, String> {
        let defaults = defaults(calculation)?;
        let overrides: Options = effective
            .iter()
            .filter(|(key, value)| !defaults.get(*key).is_some_and(|d| same_value(d, value)))
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect();
        Ok(json!({"version": VERSION, "calculation": calculation, "overrides": overrides}))
    }

    /// JSON equality that treats `1` and `1.0` as the same number.
    fn same_value(a: &Value, b: &Value) -> bool {
        match (a, b) {
            (Value::Number(x), Value::Number(y)) => x.as_f64() == y.as_f64(),
            _ => a == b,
        }
    }

    /// A saved settings record, read for this engine.
    pub(crate) struct Recorded {
        /// The recorded calculation and the overrides this engine knows. None when
        /// the record as a whole could not be read.
        pub settings: Option<SettingsRequest>,
        /// What was dropped and why, one sentence each.
        pub notes: Vec<String>,
    }

    /// Read a module's settings record. A record written by another engine version
    /// is not an error: option keys this engine does not know are dropped, and a
    /// record it cannot read at all is ignored, each with a note. Known options keep
    /// their full validation in [`resolve`](super::resolve).
    pub(crate) fn read(record: &Value) -> Recorded {
        #[derive(Deserialize)]
        struct Record {
            version: u32,
            calculation: Calculation,
            #[serde(default)]
            overrides: Options,
        }
        let unreadable = |reason: String| Recorded {
            settings: None,
            notes: vec![format!(
                "saved calculation settings were not applied ({reason}); engine defaults are in use"
            )],
        };
        let record = match Record::deserialize(record) {
            Ok(record) => record,
            Err(e) => return unreadable(e.to_string()),
        };
        if record.version != VERSION {
            return unreadable(format!(
                "record version {} is not readable by this engine",
                record.version
            ));
        }
        let known = defaults(record.calculation).unwrap_or_default();
        let mut notes = Vec::new();
        let mut overrides = Options::new();
        for (key, value) in record.overrides {
            if known.contains_key(&key) {
                overrides.insert(key, value);
            } else {
                notes.push(format!(
                    "saved setting {}.{key} is not supported by this engine and was ignored",
                    record.calculation
                ));
            }
        }
        Recorded {
            settings: Some(SettingsRequest::new(record.calculation).with_overrides(overrides)),
            notes,
        }
    }
}

/// JSON descriptors carry the same keys/defaults as the typed solver options.
/// Settings shown by a running engine build.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct SettingsCatalog {
    pub version: u32,
    pub calculations: Vec<CalculationDescriptor>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct CalculationDescriptor {
    pub calculation: Calculation,
    pub available: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub defaults: Option<Options>,
    pub fields: Vec<SettingDescriptor>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct SettingDescriptor {
    pub key: String,
    pub label: String,
    pub description: String,
    pub unit: String,
    pub group: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub default: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub choices: Option<Vec<Option<String>>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub minimum: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub maximum: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exclusive_minimum: Option<u32>,
}

/// Availability describes this binary, not another host's build features.
pub fn describe() -> Value {
    serde_json::to_value(describe_catalog()).expect("settings catalog is JSON")
}

pub fn describe_catalog() -> SettingsCatalog {
    let calculations = Calculation::ALL
        .into_iter()
        .map(|name| match defaults(name) {
            Ok(options) => {
                let fields = options
                    .iter()
                    .map(|(key, default)| {
                        let (label, unit, description, group) = field(name, key);
                        let kind = if default.is_boolean() {
                            "boolean"
                        } else if default.is_number() {
                            "number"
                        } else if default.is_string() {
                            "enum"
                        } else {
                            "json"
                        };
                        let mut value = SettingDescriptor {
                            key: key.clone(),
                            label: label.into(),
                            unit: unit.into(),
                            description: description.into(),
                            group: group.into(),
                            kind: kind.into(),
                            default: default.clone(),
                            choices: None,
                            minimum: None,
                            maximum: None,
                            exclusive_minimum: None,
                        };
                        if key == "branch_susceptance_formula" {
                            value.kind = "enum".into();
                            value.choices = Some(vec![
                                None,
                                Some("series_susceptance".into()),
                                Some("tap_adjusted_reactance".into()),
                                Some("reactance_only".into()),
                                Some("tap_adjusted_series_susceptance".into()),
                                Some("series_susceptance_no_phase_shift".into()),
                            ]);
                        }
                        if key == "start" {
                            value.choices = Some(vec![Some("flat".into()), Some("case".into())]);
                        }
                        if key == "opf_start" {
                            value.choices =
                                Some(OPF_STARTS.iter().map(|s| Some((*s).to_owned())).collect());
                        }
                        if key == "objective" {
                            value.choices = Some(
                                OPF_OBJECTIVES
                                    .iter()
                                    .map(|s| Some((*s).to_owned()))
                                    .collect(),
                            );
                        }
                        if key == "accuracy" {
                            value.choices =
                                Some(ACCURACIES.iter().map(|s| Some((*s).to_owned())).collect());
                        }
                        if key == "time_limit_s" {
                            value.kind = "number".into();
                        }
                        if key == "soft_limit_penalty" || key == "time_limit_s" {
                            value.exclusive_minimum = Some(0);
                        }
                        if key == "thermal" {
                            value.kind = "json".into();
                        }
                        if matches!(key.as_str(), "max_iterations" | "max_q_rounds" | "restarts") {
                            value.kind = "integer".into();
                            value.minimum = Some(u32::from(key != "restarts"));
                            value.maximum = Some(u32::MAX);
                        }
                        if matches!(
                            key.as_str(),
                            "tolerance"
                                | "zero_voltage_tolerance"
                                | "absolute_kcl_tolerance"
                                | "v_low_pu"
                                | "v_min_pu"
                                | "v_max_pu"
                                | "damping"
                        ) {
                            value.exclusive_minimum = Some(0);
                        }
                        if matches!(key.as_str(), "relative_kcl_tolerance" | "q_limit_tolerance") {
                            value.minimum = Some(0);
                        }
                        if key == "damping" {
                            value.maximum = Some(1);
                        }
                        value
                    })
                    .collect();
                // AC OPF's settings are described everywhere; it solves only
                // where the build (or a separate worker) carries POUNCE.
                let solvable = name != Calculation::AcOpf || cfg!(feature = "acopf");
                CalculationDescriptor {
                    calculation: name,
                    available: solvable,
                    defaults: Some(options),
                    fields,
                    reason: (!solvable).then(|| {
                        "AC OPF solves in its separate worker; this build describes its settings"
                            .to_owned()
                    }),
                }
            }
            Err(reason) => CalculationDescriptor {
                calculation: name,
                available: false,
                reason: Some(reason),
                fields: vec![],
                defaults: None,
            },
        })
        .collect();
    SettingsCatalog {
        version: 1,
        calculations,
    }
}

fn field(calculation: Calculation, key: &str) -> (&str, &str, &str, &str) {
    match key {
        "tolerance" if calculation == Calculation::AcPf => ("Power mismatch tolerance", "pu", "Stop when the largest active or reactive mismatch is below this value.", "numerical"),
        "max_iterations" if calculation == Calculation::AcPf => ("Newton steps per round", "", "Maximum steps for each reactive limit round of each start.", "numerical"),
        "restarts" => ("Perturbed starts", "", "Maximum extra starts after the requested start and any flat fallback.", "numerical"),
        "fallback_to_flat" => ("Allow flat fallback", "", "Try flat voltages when a stored start fails.", "numerical"),
        "enforce_q_limits" => ("Enforce reactive limits", "", "Release PV voltage control when total reactive output reaches a bus limit.", "model"),
        "max_q_rounds" => ("Reactive limit rounds", "", "Maximum rounds per start, including the initial solve.", "numerical"),
        "q_limit_tolerance" => ("Reactive limit tolerance", "pu", "Ignore reactive limit violations up to this amount.", "numerical"),
        "tolerance" => ("Voltage-change tolerance", "V", "Positive maximum complex-voltage change; KCL must also pass.", "numerical"),
        "max_iterations" => ("Maximum iterations", "", "Positive integer fixed-point iteration limit.", "numerical"),
        "damping" => ("Damping", "", "Voltage-update factor in (0, 1].", "numerical"),
        "zero_voltage_tolerance" => ("Zero-voltage guard", "V", "Positive guard for load-current evaluation, not a convergence tolerance.", "numerical"),
        "absolute_kcl_tolerance" => ("Absolute KCL tolerance", "A", "Positive absolute current-mismatch floor.", "numerical"),
        "relative_kcl_tolerance" => ("Relative KCL tolerance", "", "Nonnegative allowance scaled by incident/load-current magnitude.", "numerical"),
        "voltage_envelope" => ("Use load-model envelope", "", "Changes load equations outside the normal band; results retain model qualification.", "model"),
        "v_low_pu" => ("Vlow", "pu", "Nominal-impedance breakpoint; 0 < Vlow < Vmin < Vmax, even with envelope disabled.", "model"),
        "v_min_pu" => ("Vmin", "pu", "Lower edge of original load-law band; not an engineering voltage limit.", "model"),
        "v_max_pu" => ("Vmax", "pu", "Upper edge of original load-law band; not an engineering voltage limit.", "model"),
        "branch_susceptance_formula" => ("DC convention", "", "null inherits the typed instance or legacy network default; an explicit convention must match a typed instance.", "model"),
        "angle_difference" => ("Enforce angle-difference limits", "", "Changes the constraints included in the OPF.", "model"),
        "thermal" => ("Thermal limits", "", "all, rated, or an object with branches containing element keys; {\"branches\": []} enforces none.", "model"),
        "objective" => ("Objective", "", "cost (the case's generation cost), losses (the network's active losses in MW) or feasibility (any point within the limits). Losses and feasibility solves carry no prices.", "model"),
        "accuracy" => ("Accuracy", "", "standard balances every bus to 1e-6 pu (0.0001 MW and Mvar at a 100 MVA base); tight to 1e-8 pu (0.000001 MW and Mvar), at the cost of a few more iterations.", "numerical"),
        "time_limit_s" => ("Time limit", "s", "Wall time for one AC OPF solve including recovery attempts. The default has no deadline.", "numerical"),
        "recovery" => ("Keep trying if the first solve fails", "", "Re-solve along up to four other trajectories when the base solve fails; off, a failed base solve is the answer.", "numerical"),
        "lazy" => ("Lazy thermal enforcement", "", "null disables; otherwise {max_rounds:20, near_binding:0.98}. Solves verify omitted limits.", "numerical"),
        "start" => ("Initial voltages", "", "Start with flat voltages or the stored case voltages.", "numerical"),
        "opf_start" => ("Starting point", "", "case (stored voltages and dispatch), flat, power_flow (an AC power flow first) or dc_opf (a DC OPF dispatch first).", "numerical"),
        "soft_limits" => ("Allow limit violations at a cost", "", "Thermal ratings, voltage bands and angle limits may be exceeded at the penalty below; the result lists each violation.", "model"),
        "soft_limit_penalty" => ("Violation penalty", "per pu", "Objective cost of one per unit of violation: a system base of MVA over a rating, 1 pu outside a voltage band, or one radian.", "model"),
        _ => (key, "", "", "numerical"),
    }
}

/// Stateless calculation. Settings are never written into shared hosted cases.
///
/// For a balanced OPF the `result` is a [`SolveOutput`](crate::SolveOutput):
/// the solve response fields plus `objective_kind`.
pub fn calculate(
    request: &CalculationRequest,
    cancel: Option<Arc<AtomicBool>>,
) -> Result<CalculationResult, String> {
    calculate_coded(request, cancel).map_err(String::from)
}

/// As [`calculate`], with an [`EngineError`] that carries a stable code beside
/// the same message.
pub fn calculate_coded(
    request: &CalculationRequest,
    cancel: Option<Arc<AtomicBool>>,
) -> Result<CalculationResult, EngineError> {
    let check = || {
        if cancel.as_ref().is_some_and(|c| c.load(Ordering::Relaxed)) {
            Err(coded(ErrorCode::Cancelled, "calculation cancelled"))
        } else {
            Ok(())
        }
    };
    check()?;
    let settings = resolve(&request.settings).code(ErrorCode::InvalidRequest)?;
    let result = if settings.calculation == Calculation::McAcPf {
        #[cfg(feature = "mc-pf")]
        {
            if !request.edits.deltas.is_empty() || !request.edits.rates.is_empty() {
                return Err(coded(
                    ErrorCode::Unsupported,
                    "multiconductor edits belong in the input module",
                ));
            }
            crate::validate_mc_module_json(&request.module_json).code(ErrorCode::InvalidInput)?;
            let input = if request.energized_only {
                {
                    let module = crate::ir::deserialize_module(&request.module_json)
                        .code(ErrorCode::InvalidInput)?;
                    let (selected, _) = crate::prepare_mc_energized_network(&module)
                        .code(ErrorCode::InvalidInput)?;
                    crate::ir::serialize_module(&selected).code(ErrorCode::Internal)?
                }
            } else {
                request.module_json.clone()
            };
            let options = serde_json::from_value(Value::Object(settings.effective.clone()))
                .code(ErrorCode::InvalidRequest)?;
            // The multiconductor solve reports failures as messages. Its own
            // phrases name a cancelled or unconverged run; anything else is
            // the solve refusing the input.
            crate::mc_pf::input::solve_mc_module_json_cancellable(&input, &options, cancel.clone())
                .map_err(|message| {
                    let code = ErrorCode::from_message(&message).unwrap_or(ErrorCode::InvalidInput);
                    coded(code, message)
                })?
        }
        #[cfg(not(feature = "mc-pf"))]
        {
            return Err(coded(
                ErrorCode::Unsupported,
                "mc_ac_pf is unavailable in this build",
            ));
        }
    } else {
        if request.energized_only {
            return Err(coded(
                ErrorCode::Unsupported,
                "energized_only is supported only by mc_ac_pf",
            ));
        }
        let mut req = crate::SolveRequest {
            formulation: settings.calculation.problem().ok_or_else(|| {
                coded(
                    ErrorCode::Unsupported,
                    "Balanced network calculation required",
                )
            })?,
            edits: request.edits.clone(),
            ..Default::default()
        };
        apply_balanced_settings(&mut req, &settings)?;
        let mut req = crate::ControlledRequest::from(req);
        if settings.calculation == Calculation::AcOpf {
            acopf_options(&settings.effective)
                .code(ErrorCode::InvalidRequest)?
                .apply(&mut req);
        } else if settings.calculation == Calculation::AcPf {
            req.ac_options = Some(ac_options(&settings.effective).code(ErrorCode::InvalidRequest)?);
        }
        crate::api::solve_module_output_json_cancellable(
            &request.module_json,
            &serde_json::to_string(&req).code(ErrorCode::Internal)?,
            cancel.clone(),
        )?
    };
    check()?;
    Ok(CalculationResult {
        settings,
        result: serde_json::from_str(&result).code(ErrorCode::Internal)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calculation_wire_names_are_unchanged() {
        let names = ["mc_ac_pf", "dcopf", "acpf", "dcpf", "socwr", "acopf"];
        assert_eq!(Calculation::ALL.len(), names.len());
        for (calculation, name) in Calculation::ALL.into_iter().zip(names) {
            assert_eq!(calculation.as_str(), name);
            assert_eq!(calculation.to_string(), name);
            assert_eq!(name.parse::<Calculation>().unwrap(), calculation);
            assert_eq!(serde_json::to_value(calculation).unwrap(), json!(name));
            assert_eq!(
                serde_json::from_value::<Calculation>(json!(name)).unwrap(),
                calculation
            );
        }
        assert!("DCOPF".parse::<Calculation>().is_err());
        assert!(serde_json::from_value::<SettingsRequest>(json!({"calculation":"opf"})).is_err());
        // Requests still refuse fields they do not define.
        assert!(serde_json::from_value::<SettingsRequest>(
            json!({"calculation":"dcopf","overides":{}})
        )
        .is_err());
        assert!(serde_json::from_value::<CalculationRequest>(
            json!({"module_json":"{}","settings":{"calculation":"dcopf"},"extra":1})
        )
        .is_err());
    }

    #[test]
    fn acopf_settings_are_described_and_map_onto_the_request() {
        let catalog = describe_catalog();
        let acopf = catalog
            .calculations
            .iter()
            .find(|c| c.calculation == Calculation::AcOpf)
            .expect("AC OPF is described in every build");
        let field = |key: &str| {
            acopf
                .fields
                .iter()
                .find(|f| f.key == key)
                .unwrap_or_else(|| panic!("{key} described"))
        };
        assert_eq!(
            field("objective").choices,
            Some(vec![
                Some("cost".into()),
                Some("losses".into()),
                Some("feasibility".into())
            ])
        );
        assert_eq!(
            field("accuracy").choices,
            Some(vec![Some("standard".into()), Some("tight".into())])
        );
        assert_eq!(field("time_limit_s").kind, "number");
        assert_eq!(field("time_limit_s").unit, "s");
        assert_eq!(field("time_limit_s").exclusive_minimum, Some(0));
        assert!(field("time_limit_s").default.is_null());
        assert_eq!(field("recovery").kind, "boolean");
        assert_eq!(field("angle_difference").kind, "boolean");
        assert_eq!(field("thermal").kind, "json");

        // The defaults ask for nothing, so a request reads as before.
        let defaults = resolve(&SettingsRequest::new(Calculation::AcOpf)).unwrap();
        let mapped = acopf_options(&defaults.effective).unwrap();
        assert!(mapped.start.is_none() && mapped.soft.is_none());
        assert!(mapped.limits.is_none() && mapped.objective.is_none());
        assert!(mapped.accuracy.is_none() && mapped.recovery.is_none());
        let mut req = crate::ControlledRequest::default();
        mapped.apply(&mut req);
        assert!(req.solver.is_none());

        let overrides: Options = serde_json::from_value(json!({
            "thermal": {"branches": []},
            "angle_difference": false,
            "objective": "losses",
            "accuracy": "tight",
            "recovery": false,
        }))
        .unwrap();
        let resolved =
            resolve(&SettingsRequest::new(Calculation::AcOpf).with_overrides(overrides)).unwrap();
        let mapped = acopf_options(&resolved.effective).unwrap();
        let mut json_request = json!({"formulation": "acopf"});
        mapped.write_json(&mut json_request).unwrap();
        assert_eq!(
            json_request,
            json!({
                "formulation": "acopf",
                "limits": {"angle_difference": false, "thermal": {"branches": []}},
                "objective": "losses",
                "solver": {"accuracy": "tight", "recovery": false},
            })
        );
        let mut req = crate::ControlledRequest {
            solver: Some(crate::SolverSettings {
                print_level: Some(5),
                ..Default::default()
            }),
            ..Default::default()
        };
        mapped.apply(&mut req);
        let solver = req.solver.expect("solver settings");
        assert_eq!(
            solver.print_level,
            Some(5),
            "the request's own settings stay"
        );
        assert_eq!(solver.accuracy, Some(crate::Accuracy::Tight));
        assert_eq!(solver.recovery, Some(false));
        assert_eq!(req.objective, Some(crate::OpfObjective::Losses));

        for (key, value) in [
            ("time_limit_s", json!("30")),
            ("time_limit_s", json!(0)),
            ("time_limit_s", json!(-0.1)),
            ("time_limit_s", json!(1e-10)),
            ("time_limit_s", json!(1e60)),
            ("objective", json!("profit")),
            ("accuracy", json!("loose")),
            ("recovery", json!("yes")),
            ("thermal", json!("some")),
        ] {
            let overrides: Options = [(key.to_owned(), value)].into_iter().collect();
            assert!(
                resolve(&SettingsRequest::new(Calculation::AcOpf).with_overrides(overrides))
                    .is_err(),
                "{key}"
            );
        }
    }

    #[test]
    fn builders_match_the_wire_form() {
        let options: Options = serde_json::from_value(json!({"thermal":"rated"})).unwrap();
        let built = CalculationRequest::new(
            "{}",
            SettingsRequest::new(Calculation::DcOpf)
                .with_baseline(options.clone())
                .with_overrides(options),
        )
        .with_energized_only(true)
        .with_edits(serde_json::from_value(json!({"deltas":{"2":1.5}})).unwrap());
        let parsed: CalculationRequest = serde_json::from_value(json!({
            "module_json": "{}",
            "settings": {"calculation":"dcopf","baseline":{"thermal":"rated"},"overrides":{"thermal":"rated"}},
            "energized_only": true,
            "edits": {"deltas":{"2":1.5}}
        }))
        .unwrap();
        assert_eq!(
            serde_json::to_value(&built).unwrap(),
            serde_json::to_value(&parsed).unwrap()
        );
        let plain = CalculationRequest::new("{}", SettingsRequest::new(Calculation::AcPf));
        assert!(!plain.energized_only);
        assert!(plain.settings.baseline.is_empty() && plain.settings.overrides.is_empty());
    }

    #[cfg(feature = "sensitivity")]
    #[test]
    fn saved_records_keep_only_overrides_and_read_leniently() {
        let effective = resolve(
            &SettingsRequest::new(Calculation::DcOpf)
                .with_overrides(serde_json::from_value(json!({"thermal":"rated"})).unwrap()),
        )
        .unwrap()
        .effective;
        let written = record::write(Calculation::DcOpf, &effective).unwrap();
        assert_eq!(
            written,
            json!({"version":1,"calculation":"dcopf","overrides":{"thermal":"rated"}})
        );
        // Settings equal to the defaults record no overrides.
        let defaults = resolve(&SettingsRequest::new(Calculation::AcPf))
            .unwrap()
            .effective;
        assert_eq!(
            record::write(Calculation::AcPf, &defaults).unwrap()["overrides"],
            json!({})
        );
        // An integer that equals a float default is not an override either.
        #[cfg(feature = "mc-pf")]
        {
            let mut options = resolve(&SettingsRequest::new(Calculation::McAcPf))
                .unwrap()
                .effective;
            assert_eq!(options["damping"], json!(1.0));
            options.insert("damping".into(), json!(1));
            options.insert("max_iterations".into(), json!(150));
            assert_eq!(
                record::write(Calculation::McAcPf, &options).unwrap()["overrides"],
                json!({"max_iterations":150})
            );
        }

        let read = record::read(&json!({
            "version": 1,
            "calculation": "dcopf",
            "overrides": {"thermal": "rated", "future_option": true},
            "future_field": 1
        }));
        let settings = read.settings.unwrap();
        assert_eq!(settings.calculation, Calculation::DcOpf);
        assert_eq!(
            Value::Object(settings.overrides),
            json!({"thermal":"rated"})
        );
        assert_eq!(read.notes.len(), 1);
        assert!(
            read.notes[0].contains("dcopf.future_option"),
            "{:?}",
            read.notes
        );

        for unreadable in [
            json!({"version": 2, "calculation": "dcopf", "overrides": {}}),
            json!({"calculation": "dcopf", "effective": {}}),
            json!({"version": 1, "calculation": "future_calculation"}),
            json!("dcopf"),
        ] {
            let read = record::read(&unreadable);
            assert!(read.settings.is_none(), "{unreadable}");
            assert_eq!(read.notes.len(), 1, "{unreadable}");
        }
    }

    #[test]
    fn precedence_unknown_fields_and_cross_field_validation() {
        let mut request = SettingsRequest::new(Calculation::DcOpf)
            .with_baseline(serde_json::from_value(json!({"angle_difference":false})).unwrap())
            .with_overrides(serde_json::from_value(json!({"thermal":"rated"})).unwrap());
        let resolved = resolve(&request).unwrap();
        assert_eq!(resolved.effective["angle_difference"], false);
        assert_eq!(resolved.effective["thermal"], "rated");
        assert_eq!(resolved.engine_defaults["thermal"], "all");
        request.overrides.insert("typo".into(), json!(1));
        assert!(resolve(&request)
            .unwrap_err()
            .contains("unsupported setting"));
        request.overrides = serde_json::from_value(json!({"lazy":{"near_binding":2}})).unwrap();
        assert!(resolve(&request).is_err());
    }
    #[cfg(feature = "mc-pf")]
    #[test]
    fn mc_uses_typed_defaults_and_rejects_invalid_baselines() {
        let request: SettingsRequest =
            serde_json::from_value(json!({"calculation":"mc_ac_pf"})).unwrap();
        assert_eq!(
            Value::Object(resolve(&request).unwrap().effective),
            serde_json::to_value(crate::McPfOptions::default()).unwrap()
        );
        let request: SettingsRequest = serde_json::from_value(json!({"calculation":"mc_ac_pf","baseline":{"v_min_pu":0.1},"overrides":{"v_min_pu":0.85}})).unwrap();
        assert!(resolve(&request).is_err());
    }
    #[cfg(feature = "mc-pf")]
    #[test]
    fn calculation_defaults_match_mc_solver_and_cancellation_is_explicit() {
        let module = include_str!(
            "../../../apps/web/tests/fixtures/mc-pf-browser/public/mc-pf-three-phase.pio.json"
        );
        let request:CalculationRequest=serde_json::from_value(json!({"module_json":module,"settings":{"calculation":"mc_ac_pf","overrides":{"damping":0.8}}})).unwrap();
        let actual = calculate(&request, None).unwrap();
        let options: crate::McPfOptions =
            serde_json::from_value(Value::Object(actual.settings.effective.clone())).unwrap();
        let expected: Value =
            serde_json::from_str(&crate::solve_mc_module_json(module, &options).unwrap()).unwrap();
        assert_eq!(actual.result, expected);
        assert!(calculate(&request, Some(Arc::new(AtomicBool::new(true))))
            .unwrap_err()
            .contains("cancelled"));
    }

    #[cfg(feature = "sensitivity")]
    #[test]
    fn ac_settings_apply_to_calculations_study_edits_and_saved_instances() {
        let module = crate::ir::serialize_module(&powerio::PioModule::new(
            powerio::PioValue::BalancedNetwork(
                crate::model::parse_matpower(crate::model::CASE3).unwrap(),
            ),
        ))
        .unwrap();
        let mut settings = SettingsRequest::new(Calculation::AcPf);
        settings.overrides.insert("max_iterations".into(), json!(1));
        settings.overrides.insert("restarts".into(), json!(0));
        let calculate_with = |s: &SettingsRequest| {
            calculate(&CalculationRequest::new(module.clone(), s.clone()), None)
        };
        assert!(calculate_with(&settings).is_err());
        assert!(crate::Study::new_with_settings(&module, &settings).is_err());
        settings
            .overrides
            .insert("max_iterations".into(), json!(25));
        settings
            .overrides
            .insert("enforce_q_limits".into(), json!(false));
        settings.overrides.insert("tolerance".into(), json!(1e-9));
        let actual = calculate_with(&settings).unwrap();
        let mut study = crate::Study::new_with_settings(&module, &settings).unwrap();
        assert_eq!(
            serde_json::to_value(&study.solution().iterations).unwrap(),
            actual.result["iterations"]
        );
        study
            .commit(&[crate::NetworkEdit::AddLoad {
                bus: crate::ElementKey::Id(2),
                p_mw: 1.0,
            }])
            .unwrap();
        let saved = study.save_instance_module().unwrap();
        let restored = crate::Study::new(&saved, crate::Problem::AcPf).unwrap();
        assert_eq!(restored.calculation_options(), &actual.settings.effective);
        assert_eq!(study.calculation_options(), restored.calculation_options());
        for (key, value) in [
            ("max_q_rounds", json!(0)),
            ("q_limit_tolerance", json!(-1)),
            ("restarts", json!(-1)),
            ("enforce_q_limits", json!(42)),
        ] {
            let mut invalid = settings.clone();
            invalid.overrides.insert(key.into(), value);
            assert!(resolve(&invalid).is_err(), "{key}");
        }
    }

    #[cfg(feature = "sensitivity")]
    #[test]
    fn retained_studies_keep_options_on_edits_and_save_actual_constraints() {
        let network = crate::model::parse_matpower(crate::model::CASE3).unwrap();
        let module = crate::ir::serialize_module(&powerio::PioModule::new(
            powerio::PioValue::BalancedNetwork(network),
        ))
        .unwrap();
        let settings:SettingsRequest=serde_json::from_value(json!({"calculation":"dcopf","overrides":{"angle_difference":false,"thermal":"rated","lazy":{"near_binding":0.98}}})).unwrap();
        let resolved = resolve(&settings).unwrap();
        assert_eq!(resolved.effective["lazy"]["max_rounds"], 20);
        let mut study = crate::Study::new_with_settings(&module, &settings).unwrap();
        study
            .commit(&[crate::NetworkEdit::AddLoad {
                bus: crate::ElementKey::Id(2),
                p_mw: 1.0,
            }])
            .unwrap();
        assert_eq!(study.calculation_options(), &resolved.effective);
        let saved = study.save_instance_module().unwrap();
        let typed = crate::ir::deserialize_module(&saved).unwrap();
        let powerio::PioValue::DcOpfInstance(instance) = typed.value() else {
            panic!("expected DC instance")
        };
        assert!(!instance.constraints().angle_bounds.selects("branches:0"));
        // The record keeps only what differs from the engine defaults.
        assert_eq!(
            typed.extensions()[record::EXTENSION],
            json!({"version":1,"calculation":"dcopf","overrides":{
                "angle_difference":false,
                "thermal":"rated",
                "lazy":{"max_rounds":20,"near_binding":0.98}
            }})
        );
        let restored = crate::Study::new(&saved, crate::Problem::DcOpf).unwrap();
        assert_eq!(restored.calculation_options(), &resolved.effective);
        assert!(restored.solution().diagnostics.is_empty());
        assert!(
            (restored.solution().objective.unwrap() - study.solution().objective.unwrap()).abs()
                < 1e-5
        );
        study.save_solution_module().unwrap();

        // A record from another engine version opens with a notice, not an error:
        // the setting this engine does not know is dropped, the rest still apply.
        let mut extended: Value = serde_json::from_str(&saved).unwrap();
        extended["extensions"][record::EXTENSION]["overrides"]["future_option"] = json!(3);
        let extended = extended.to_string();
        let mut reopened = crate::Study::new(&extended, crate::Problem::DcOpf).unwrap();
        assert_eq!(reopened.calculation_options(), &resolved.effective);
        let notices = |study: &crate::Study| -> Vec<String> {
            study
                .solution()
                .diagnostics
                .iter()
                .filter(|d| d.code == record::SETTINGS_IGNORED)
                .map(|d| d.message.clone())
                .collect()
        };
        assert_eq!(notices(&reopened).len(), 1);
        assert!(notices(&reopened)[0].contains("dcopf.future_option"));
        // Later solves keep stating it, and a save writes only known settings.
        reopened
            .commit(&[crate::NetworkEdit::AddLoad {
                bus: crate::ElementKey::Id(2),
                p_mw: 1.0,
            }])
            .unwrap();
        assert_eq!(notices(&reopened).len(), 1);
        let resaved =
            crate::ir::deserialize_module(&reopened.save_instance_module().unwrap()).unwrap();
        assert!(resaved.extensions()[record::EXTENSION]["overrides"]
            .get("future_option")
            .is_none());

        // Settings recorded for another calculation do not apply to this one.
        let other =
            crate::Study::new(&module_with_record(&module, "acpf"), crate::Problem::DcOpf).unwrap();
        assert!(other.calculation_options().is_empty());
        assert!(notices(&other)[0].contains("for acpf, not dcopf"));
    }

    #[cfg(feature = "sensitivity")]
    #[test]
    fn from_dynamic_module_with_default_options_matches_new_with_options() {
        let network = crate::model::parse_matpower(crate::model::CASE3).unwrap();
        let plain_module = powerio::PioModule::new(powerio::PioValue::BalancedNetwork(network));
        let plain_json = crate::ir::serialize_module(&plain_module).unwrap();

        // Plain DC OPF case must not acquire a calculation_settings extension on save.
        let from_json = crate::Study::new_with_options(
            &plain_json,
            crate::Problem::DcOpf,
            crate::StudyOptions::default(),
        )
        .unwrap();
        let from_dynamic = crate::Study::from_dynamic_module_with_options(
            plain_module,
            crate::Problem::DcOpf,
            crate::StudyOptions::default(),
        )
        .unwrap();
        assert!(from_json.calculation_options().is_empty());
        assert!(from_dynamic.calculation_options().is_empty());
        let saved_json =
            crate::ir::deserialize_module(&from_json.save_instance_module().unwrap()).unwrap();
        let saved_dynamic =
            crate::ir::deserialize_module(&from_dynamic.save_instance_module().unwrap()).unwrap();
        assert!(saved_json.extensions().get(record::EXTENSION).is_none());
        assert!(saved_dynamic.extensions().get(record::EXTENSION).is_none());

        // A saved module with an unknown future_option keeps the settings_ignored notice.
        let settings: SettingsRequest = serde_json::from_value(json!({
            "calculation": "dcopf",
            "overrides": {"angle_difference": false, "thermal": "rated"}
        }))
        .unwrap();
        let resolved = resolve(&settings).unwrap();
        let with_settings = crate::Study::new_with_settings(&plain_json, &settings).unwrap();
        let mut extended: Value =
            serde_json::from_str(&with_settings.save_instance_module().unwrap()).unwrap();
        extended["extensions"][record::EXTENSION]["overrides"]["future_option"] = json!(3);
        let extended_json = extended.to_string();
        let extended_module = crate::ir::deserialize_module(&extended_json).unwrap();

        let reopened_json = crate::Study::new_with_options(
            &extended_json,
            crate::Problem::DcOpf,
            crate::StudyOptions::default(),
        )
        .unwrap();
        let reopened_dynamic = crate::Study::from_dynamic_module_with_options(
            extended_module,
            crate::Problem::DcOpf,
            crate::StudyOptions::default(),
        )
        .unwrap();
        assert_eq!(reopened_json.calculation_options(), &resolved.effective);
        assert_eq!(reopened_dynamic.calculation_options(), &resolved.effective);
        assert_eq!(
            reopened_dynamic.solution().diagnostics,
            reopened_json.solution().diagnostics
        );
        let ignored: Vec<_> = reopened_dynamic
            .solution()
            .diagnostics
            .iter()
            .filter(|d| d.code == record::SETTINGS_IGNORED)
            .collect();
        assert_eq!(ignored.len(), 1);
        assert!(ignored[0].message.contains("dcopf.future_option"));
    }

    #[cfg(feature = "sensitivity")]
    fn module_with_record(module: &str, calculation: &str) -> String {
        let mut value: Value = serde_json::from_str(module).unwrap();
        value["extensions"] = json!({
            record::EXTENSION: {"version":1,"calculation":calculation,"overrides":{"start":"case"}}
        });
        value.to_string()
    }

    #[cfg(feature = "sensitivity")]
    #[test]
    fn older_ac_studies_keep_their_settings_and_no_deadline() {
        let saved = json!({"version":1,"calculation":"acopf","overrides":{"recovery":false}});
        let old = record::read(&saved);
        assert!(old.notes.is_empty());
        let resolved = resolve(&old.settings.unwrap()).unwrap();
        assert!(resolved.effective["time_limit_s"].is_null());
        let write = |options: &Options| record::write(Calculation::AcOpf, options).unwrap();
        assert_eq!(write(&resolved.effective), saved);
        let mut changed = resolved.effective;
        changed.insert("time_limit_s".to_owned(), json!(1.75));
        let restored = record::read(&write(&changed));
        assert_eq!(
            resolve(&restored.settings.unwrap()).unwrap().effective,
            changed
        );
    }

    #[test]
    fn an_ac_deadline_accepts_fractions_and_respects_a_shorter_request() {
        let request = SettingsRequest::new(Calculation::AcOpf)
            .with_overrides([("time_limit_s".into(), json!(0.25))].into_iter().collect());
        let resolved = resolve(&request).unwrap();
        let mapped = acopf_options(&resolved.effective).unwrap();
        let mut json = json!({});
        mapped.write_json(&mut json).unwrap();
        assert_eq!(json, json!({"solver":{"time_limit_s":0.25}}));
        for (original, expected) in [(None, 0.25), (Some(0.1), 0.1), (Some(10.0), 0.25)] {
            let mut call = crate::ControlledRequest {
                solver: Some(crate::SolverSettings {
                    time_limit_s: original,
                    ..Default::default()
                }),
                ..Default::default()
            };
            mapped.clone().apply(&mut call);
            assert_eq!(call.solver.unwrap().time_limit_s, Some(expected));
        }
    }
}
