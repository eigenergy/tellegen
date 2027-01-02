//! Raw BMOPF entry points and loss checks for the multiconductor PF.
//!
//! PowerIO remains the sole BMOPF reader.  The small preflight below only
//! rejects source fields the reader collapses or ignores;
//! it does not recreate the BMOPF schema or duplicate its normalization.

use powerio::{McAcPfInstance, PioValue};
use serde_json::Value;

use super::{solve_mc_ac_pf_instance, McPfOptions};

/// Validate raw BMOPF semantics before the canonical PowerIO reader runs.
///
/// This catches the particularly dangerous cases where PowerIO's permissive
/// reader would return a successful canonical network with a different model:
/// unknown constant-power models, nonuniform phase taps, unknown transformer
/// subtypes, and finite source impedances that the ideal-source MC solver would
/// otherwise discard.
pub fn validate_bmopf_json(text: &str) -> Result<(), String> {
    let root: Value = serde_json::from_str(text).map_err(|e| format!("invalid BMOPF JSON: {e}"))?;
    let object = root
        .as_object()
        .ok_or_else(|| "BMOPF document must be a JSON object".to_owned())?;

    // The tagged reader iterates only object tables and silently skips an
    // array or scalar table. Reject that shape change before parsing, and do
    // the same for rows in the ordinary element tables.
    for table in [
        "bus",
        "linecode",
        "line",
        "switch",
        "shunt",
        "load",
        "generator",
        "ibr",
        "capacitor",
        "voltage_source",
        "transformer",
    ] {
        let Some(value) = object.get(table) else {
            continue;
        };
        let Some(rows) = value.as_object() else {
            return Err(format!(
                "BMOPF table `{table}` must be an object keyed by element name"
            ));
        };
        if table != "transformer" {
            for (name, row) in rows {
                if !row.is_object() {
                    return Err(format!("BMOPF {table} `{name}` must be an object"));
                }
            }
        }
    }

    let terminal_conventions = object.get("terminal_conventions");
    let declares_non_phase = declares_non_phase_terminals(terminal_conventions);
    if let Some(loads) = object.get("load").and_then(Value::as_object) {
        for (name, load) in loads {
            let Some(load) = load.as_object() else {
                return Err(format!("load `{name}` must be an object"));
            };
            let model = load
                .get("model")
                .and_then(Value::as_str)
                .unwrap_or("constant_power")
                .to_ascii_lowercase();
            let supported = [
                "constant_power",
                "constant_current",
                "constant_impedance",
                "zip",
                "exponential",
            ];
            if !supported.contains(&model.as_str()) {
                return Err(format!(
                    "load `{name}` requests model `{model}`, which is unsupported"
                ));
            }
            for key in ["p_nom", "q_nom"] {
                if let Some(value) = load.get(key) {
                    validate_numeric_vector(value, &format!("load `{name}` {key}"))?;
                }
            }
            let branch_count = load.get("p_nom").and_then(Value::as_array).map(Vec::len);
            if let (Some(p), Some(q)) = (
                load.get("p_nom").and_then(Value::as_array),
                load.get("q_nom").and_then(Value::as_array),
            ) {
                if p.len() != q.len() {
                    return Err(format!("load `{name}` has mismatched p_nom/q_nom lengths"));
                }
            }
            let zip_fields = [
                "alpha_z", "alpha_i", "alpha_p", "beta_z", "beta_i", "beta_p",
            ];
            let has_zip_fields = zip_fields.iter().any(|key| load.contains_key(*key));
            let has_exponential_fields = ["gamma_p", "gamma_q"]
                .iter()
                .any(|key| load.contains_key(*key));
            if model == "zip" && zip_fields.iter().any(|key| !load.contains_key(*key)) {
                return Err(format!(
                    "load `{name}` requests ZIP without all six coefficient arrays; PowerIO would read it as constant power"
                ));
            }
            if model == "exponential"
                && (!load.contains_key("gamma_p") || !load.contains_key("gamma_q"))
            {
                return Err(format!(
                    "load `{name}` requests exponential voltage dependence without gamma_p and gamma_q; PowerIO would read it as constant power"
                ));
            }
            if model != "zip" && has_zip_fields {
                return Err(format!(
                    "load `{name}` carries ZIP coefficients with model `{model}`"
                ));
            }
            if model != "exponential" && has_exponential_fields {
                return Err(format!(
                    "load `{name}` carries exponential exponents with model `{model}`"
                ));
            }
            for key in zip_fields.iter().chain(["gamma_p", "gamma_q"].iter()) {
                if let Some(value) = load.get(*key) {
                    let field = format!("load `{name}` {key}");
                    validate_numeric_vector(value, &field)?;
                    if let Some(branches) = branch_count {
                        validate_vector_arity(value, &field, branches)?;
                    }
                }
            }
            if let Some(value) = load.get("v_nom") {
                let field = format!("load `{name}` v_nom");
                validate_numeric_vector(value, &field)?;
                if let Some(branches) = branch_count {
                    validate_vector_arity(value, &field, branches)?;
                }
            }
            if let Some(model) = load.get("model") {
                let Some(model) = model.as_str() else {
                    return Err(format!("load `{name}` model must be a string"));
                };
                if model.trim().is_empty() {
                    return Err(format!("load `{name}` model must not be empty"));
                }
            }
            if let Some(configuration) = load.get("configuration") {
                validate_configuration(configuration, &format!("load `{name}` configuration"))?;
            }
            let configuration = load
                .get("configuration")
                .and_then(Value::as_str)
                .unwrap_or("WYE");
            if configuration.eq_ignore_ascii_case("WYE") && declares_non_phase {
                let phases = load.get("p_nom").and_then(Value::as_array).map(Vec::len);
                validate_wye_terminal_order(
                    "load",
                    name,
                    "terminal_map",
                    load.get("terminal_map"),
                    terminal_conventions,
                    phases,
                )?;
            }
        }
    }

    for (table_name, sources) in [
        (
            "voltage_source",
            object.get("voltage_source").and_then(Value::as_object),
        ),
        (
            "extras.voltage_source",
            object
                .get("extras")
                .and_then(Value::as_object)
                .and_then(|e| e.get("voltage_source"))
                .and_then(Value::as_object),
        ),
    ] {
        if let Some(sources) = sources {
            for (name, source) in sources {
                let Some(source) = source.as_object() else {
                    return Err(format!("voltage source `{name}` must be an object"));
                };
                for key in [
                    "r1", "x1", "r0", "x0", "r2", "x2", "isc1", "isc3", "mvasc", "mvasc1",
                    "mvasc3", "z_source", "z1", "z0",
                ] {
                    if source.contains_key(key) {
                        return Err(format!("{table_name} `{name}` declares finite impedance `{key}`; normalize it to an explicit Norton source before MC PF"));
                    }
                }
            }
        }
    }

    if let Some(transformers) = object.get("transformer").and_then(Value::as_object) {
        for (subtype, records) in transformers {
            if !matches!(
                subtype.as_str(),
                "single_phase"
                    | "center_tap"
                    | "wye_delta"
                    | "delta_wye"
                    | "single_phase_autotransformer"
                    | "n_winding"
            ) {
                return Err(format!("transformer subtype `{subtype}` is unknown; PowerIO reads it as a single-phase pair"));
            }
            let Some(records) = records.as_object() else {
                return Err(format!("transformer group `{subtype}` must be an object"));
            };
            for (name, record) in records {
                validate_transformer_record(subtype, name, record)?;
                validate_transformer_terminal_order(subtype, name, record, terminal_conventions)?;
            }
        }
    }
    // PowerIO folds extras.transformer back onto matching records before
    // reading. Validate the overlay as well so a lossy nested field cannot
    // bypass the canonical table checks.
    if let Some(groups) = object
        .get("extras")
        .and_then(Value::as_object)
        .and_then(|e| e.get("transformer"))
        .and_then(Value::as_object)
    {
        for (subtype, records) in groups {
            if !matches!(
                subtype.as_str(),
                "single_phase"
                    | "center_tap"
                    | "wye_delta"
                    | "delta_wye"
                    | "single_phase_autotransformer"
                    | "n_winding"
            ) {
                return Err(format!(
                    "extras.transformer subtype `{subtype}` is unknown and would be ignored by PowerIO"
                ));
            }
            let Some(records) = records.as_object() else {
                return Err(format!("extras.transformer.{subtype} must be an object"));
            };
            for (name, record) in records {
                validate_transformer_record(subtype, name, record)?;
                validate_transformer_terminal_order(
                    subtype,
                    name,
                    record,
                    object.get("terminal_conventions"),
                )?;
            }
        }
    }
    Ok(())
}

/// Validate the terminal-map rules of each transformer subtype before the
/// permissive PowerIO reader lowers it to windings.
///
/// A two-terminal `single_phase` winding is an ordered coil, not necessarily a
/// WYE phase followed by neutral: both phase-to-phase and phase-to-neutral
/// connections are valid. A `center_tap` secondary has the distinct ordering
/// `[leg 1, centre tap, leg 2]`. Only the explicitly WYE three-phase shapes use
/// PowerIO's phase-first, neutral-last convention.
fn validate_transformer_terminal_order(
    subtype: &str,
    name: &str,
    raw: &Value,
    terminal_conventions: Option<&Value>,
) -> Result<(), String> {
    let Some(record) = raw.as_object() else {
        return Ok(());
    };
    let phase_count = terminal_conventions
        .and_then(Value::as_object)
        .and_then(|o| o.get("phase"))
        .and_then(Value::as_array)
        .map(|phases| phases.len().max(1));
    let declares_non_phase = declares_non_phase_terminals(terminal_conventions);
    if subtype == "single_phase" {
        validate_distinct_terminal_map(
            "transformer",
            name,
            "terminal_map_from",
            record.get("terminal_map_from"),
            2,
        )?;
        validate_distinct_terminal_map(
            "transformer",
            name,
            "terminal_map_to",
            record.get("terminal_map_to"),
            2,
        )?;
        return Ok(());
    }
    if subtype == "center_tap" {
        validate_distinct_terminal_map(
            "transformer",
            name,
            "terminal_map_from",
            record.get("terminal_map_from"),
            2,
        )?;
        let secondary = validate_distinct_terminal_map(
            "transformer",
            name,
            "terminal_map_to",
            record.get("terminal_map_to"),
            3,
        )?;
        if let Some(terminals) = secondary {
            // The centre tap is identified only through the declared
            // neutral/earth conventions. Without them the ordering cannot be
            // checked, and a map such as `[leg 1, leg 2, centre]` would lower
            // to the wrong pair of half windings while still producing
            // plausible voltages, so refuse rather than guess.
            if !declares_non_phase {
                return Err(format!(
                    "transformer `{name}` field `terminal_map_to` needs `terminal_conventions` to declare a neutral or earth terminal so the centre tap can be identified"
                ));
            }
            let is_non_phase =
                |terminal: &str| is_non_phase_terminal(&terminals, terminal, terminal_conventions);
            if !is_non_phase(terminals[1])
                || is_non_phase(terminals[0])
                || is_non_phase(terminals[2])
            {
                return Err(format!(
                    "transformer `{name}` field `terminal_map_to` must order the centre-tap neutral/earth between the two secondary legs"
                ));
            }
        }
        return Ok(());
    }
    if !declares_non_phase {
        return Ok(());
    }
    if subtype == "n_winding" {
        let Some(windings) = record.get("windings").and_then(Value::as_array) else {
            return Ok(());
        };
        // PowerIO infers a one-phase transformer when every winding is
        // an ordered two-terminal coil. In a split secondary the second
        // coil starts at the neutral, preserving the anti-series polarity.
        if windings.iter().all(|w| {
            w.get("terminal_map")
                .and_then(Value::as_array)
                .is_some_and(|t| t.len() == 2)
        }) {
            for (idx, winding) in windings.iter().enumerate() {
                validate_distinct_terminal_map(
                    "transformer",
                    name,
                    &format!("windings[{idx}].terminal_map"),
                    winding.get("terminal_map"),
                    2,
                )?;
            }
            return Ok(());
        }
        for (idx, winding) in windings.iter().enumerate() {
            let Some(winding) = winding.as_object() else {
                continue;
            };
            let configuration = winding
                .get("configuration")
                .or_else(|| winding.get("connection"))
                .and_then(Value::as_str)
                .unwrap_or("WYE");
            if configuration.eq_ignore_ascii_case("WYE") {
                validate_wye_terminal_order(
                    "transformer",
                    name,
                    &format!("windings[{idx}].terminal_map"),
                    winding.get("terminal_map"),
                    terminal_conventions,
                    phase_count,
                )?;
            }
        }
        return Ok(());
    }

    let from_is_wye = !matches!(subtype, "delta_wye");
    let to_is_wye = !matches!(subtype, "wye_delta");
    if from_is_wye {
        validate_wye_terminal_order(
            "transformer",
            name,
            "terminal_map_from",
            record.get("terminal_map_from"),
            terminal_conventions,
            Some(if matches!(subtype, "wye_delta" | "delta_wye") {
                3
            } else {
                1
            }),
        )?;
    }
    if to_is_wye {
        validate_wye_terminal_order(
            "transformer",
            name,
            "terminal_map_to",
            record.get("terminal_map_to"),
            terminal_conventions,
            Some(if matches!(subtype, "wye_delta" | "delta_wye") {
                3
            } else {
                1
            }),
        )?;
    }
    Ok(())
}

fn validate_distinct_terminal_map<'a>(
    kind: &str,
    name: &str,
    field: &str,
    value: Option<&'a Value>,
    expected: usize,
) -> Result<Option<Vec<&'a str>>, String> {
    let Some(value) = value else {
        return Ok(None);
    };
    let Some(map) = value.as_array() else {
        return Err(format!(
            "{kind} `{name}` field `{field}` must be an array of {expected} terminal names"
        ));
    };
    let names: Vec<&str> = map.iter().filter_map(Value::as_str).collect();
    if names.len() != expected || map.len() != expected {
        return Err(format!(
            "{kind} `{name}` field `{field}` must contain exactly {expected} terminal names"
        ));
    }
    for (index, terminal) in names.iter().enumerate() {
        if terminal.is_empty() || names[..index].contains(terminal) {
            return Err(format!(
                "{kind} `{name}` field `{field}` must contain {expected} distinct, non-empty terminal names"
            ));
        }
    }
    Ok(Some(names))
}

/// Whether the document's `terminal_conventions` name any neutral or earth
/// terminal: the order checks below run only when they do.
fn declares_non_phase_terminals(conventions: Option<&Value>) -> bool {
    ["neutral", "earth"].iter().any(|role| {
        conventions
            .and_then(|o| o.get(role))
            .and_then(Value::as_array)
            .is_some_and(|names| names.iter().any(Value::is_string))
    })
}

/// Whether `terminal` of the map `terminals` is a neutral or earth, by
/// PowerIO's one terminal classification (`calc_terminal_role`) under the
/// document's conventions.
fn is_non_phase_terminal(terminals: &[&str], terminal: &str, conventions: Option<&Value>) -> bool {
    powerio_dist::calc_terminal_role(terminals, terminal, conventions)
        != powerio_dist::TerminalRole::Phase
}

fn validate_numeric_vector(value: &Value, field: &str) -> Result<(), String> {
    let Some(values) = value.as_array() else {
        return Err(format!("{field} must be a numeric array"));
    };
    if values.is_empty() {
        return Err(format!("{field} must not be empty"));
    }
    if values
        .iter()
        .any(|value| value.as_f64().is_none_or(|v| !v.is_finite()))
    {
        return Err(format!("{field} must contain only finite numbers"));
    }
    Ok(())
}

fn validate_vector_arity(value: &Value, field: &str, branches: usize) -> Result<(), String> {
    let length = value.as_array().map_or(0, Vec::len);
    // One entry per branch, as the BMOPF schema and PowerIO's load law state
    // every coefficient.
    if length != branches {
        return Err(format!(
            "{field} has length {length}; expected one entry per branch ({branches})"
        ));
    }
    Ok(())
}

fn validate_wye_terminal_order(
    kind: &str,
    name: &str,
    field: &str,
    value: Option<&Value>,
    conventions: Option<&Value>,
    expected_phases: Option<usize>,
) -> Result<(), String> {
    let Some(map) = value.and_then(Value::as_array) else {
        return Ok(());
    };
    let names: Vec<&str> = map.iter().filter_map(Value::as_str).collect();
    if names.len() != map.len() {
        return Ok(());
    }
    // PowerIO's one WYE neutral rule over the map's own terminals: `None`
    // when every terminal is a phase, an error when more than one is not.
    let owned: Vec<String> = names.iter().map(|&n| n.to_owned()).collect();
    let neutral_position = match powerio_dist::calc_mapped_neutral_position(
        &names,
        &owned,
        conventions,
    ) {
        Ok(Some(position)) => Some(position),
        Ok(None) => {
            // An implicit ground has no named neutral in a phase-only
            // map. If the map has one extra conductor, however, it is an
            // explicit return and must be named by the declared
            // conventions before the reader can preserve it safely.
            if expected_phases.is_some_and(|phases| names.len() == phases + 1) {
                return Err(format!(
                        "{kind} `{name}` field `{field}` has an explicit WYE return that is not identified as the final neutral/earth terminal"
                    ));
            }
            return Ok(());
        }
        // More than one neutral/earth terminal: at least one sits among
        // the phase coils.
        Err(_) => None,
    };
    if let Some(phases) = expected_phases {
        if names.len() != phases + 1 {
            return Err(format!(
                "{kind} `{name}` field `{field}` has an explicit WYE neutral but {} terminals; expected {phases} phase terminals followed by one neutral",
                names.len()
            ));
        }
    }
    if neutral_position != Some(names.len() - 1) {
        return Err(format!(
            "{kind} `{name}` field `{field}` places an explicit neutral/earth terminal among phase coils; this import requires WYE phase terminals first and the neutral last"
        ));
    }
    Ok(())
}

fn validate_transformer_record(subtype: &str, name: &str, raw: &Value) -> Result<(), String> {
    let record = raw
        .as_object()
        .ok_or_else(|| format!("transformer `{name}` must be an object"))?;
    for key in [
        "tap",
        "tap_ratio",
        "tap_min",
        "tap_max",
        "tap_ratio_min",
        "tap_ratio_max",
    ] {
        if let Some(value) = record.get(key) {
            require_uniform_scalar(value, &format!("transformer `{name}` field `{key}`"))?;
        }
    }
    for key in [
        "r_neutral_from",
        "x_neutral_from",
        "r_neutral_to",
        "x_neutral_to",
    ] {
        if let Some(value) = record.get(key) {
            require_uniform_scalar(value, &format!("transformer `{name}` field `{key}`"))?;
        }
    }
    // Legacy g_no_load/b_no_load sit where PowerIO's one magnetizing rule
    // places them (powerio_dist::transformer::calc_transformer_magnetizing),
    // which also checks their values.
    if subtype == "single_phase_autotransformer" {
        for key in [
            "r_series_from",
            "x_series_from",
            "r_series_to",
            "x_series_to",
        ] {
            let Some(value) = record.get(key) else {
                continue;
            };
            let Some(value) = value.as_f64().filter(|value| value.is_finite()) else {
                return Err(format!(
                    "transformer `{name}` field `{key}` must be a finite number"
                ));
            };
            if value < 0.0 {
                return Err(format!(
                    "transformer `{name}` field `{key}` must be nonnegative"
                ));
            }
        }
        if let Some(regulator_type) = record.get("regulator_type") {
            let Some(regulator_type) = regulator_type.as_str() else {
                return Err(format!(
                    "transformer `{name}` regulator_type must be A or B"
                ));
            };
            if !matches!(
                regulator_type.trim().to_ascii_uppercase().as_str(),
                "A" | "B"
            ) {
                return Err(format!(
                    "transformer `{name}` regulator_type `{regulator_type}` must be A or B"
                ));
            }
        }
    }
    if subtype == "n_winding" && (record.contains_key("tap") || record.contains_key("tap_ratio")) {
        return Err(format!(
            "transformer `{name}` top-level n_winding tap fields are not supported by this import"
        ));
    }
    if subtype != "n_winding" {
        return Ok(());
    }
    let Some(windings) = record.get("windings").and_then(Value::as_array) else {
        return Ok(());
    };
    if !(2..=3).contains(&windings.len()) {
        return Err(format!(
            "transformer `{name}` n_winding has {} windings; the MC primitive supports two or three",
            windings.len()
        ));
    }
    const RETAINED: &[&str] = &[
        "bus",
        "terminal_map",
        "v_nom",
        "v_ref",
        "r_winding",
        "s_rating",
        "configuration",
        "connection",
        "delta_roll",
        "i_max",
        "s_max",
        "tap_ratio",
        "tap_ratio_min",
        "tap_ratio_max",
    ];
    for (idx, winding) in windings.iter().enumerate() {
        let winding = winding
            .as_object()
            .ok_or_else(|| format!("transformer `{name}` winding {idx} must be an object"))?;
        for key in winding.keys() {
            if !RETAINED.contains(&key.as_str()) {
                return Err(format!(
                    "transformer `{name}` winding {idx} field `{key}` is not accepted by the raw BMOPF import"
                ));
            }
        }
        // PowerIO retains the winding thermal limit separately from its
        // impedance base and reads a scalar fixed tap on this winding.
        for key in ["s_max", "tap_ratio"] {
            if let Some(v) = winding.get(key) {
                if !v
                    .as_f64()
                    .is_some_and(|x| x.is_finite() && x >= 0. && (key == "s_max" || x > 0.))
                {
                    return Err(format!("transformer `{name}` winding {idx} needs scalar {key} (nonnegative VA or a positive tap)"));
                }
            }
        }
        if let Some(roll) = winding.get("delta_roll") {
            let Some(roll) = roll.as_i64() else {
                return Err(format!(
                    "transformer `{name}` winding {idx} delta_roll must be ±1"
                ));
            };
            if !matches!(roll, -1 | 1) {
                return Err(format!(
                    "transformer `{name}` winding {idx} delta_roll must be ±1"
                ));
            }
        }
        if let Some(configuration) = winding
            .get("configuration")
            .or_else(|| winding.get("connection"))
        {
            validate_configuration(
                configuration,
                &format!("transformer `{name}` winding {idx} configuration"),
            )?;
        }
    }
    Ok(())
}

fn require_uniform_scalar(value: &Value, field: &str) -> Result<(), String> {
    let Some(values) = value.as_array() else {
        if value.is_number() {
            return Ok(());
        }
        return Err(format!(
            "{field} must be a scalar or a uniform numeric array"
        ));
    };
    let numbers: Vec<f64> = values
        .iter()
        .map(|v| {
            v.as_f64()
                .ok_or_else(|| format!("{field} contains a nonnumeric tap"))
        })
        .collect::<Result<_, _>>()?;
    if numbers.is_empty() || numbers.iter().any(|v| !v.is_finite()) {
        return Err(format!("{field} contains no finite tap value"));
    }
    if numbers
        .iter()
        .any(|v| (*v - numbers[0]).abs() > 1e-12 * (1.0 + numbers[0].abs()))
    {
        return Err(format!(
            "{field} has per-phase values that PowerIO would collapse to the first phase"
        ));
    }
    Ok(())
}

fn validate_configuration(value: &Value, field: &str) -> Result<(), String> {
    let Some(configuration) = value.as_str() else {
        return Err(format!("{field} must be WYE, DELTA, or SINGLE_PHASE"));
    };
    if !matches!(
        configuration.to_ascii_uppercase().as_str(),
        "WYE" | "DELTA" | "SINGLE_PHASE"
    ) {
        return Err(format!(
            "{field} `{configuration}` is unsupported; PowerIO would default it to WYE"
        ));
    }
    Ok(())
}

/// Parse a raw BMOPF document and retain the typed instance's prescribed
/// load/source values exactly as PowerIO supplied them.
pub fn parse_bmopf_instance(text: &str) -> Result<McAcPfInstance, String> {
    validate_bmopf_json(text)?;
    let source = powerio::Source::from_memory("input.bmopf.json", text.as_bytes().to_vec())
        .map_err(|e| e.to_string())?;
    let module = powerio::parse_with_options(
        source,
        &powerio::ParseOptions::default()
            .format("bmopf-json")
            .map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    reject_lossy_diagnostics(&module)?;
    instance_from_value(module.value())
}

/// Validate a stored PowerIO module before exposing it as a runnable MC Study.
///
/// A multiconductor network and an explicit McAcPfInstance are the only
/// values with the fixed-point Study capability. OPF instances, solutions,
/// operating points, and time-series values remain viewable where supported,
/// but they are not advertised as MC Study inputs.
pub fn validate_mc_module_json(text: &str) -> Result<(), String> {
    let module = crate::ir::deserialize_module(text)?;
    validate_mc_module(&module)?;
    Ok(())
}

/// [`validate_mc_module_json`] for a module already parsed in this process.
pub fn validate_mc_module(module: &powerio::PioModule<PioValue>) -> Result<(), String> {
    super::energized::validate_selection(module)?;
    reject_lossy_diagnostics(module)?;
    match module.value() {
        PioValue::MulticonductorNetwork(network) => validate_mc_network(network),
        PioValue::McAcPfInstance(instance) => validate_mc_network(instance.network()),
        PioValue::McAcOpfInstance(_) => Err(
            "multiconductor AC OPF instances are view-only; MC Study mode supports AC PF only"
                .to_owned(),
        ),
        PioValue::McAcOpfSolution(_) => Err(
            "multiconductor AC OPF solutions are view-only; MC Study mode supports AC PF only"
                .to_owned(),
        ),
        other => Err(format!(
            "PowerIO module holds {}; MC Study mode requires MulticonductorNetwork or McAcPfInstance",
            other.type_name()
        )),
    }
}

pub(super) fn validate_mc_network(
    network: &powerio_dist::MulticonductorNetwork,
) -> Result<(), String> {
    validate_mc_network_records(network)?;
    validate_mc_network_elements(network)
}

/// The checks on the network as a whole and on its retained records.
pub(super) fn validate_mc_network_records(
    network: &powerio_dist::MulticonductorNetwork,
) -> Result<(), String> {
    powerio_dist::require_electrical_readiness(network).map_err(|e| e.to_string())?;
    if !network.generators().is_empty() || !network.ibrs().is_empty() {
        return Err(
            "fixed-point MC PF does not yet support generator or IBR injections".to_owned(),
        );
    }
    for source in network.sources() {
        if source.reference_terminal.as_ref().is_some_and(|reference| {
            !network.buses().iter().any(|bus| {
                bus.id.eq_ignore_ascii_case(&source.bus) && bus.grounded.contains(reference)
            })
        }) {
            return Err(format!(
                "source `{}` has an unsupported floating reference-terminal voltage constraint",
                source.name
            ));
        }
    }
    // These source-only definitions do not operate equipment in a fixed
    // snapshot. Keep them and their diagnostics in the module. Active controls
    // and unknown classes remain blocked, including relay/recloser actions.
    const PASSIVE_DEFINITIONS: &[&str] = &[
        "linecode",
        "loadshape",
        "tshape",
        "priceshape",
        "growthshape",
        "spectrum",
        "monitor",
        "energymeter",
        "sensor",
        "wiredata",
        "cndata",
        "tsdata",
        "linegeometry",
        "linespacing",
        "xfmrcode",
    ];
    let unsupported: Vec<_> = network
        .untyped_objects()
        .iter()
        .filter(|object| !PASSIVE_DEFINITIONS.contains(&object.class.to_ascii_lowercase().as_str()))
        .filter(|object| !is_disabled_line(object))
        .collect();
    if !unsupported.is_empty() {
        let names = unsupported
            .iter()
            .map(|object| format!("{}.{}", object.class, object.name))
            .collect::<Vec<_>>();
        return Err(format!(
            "multiconductor network retains unsupported active objects: {}",
            names.join(", ")
        ));
    }
    if !network.control_profiles().is_empty() {
        return Err(
            "multiconductor network contains active regulator controls; solve a fixed operating snapshot"
                .to_owned(),
        );
    }
    // The DSS reader preserves source properties outside the typed ideal source
    // fields in extras. Permit only provenance values that do not change the
    // prescribed ideal voltage; finite source data must be normalized explicitly.
    const SOURCE_METADATA: &[&str] = &["basekv", "angle", "pu", "basemva", "nominal_phase_kv"];
    for source in network.sources() {
        if let Some(key) = source
            .extras
            .keys()
            .find(|key| !SOURCE_METADATA.contains(&key.as_str()))
        {
            return Err(format!(
                "source {} retains unsupported property {}; finite source data must be normalized before MC Study mode",
                source.name, key
            ));
        }
    }
    for shunt in network.shunts() {
        if let Some(property) = ["states", "numsteps", "cmatrix", "cuf", "r", "xl", "harm"]
            .iter()
            .find(|property| shunt.extras.contains_key(**property))
        {
            return Err(format!("shunt {} retains unsupported property {}; written capacitor steps must be normalized before calculation", shunt.name, property));
        }
    }
    Ok(())
}

/// The checks that compute something for every transformer and load. Each
/// depends only on the element, its bus's terminals and the network's source
/// format and terminal conventions, so a result holds for the same element
/// in a selection of the network's buses.
pub(super) fn validate_mc_network_elements(
    network: &powerio_dist::MulticonductorNetwork,
) -> Result<(), String> {
    for transformer in network.transformers() {
        powerio_matrix::calc_transformer_primitive_admittance(network, transformer)
            .map_err(|error| super::network::powerio_message(&error))?;
    }
    let index = super::network::NetworkIndex::new(network)?;
    for load in network.loads() {
        // The only legacy law that may infer its nominal voltage is constant
        // power. Its inference stays in preparation; all explicit load laws
        // can be checked without assembling or factoring a network matrix.
        if !load.voltage_model.v_nom().is_empty()
            || !matches!(
                load.voltage_model,
                powerio_dist::DistLoadVoltageModel::ConstantPower { .. }
            )
        {
            super::loads::prepare_load(network, load, &index, None)?;
        }
    }
    Ok(())
}

/// A line the source disables (`enabled=no`, or a final `disable` command).
/// OpenDSS leaves it out of the circuit, so PowerIO keeps the record without a
/// branch and marks it with a final `enabled=no`.
pub(super) fn is_disabled_line(object: &powerio_dist::UntypedObject) -> bool {
    object.class.eq_ignore_ascii_case("line")
        && object
            .props
            .iter()
            .rev()
            .find(|(key, _)| {
                key.as_deref()
                    .is_some_and(|key| key.eq_ignore_ascii_case("enabled"))
            })
            .is_some_and(|(_, value)| {
                value.eq_ignore_ascii_case("no") || value.eq_ignore_ascii_case("false")
            })
}

pub(super) fn reject_lossy_diagnostics<T>(module: &powerio::PioModule<T>) -> Result<(), String> {
    let lossy: Vec<String> = module
        .diagnostics()
        .iter()
        .filter(|diagnostic| {
            let code = diagnostic.code();
            diagnostic.severity() == powerio::DiagnosticSeverity::Error
                || matches!(
                    code,
                    "READ.DSS.INCLUDE_LOAD_FAILED" | "READ.DSS.INCLUDE_DEPTH_LIMIT"
                )
                || code.contains("UNSUPPORTED")
                || code.contains("MALFORMED")
                || code.contains("FIELD_DROPPED")
                || code.contains("RECORD_DROPPED")
                || code.contains("REFERENCE_DROPPED")
                || code.contains("UNRESOLVED")
                || code == "READ.DSS.VALUE_DEFAULTED"
        })
        .map(|diagnostic| format!("{}: {}", diagnostic.code(), diagnostic.message()))
        .collect();
    if lossy.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "PowerIO module contains unsupported or lossy diagnostics: {}",
            lossy.join("; ")
        ))
    }
}

pub(crate) fn instance_from_value(value: &PioValue) -> Result<McAcPfInstance, String> {
    match value {
        PioValue::MulticonductorNetwork(network) => {
            McAcPfInstance::from_network(network.clone()).map_err(|e| e.to_string())
        }
        PioValue::McAcPfInstance(instance) => Ok(instance.clone()),
        // PowerIO's explicit projection preserves the network's prescribed
        // load/source values and returns a diagnostic recording that the OPF
        // objective and active constraints were discarded.  The raw solve
        // surface is PF, so accepting the projection here is intentional.
        PioValue::McAcOpfInstance(instance) => instance
            .to_mc_ac_pf()
            .map(|(pf, _discarded)| pf)
            .map_err(|e| e.to_string()),
        other => Err(format!(
            "BMOPF parsed as `{}`; expected a multiconductor network",
            other.type_name()
        )),
    }
}

/// Parse and solve a raw BMOPF document, returning the portable JSON result.
pub fn solve_bmopf_json(text: &str, options: &McPfOptions) -> Result<String, String> {
    let instance = parse_bmopf_instance(text)?;
    let result = solve_mc_ac_pf_instance(&instance, options)?;
    serde_json::to_string(&result).map_err(|e| e.to_string())
}

/// Solve a stored PowerIO IR module carrying a multiconductor network or
/// instance. This is the portable module counterpart of the raw BMOPF entry
/// point; the module remains typed by PowerIO throughout.
pub fn solve_mc_module_json(text: &str, options: &McPfOptions) -> Result<String, String> {
    solve_mc_module_json_cancellable(text, options, None)
}

pub(crate) fn solve_mc_module_json_cancellable(
    text: &str,
    options: &McPfOptions,
    cancel: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
) -> Result<String, String> {
    let module = crate::ir::deserialize_module(text)?;
    // Keep this established low-level entry point compatible with the raw
    // BMOPF solver: an MC OPF module has a well-defined PF projection.  The
    // stricter `validate_mc_module` gate is used by Study ingestion, where a
    // capability must never be inferred from a lossy projection.
    reject_lossy_diagnostics(&module)?;
    // One topology walk serves both the solver subset and the reported scope.
    let (selected, excluded) = super::energized::selection(&module)?;
    let instance = match selected {
        Some(network) => McAcPfInstance::from_network(network).map_err(|e| e.to_string())?,
        None => instance_from_value(module.value())?,
    };
    let mut result = super::solve_mc_ac_pf_instance_cancellable(&instance, options, cancel)?;
    result.network_scope = super::energized::scope(&excluded);
    result.excluded_islands = excluded;
    serde_json::to_string(&result).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn incomplete_dss_module_is_never_a_runnable_snapshot() {
        for code in [
            &powerio_dist::diagnostics::codes::READ_DSS_INCLUDE_LOAD_FAILED,
            &powerio_dist::diagnostics::codes::READ_DSS_INCLUDE_DEPTH_LIMIT,
            &powerio_dist::diagnostics::codes::READ_DSS_GEOMETRY_UNRESOLVED,
        ] {
            let module = powerio::PioModule::new(PioValue::MulticonductorNetwork(
                powerio_dist::MulticonductorNetwork::default(),
            ))
            .with_diagnostic(powerio::Diagnostic::of(code, "incomplete electrical model"))
            .unwrap();
            assert!(reject_lossy_diagnostics(&module).is_err());
            assert!(validate_mc_module(&module).is_err());
            let text = crate::ir::serialize_module(&module).unwrap();
            assert!(solve_mc_module_json(&text, &McPfOptions::default()).is_err());
        }
    }

    #[test]
    fn rejects_unknown_load_model_before_powerio_fallback() {
        let raw = json!({"load": {"l": {"model": "mystery"}}});
        let error = validate_bmopf_json(&raw.to_string()).unwrap_err();
        assert!(error.contains("requests model"), "{error}");
    }

    #[test]
    fn accepts_explicit_voltage_dependent_load_models() {
        for model in ["constant_current", "constant_impedance"] {
            let raw = json!({
                "load": {"l": {
                    "model": model,
                    "p_nom": [1.0],
                    "q_nom": [0.2],
                    "v_nom": [10.0]
                }}
            });
            validate_bmopf_json(&raw.to_string()).unwrap();
        }
        let zip = json!({
            "load": {"l": {
                "model": "zip", "p_nom": [1.0], "q_nom": [0.2], "v_nom": [10.0],
                "alpha_z": [0.2], "alpha_i": [0.3], "alpha_p": [0.5],
                "beta_z": [0.1], "beta_i": [0.4], "beta_p": [0.5]
            }}
        });
        validate_bmopf_json(&zip.to_string()).unwrap();
        let exponential = json!({
            "load": {"l": {
                "model": "exponential", "p_nom": [1.0], "q_nom": [0.2], "v_nom": [10.0],
                "gamma_p": [0.7], "gamma_q": [2.3]
            }}
        });
        validate_bmopf_json(&exponential.to_string()).unwrap();
    }

    #[test]
    fn rejects_conflicting_voltage_model_fields() {
        let raw = json!({
            "load": {"l": {
                "model": "zip", "p_nom": [1.0], "q_nom": [0.2], "v_nom": [10.0],
                "alpha_z": [0.2], "alpha_i": [0.3], "alpha_p": [0.5],
                "beta_z": [0.1], "beta_i": [0.4], "beta_p": [0.5],
                "gamma_p": [1.0], "gamma_q": [1.0]
            }}
        });
        let error = validate_bmopf_json(&raw.to_string()).unwrap_err();
        assert!(error.contains("exponential exponents"), "{error}");
    }

    #[test]
    fn rejects_nonfinite_or_wrong_length_voltage_model_fields() {
        let wrong_length = json!({
            "load": {"l": {
                "model": "zip", "p_nom": [1.0, 2.0], "q_nom": [0.2, 0.3], "v_nom": [10.0, 10.0],
                "alpha_z": [0.2, 0.3, 0.5], "alpha_i": [0.3], "alpha_p": [0.5],
                "beta_z": [0.1], "beta_i": [0.4], "beta_p": [0.5]
            }}
        });
        let error = validate_bmopf_json(&wrong_length.to_string()).unwrap_err();
        assert!(
            error.contains("expected one entry per branch (2)"),
            "{error}"
        );

        let nonfinite = json!({
            "load": {"l": {
                "model": "exponential", "p_nom": [1.0], "q_nom": [0.2], "v_nom": [10.0],
                "gamma_p": ["nan"], "gamma_q": [2.0]
            }}
        });
        let error = validate_bmopf_json(&nonfinite.to_string()).unwrap_err();
        assert!(error.contains("gamma_p"), "{error}");
    }

    #[test]
    fn rejects_unknown_configuration_before_wye_default() {
        let raw = json!({
            "load": {"l": {"model": "constant_power", "configuration": "NOT_A_CONNECTION"}}
        });
        let error = validate_bmopf_json(&raw.to_string()).unwrap_err();
        assert!(error.contains("default it to WYE"), "{error}");
    }

    #[test]
    fn rejects_nonobject_element_tables_instead_of_powerio_skipping_them() {
        let raw = json!({"load": [{"bus": "b", "p_nom": [2.0]}]});
        let error = validate_bmopf_json(&raw.to_string()).unwrap_err();
        assert!(error.contains("table `load` must be an object"), "{error}");
    }

    #[test]
    fn rejects_nonuniform_transformer_taps_before_first_phase_collapse() {
        let raw = json!({
            "transformer": {"wye_delta": {
                "t": {"tap_ratio": [1.0, 1.01], "bus_from": "a", "bus_to": "b"}
            }}
        });
        let error = validate_bmopf_json(&raw.to_string()).unwrap_err();
        assert!(error.contains("per-phase values"), "{error}");
    }

    #[test]
    fn accepts_two_winding_n_winding_delta_roll_for_the_primitive() {
        let raw = json!({
            "transformer": {"n_winding": {
                "t": {"windings": [{"delta_roll": 1}, {"delta_roll": -1}]}
            }}
        });
        validate_bmopf_json(&raw.to_string()).unwrap();
    }

    #[test]
    fn n_winding_accepts_ordered_split_coils_and_retained_scalars() {
        let mut raw = json!({
            "terminal_conventions":{"phase":["1","2","3"],"neutral":["4"],"earth":[]},
            "transformer":{"n_winding":{"t":{"windings":[
                {"terminal_map":["1","4"],"s_max":10000,"tap_ratio":1.025},
                {"terminal_map":["1","4"],"s_max":5000},
                {"terminal_map":["4","2"],"s_max":5000}
            ]}}}
        });
        validate_bmopf_json(&raw.to_string()).unwrap();
        for (key, value) in [
            ("s_max", json!(-1.)),
            ("s_max", json!([100.])),
            ("tap_ratio", json!([1., 1.05])),
            ("tap_ratio", json!(0.)),
            ("unsupported", json!(1.)),
            ("terminal_map", json!(["4", "4"])),
            ("terminal_map", json!(["4", 1, "2"])),
            ("terminal_map", json!(["1", "2", "3", "4"])),
        ] {
            let winding = &mut raw["transformer"]["n_winding"]["t"]["windings"][2];
            let original = winding.clone();
            winding[key] = value;
            assert!(validate_bmopf_json(&raw.to_string()).is_err(), "{raw}");
            raw["transformer"]["n_winding"]["t"]["windings"][2] = original;
        }
    }

    #[test]
    fn accepts_fixed_autotransformer_and_rejects_unknown_regulator_type() {
        let mut raw = json!({
            "transformer": {"single_phase_autotransformer": {
                "reg": {
                    "bus_from": "src", "bus_to": "reg",
                    "terminal_map_from": ["a", "n"],
                    "terminal_map_to": ["a", "n"],
                    "tap_ratio": 1.05,
                    "regulator_type": "B",
                    "r_series_from": 0.5,
                    "x_series_from": 2.0
                }
            }}
        });
        validate_bmopf_json(&raw.to_string()).unwrap();
        raw["transformer"]["single_phase_autotransformer"]["reg"]["regulator_type"] =
            json!("mystery");
        let error = validate_bmopf_json(&raw.to_string()).unwrap_err();
        assert!(error.contains("must be A or B"), "{error}");

        raw["transformer"]["single_phase_autotransformer"]["reg"]["regulator_type"] = json!("B");
        raw["transformer"]["single_phase_autotransformer"]["reg"]["r_series_from"] =
            json!("not-a-number");
        let error = validate_bmopf_json(&raw.to_string()).unwrap_err();
        assert!(error.contains("must be a finite number"), "{error}");
    }

    #[test]
    fn solves_fixed_autotransformer_snapshot_from_raw_bmopf() {
        let raw = json!({
            "name": "fixed-regulator",
            "terminal_conventions": {"phase": ["a"], "neutral": ["n"], "earth": []},
            "bus": {
                "src": {"terminal_names": ["a", "n"], "perfectly_grounded_terminals": ["n"]},
                "reg": {"terminal_names": ["a", "n"], "perfectly_grounded_terminals": ["n"]}
            },
            "voltage_source": {"source": {
                "bus": "src", "terminal_map": ["a"],
                "v_magnitude": [2400.0], "v_angle": [0.0]
            }},
            "transformer": {"single_phase_autotransformer": {"regulator": {
                "bus_from": "src", "bus_to": "reg",
                "terminal_map_from": ["a", "n"], "terminal_map_to": ["a", "n"],
                "s_rating": 500000.0, "tap_ratio": 1.05, "regulator_type": "B",
                "r_series_from": 0.0576, "x_series_from": 0.1152,
                "r_series_to": 0.0576, "x_series_to": 0.0
            }}},
            "load": {"load": {
                "bus": "reg", "terminal_map": ["a", "n"],
                "configuration": "SINGLE_PHASE", "model": "constant_power",
                "p_nom": [400000.0], "q_nom": [100000.0], "v_nom": [2400.0]
            }}
        });
        let output = solve_bmopf_json(
            &raw.to_string(),
            &McPfOptions {
                // This test checks high-precision physical quantities explicitly.
                tolerance: 1e-8,
                absolute_kcl_tolerance: 1e-6,
                relative_kcl_tolerance: 1e-8,
                ..Default::default()
            },
        )
        .unwrap();
        let result: super::super::McPfResult = serde_json::from_str(&output).unwrap();
        assert!(result.converged);
        assert_eq!(result.factorization_count, 1);
        assert!(result.physical_kcl_residual < 1e-6);
        let regulated = result
            .terminals
            .iter()
            .find(|terminal| terminal.bus == "reg" && terminal.terminal == "a")
            .unwrap();
        assert!(regulated.voltage.re.hypot(regulated.voltage.im) > 2400.0);
    }

    #[test]
    fn accepts_legacy_core_fields_powerio_places() {
        // PowerIO's magnetizing rule places and checks g_no_load/b_no_load,
        // so neither a zero nor a nonzero legacy core is refused here.
        let mut raw = json!({
            "transformer": {"single_phase": {
                "t": {"g_no_load": 0.0, "b_no_load": 0.0}
            }}
        });
        validate_bmopf_json(&raw.to_string()).unwrap();
        raw["transformer"]["single_phase"]["t"]["g_no_load"] = json!(0.01);
        validate_bmopf_json(&raw.to_string()).unwrap();
    }

    #[test]
    fn rejects_explicit_neutral_before_wye_phase_coils() {
        let raw = json!({
            "terminal_conventions": {"phase": ["a", "b", "c"], "neutral": ["n"], "earth": []},
            "transformer": {"delta_wye": {
                "t": {
                    "terminal_map_from": ["a", "b", "c"],
                    "terminal_map_to": ["n", "a", "b", "c"]
                }
            }}
        });
        let error = validate_bmopf_json(&raw.to_string()).unwrap_err();
        assert!(
            error.contains("neutral/earth terminal among phase coils"),
            "{error}"
        );
    }

    #[test]
    fn accepts_named_neutral_after_wye_phase_coils() {
        let raw = json!({
            "terminal_conventions": {"phase": ["a", "b", "c"], "neutral": ["n"], "earth": []},
            "transformer": {"delta_wye": {
                "t": {
                    "terminal_map_from": ["a", "b", "c"],
                    "terminal_map_to": ["a", "b", "c", "n"]
                }
            }}
        });
        validate_bmopf_json(&raw.to_string()).unwrap();
    }

    #[test]
    fn accepts_phase_to_phase_single_phase_and_center_tap_primary_maps() {
        let single_phase = json!({
            "terminal_conventions": {"phase": ["1", "2", "3"], "neutral": ["4"], "earth": []},
            "transformer": {"single_phase": {"t": {
                "terminal_map_from": ["1", "2"],
                "terminal_map_to": ["2", "4"]
            }}}
        });
        validate_bmopf_json(&single_phase.to_string()).unwrap();

        let center_tap = json!({
            "terminal_conventions": {"phase": ["1", "2", "3"], "neutral": ["4"], "earth": []},
            "transformer": {"center_tap": {"t": {
                "terminal_map_from": ["1", "2"],
                "terminal_map_to": ["1", "4", "2"]
            }}}
        });
        validate_bmopf_json(&center_tap.to_string()).unwrap();
    }

    #[test]
    fn rejects_malformed_center_tap_terminal_maps() {
        let mut raw = json!({
            "terminal_conventions": {"phase": ["1", "2", "3"], "neutral": ["4"], "earth": []},
            "transformer": {"center_tap": {"t": {
                "terminal_map_from": ["1", "2"],
                "terminal_map_to": ["1", "2", "4"]
            }}}
        });
        let error = validate_bmopf_json(&raw.to_string()).unwrap_err();
        assert!(error.contains("centre-tap neutral/earth"), "{error}");

        raw["transformer"]["center_tap"]["t"]["terminal_map_to"] = json!(["1", "4", "1"]);
        let error = validate_bmopf_json(&raw.to_string()).unwrap_err();
        assert!(error.contains("distinct"), "{error}");

        raw["transformer"]["center_tap"]["t"]["terminal_map_to"] = json!(["1", "4"]);
        let error = validate_bmopf_json(&raw.to_string()).unwrap_err();
        assert!(error.contains("exactly 3"), "{error}");

        // Without a declared neutral or earth the centre tap cannot be
        // identified, so a well-formed map is refused instead of being
        // lowered to an unchecked winding orientation.
        raw["transformer"]["center_tap"]["t"]["terminal_map_to"] = json!(["1", "4", "2"]);
        raw["terminal_conventions"] =
            json!({"phase": ["1", "2", "3", "4"], "neutral": [], "earth": []});
        let error = validate_bmopf_json(&raw.to_string()).unwrap_err();
        assert!(error.contains("declare a neutral or earth"), "{error}");

        raw.as_object_mut().unwrap().remove("terminal_conventions");
        let error = validate_bmopf_json(&raw.to_string()).unwrap_err();
        assert!(error.contains("declare a neutral or earth"), "{error}");
    }

    #[test]
    fn solves_phase_to_phase_center_tap_with_unbalanced_split_phase_loads() {
        // Adapted from BMOPFTools' split-phase comparison cases. The primary
        // is connected phase-to-phase and the second load uses the reversed
        // centre-to-leg-2 orientation of the anti-series half-winding.
        let raw = json!({
            "name": "phase-to-phase-center-tap",
            "terminal_conventions": {"phase": ["1", "2", "3"], "neutral": ["4"], "earth": []},
            "bus": {
                "mv": {"terminal_names": ["1", "2"]},
                "lv": {"terminal_names": ["1", "4", "2"], "perfectly_grounded_terminals": ["4"]}
            },
            "voltage_source": {"source": {
                "bus": "mv", "terminal_map": ["1", "2"],
                "v_magnitude": [5500.0, 5500.0],
                "v_angle": [0.0, std::f64::consts::PI]
            }},
            "transformer": {"center_tap": {"split": {
                "bus_from": "mv", "bus_to": "lv",
                "terminal_map_from": ["1", "2"],
                "terminal_map_to": ["1", "4", "2"],
                "v_nom_from": 11000.0, "v_nom_to": 240.0,
                "s_rating": 25000.0, "tap": 1.03,
                "r_series_from": 24.2, "x_series_from": 96.8,
                "r_series_to": 0.01152, "x_series_to": 0.04608,
                "r_neutral_to": 5.0, "x_neutral_to": 1.0,
                "no_load_shunt": {"winding": 2, "g": 0.001, "b": -0.002}
            }}},
            "load": {
                "leg-1": {
                    "bus": "lv", "terminal_map": ["1", "4"],
                    "configuration": "SINGLE_PHASE", "model": "constant_power",
                    "p_nom": [5000.0], "q_nom": [1000.0], "v_nom": [240.0]
                },
                "leg-2": {
                    "bus": "lv", "terminal_map": ["4", "2"],
                    "configuration": "SINGLE_PHASE", "model": "constant_power",
                    "p_nom": [2500.0], "q_nom": [500.0], "v_nom": [240.0]
                }
            }
        });
        let output = solve_bmopf_json(
            &raw.to_string(),
            &McPfOptions {
                // This test checks high-precision physical quantities explicitly.
                tolerance: 1e-8,
                absolute_kcl_tolerance: 1e-6,
                relative_kcl_tolerance: 1e-8,
                ..Default::default()
            },
        )
        .unwrap();
        let result: super::super::McPfResult = serde_json::from_str(&output).unwrap();
        assert!(result.converged);
        assert_eq!(result.factorization_count, 1);
        assert!(result.physical_kcl_residual < 1e-6);
        let voltage = |terminal: &str| {
            let value = result
                .terminals
                .iter()
                .find(|item| item.bus == "lv" && item.terminal == terminal)
                .unwrap()
                .voltage;
            num_complex::Complex64::new(value.re, value.im)
        };
        let leg_1 = voltage("1") - voltage("4");
        let leg_2 = voltage("4") - voltage("2");
        assert!(leg_1.re > 0.0 && leg_2.re > 0.0);
        assert!((voltage("1") + voltage("2") - 2.0 * voltage("4")).norm() > 1e-3);
    }

    #[test]
    fn solves_phase_to_phase_single_phase_transformer() {
        let raw = json!({
            "name": "phase-to-phase-single-phase-transformer",
            "terminal_conventions": {"phase": ["1", "2", "3"], "neutral": ["4"], "earth": []},
            "bus": {
                "mv": {"terminal_names": ["1", "2"]},
                "lv": {"terminal_names": ["1", "2"]}
            },
            "voltage_source": {"source": {
                "bus": "mv", "terminal_map": ["1", "2"],
                "v_magnitude": [5500.0, 5500.0],
                "v_angle": [0.0, std::f64::consts::PI]
            }},
            "transformer": {"single_phase": {"t": {
                "bus_from": "mv", "bus_to": "lv",
                "terminal_map_from": ["1", "2"],
                "terminal_map_to": ["1", "2"],
                "v_nom_from": 11000.0, "v_nom_to": 240.0,
                "s_rating": 50000.0,
                "r_series_from": 24.2, "x_series_from": 96.8,
                "r_series_to": 0.01152, "x_series_to": 0.04608
            }}},
            "load": {"load": {
                "bus": "lv", "terminal_map": ["1", "2"],
                "configuration": "SINGLE_PHASE", "model": "constant_power",
                "p_nom": [10000.0], "q_nom": [2000.0], "v_nom": [240.0]
            }}
        });
        let output = solve_bmopf_json(&raw.to_string(), &McPfOptions::default()).unwrap();
        let result: super::super::McPfResult = serde_json::from_str(&output).unwrap();
        assert!(result.converged);
        assert_eq!(result.factorization_count, 1);
        let voltage = |terminal: &str| {
            let value = result
                .terminals
                .iter()
                .find(|item| item.bus == "lv" && item.terminal == terminal)
                .unwrap()
                .voltage;
            num_complex::Complex64::new(value.re, value.im)
        };
        let secondary = voltage("1") - voltage("2");
        assert!(secondary.norm() > 200.0 && secondary.norm() < 240.0);
    }

    #[test]
    fn rejects_unnamed_explicit_wye_return_when_neutral_is_declared() {
        let raw = json!({
            "terminal_conventions": {"phase": ["a", "b", "c"], "neutral": ["n"], "earth": []},
            "transformer": {"delta_wye": {
                "t": {
                    "terminal_map_from": ["a", "b", "c"],
                    "terminal_map_to": ["a", "b", "c", "return"]
                }
            }}
        });
        let error = validate_bmopf_json(&raw.to_string()).unwrap_err();
        assert!(
            error.contains("not identified as the final neutral/earth"),
            "{error}"
        );
    }

    #[test]
    fn rejects_declared_neutral_in_the_middle_of_a_wye_load_map() {
        let raw = json!({
            "terminal_conventions": {"phase": ["a", "b", "c"], "neutral": ["n"], "earth": []},
            "load": {"l": {
                "model": "constant_power",
                "configuration": "WYE",
                "terminal_map": ["a", "n", "b", "c"],
                "p_nom": [1.0, 1.0, 1.0],
                "q_nom": [0.0, 0.0, 0.0]
            }}
        });
        let error = validate_bmopf_json(&raw.to_string()).unwrap_err();
        assert!(error.contains("load `l`"), "{error}");
        assert!(
            error.contains("neutral/earth terminal among phase coils"),
            "{error}"
        );
    }
}
