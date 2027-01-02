//! Multiconductor case import with portable electrical data and display geometry.
//! Parsing retains the PowerIO module for subsequent calculations and exports.

use powerio::{PioModule, PioValue};
use powerio_dist::{CoordinateSpace, DistGeoMeta, DistGraphEdgeKind, MulticonductorNetwork};
use tellegen::ir::deserialize_module;

/// Parse `text` in a distribution `format` (`dss`, `bmopf`, or `pmd`) and
/// return the drop-panel payload JSON (see [`ingest_dist_value`]). The format
/// token is resolved by PowerIO's universal parser; anything else, including
/// the balanced transmission formats, is an error on this viewing path.
pub fn ingest_dist(text: &str, format: &str) -> Result<String, String> {
    ingest_dist_bytes(text.as_bytes(), format)
}

/// Byte counterpart of [`ingest_dist`]. Dropped files stay byte exact until
/// the PowerIO family reader performs its strict UTF-8 decode.
pub fn ingest_dist_bytes(bytes: &[u8], format: &str) -> Result<String, String> {
    serde_json::to_string(&ingest_dist_bytes_value(bytes, format)?).map_err(|e| e.to_string())
}

pub(crate) fn ingest_dist_bytes_value(
    bytes: &[u8],
    format: &str,
) -> Result<serde_json::Value, String> {
    let (payload, module) = parse_dist_bytes(bytes, format)?;
    attach_mc_study_metadata(payload, module)
}

/// [`ingest_dist_bytes_value`] that keeps the parsed module instead of
/// serializing it: the payload carries no `module_json`.
pub(crate) fn ingest_dist_bytes_retained(
    bytes: &[u8],
    format: &str,
) -> Result<(serde_json::Value, PioModule<PioValue>), String> {
    let (payload, module) = parse_dist_bytes(bytes, format)?;
    retain_mc_study_metadata(payload, module)
}

/// Parse a distribution case and build its drop-panel payload, without the
/// retained-module fields.
fn parse_dist_bytes(
    bytes: &[u8],
    format: &str,
) -> Result<(serde_json::Value, PioModule<PioValue>), String> {
    let format = crate::source_format_id(format)?;
    // The angle bracketed name marks an anonymous in-memory source; the
    // readers take the case's own name (e.g. the OpenDSS circuit name).
    let raw_study_error = if matches!(format.as_str(), "bmopf-json" | "bmopf") {
        #[cfg(feature = "mc-pf")]
        let preflight = tellegen::validate_bmopf_json(
            std::str::from_utf8(bytes).map_err(|_| "BMOPF input is not valid UTF-8".to_owned())?,
        )
        .err();
        #[cfg(not(feature = "mc-pf"))]
        let preflight = Some(
            "MC PF support is disabled in this build; distribution input remains view-only"
                .to_owned(),
        );
        preflight
    } else {
        None
    };
    let source = powerio::Source::from_memory("<case>", bytes.to_vec())
        .map_err(|e| e.to_string())?
        .with_format(format.clone());
    let module = match powerio::parse(source.clone()) {
        Ok(module) => module,
        Err(error) if format.as_str() == "dss" => time_study(source, &error.to_string())?,
        Err(error) => return Err(error.to_string()),
    };
    let module = if let Some(reason) = raw_study_error {
        module
            .with_diagnostic(powerio::Diagnostic::new(
                powerio::DiagnosticCode::new("PARTNER.TELLEGEN.MC_PF_UNSUPPORTED")
                    .map_err(|e| e.to_string())?,
                powerio::DiagnosticSeverity::Warning,
                reason,
            ))
            .map_err(|e| e.to_string())?
    } else {
        module
    };
    let Some(network) = multiconductor_network(module.value()) else {
        return Err(format!(
            "parsed a {} value, expected a multiconductor network or calculation",
            module.value().type_name()
        ));
    };
    let payload = ingest_dist_value(network, module.diagnostics())?;
    Ok((payload, module))
}

/// Marks a network read from a time study. The code's ending keeps every power
/// flow from taking it, also after it was saved.
const TIME_STUDY: &str = "PARTNER.TELLEGEN.TIME_STUDY_UNSUPPORTED";

/// The network of an OpenDSS script that the snapshot reader refused with
/// `refusal`, if the script is a time study. Its loads are at their stated
/// power, before any profile, so it opens for viewing and time simulation and
/// not for a power flow.
pub(crate) fn time_study(
    source: powerio::Source,
    refusal: &str,
) -> Result<PioModule<PioValue>, String> {
    // Whether its controls may be left out is for the simulation to ask.
    let options = powerio::DssSimulationImportOptions::default().with_controls_off_override(true);
    let study = powerio::import_dss_sequential_simulation_with_options(source, &options)
        .map_err(|error| format!("{refusal}. It does not open as a time study either: {error}"))?;
    let mut module = PioModule::new(PioValue::MulticonductorNetwork(
        study.value().network().clone(),
    ));
    for diagnostic in study.diagnostics() {
        module = module
            .with_diagnostic(diagnostic.clone())
            .map_err(|e| e.to_string())?;
    }
    module
        .with_diagnostic(powerio::Diagnostic::new(
            powerio::DiagnosticCode::new(TIME_STUDY)
                .map_err(|e| e.to_string())?,
            powerio::DiagnosticSeverity::Warning,
            "This script is a time study. Choose Time simulation, an experimental feature, to run it.",
        ))
        .map_err(|e| e.to_string())
}

/// Parse `text` as a `.pio.json` stored module and, when it holds a
/// multiconductor network, problem instance, or solution, return the same
/// drop-panel payload [`ingest_dist`] does. A balanced value is rejected: the
/// frontend routes those to the study and network ingest paths.
pub fn ingest_dist_module(text: &str) -> Result<String, String> {
    let module = deserialize_module(text)?;
    serde_json::to_string(&ingest_dist_module_value(module)?).map_err(|e| e.to_string())
}

/// Byte counterpart of [`ingest_dist_module`]; the module reader's strict
/// UTF-8 and lineage checks apply.
pub fn ingest_dist_module_bytes(bytes: &[u8]) -> Result<String, String> {
    let text = std::str::from_utf8(bytes)
        .map_err(|_| "stored module document is not valid UTF-8".to_owned())?;
    ingest_dist_module(text)
}

pub(crate) fn ingest_dist_module_value(
    module: PioModule<PioValue>,
) -> Result<serde_json::Value, String> {
    let payload = dist_module_payload(&module)?;
    attach_mc_study_metadata(payload, module)
}

/// [`ingest_dist_module_value`] that keeps the module instead of serializing it.
pub(crate) fn ingest_dist_module_retained(
    module: PioModule<PioValue>,
) -> Result<(serde_json::Value, PioModule<PioValue>), String> {
    let payload = dist_module_payload(&module)?;
    retain_mc_study_metadata(payload, module)
}

fn dist_module_payload(module: &PioModule<PioValue>) -> Result<serde_json::Value, String> {
    let Some(network) = multiconductor_network(module.value()) else {
        return Err(format!(
            "stored module holds {}, expected a multiconductor network or calculation",
            module.value().type_name()
        ));
    };
    ingest_dist_value(network, module.diagnostics())
}

/// Retain the electrical module and report whether its physics can be calculated.
/// Unsupported source data stays recorded in diagnostics across IR reloads.
fn attach_mc_study_metadata(
    payload: serde_json::Value,
    module: PioModule<PioValue>,
) -> Result<serde_json::Value, String> {
    let mut payload = set_mc_study_capability(payload, &module)?;
    payload = crate::with_module_json(payload, module)?;
    Ok(payload)
}

/// The retained path shares capability and island inspection with the text path.
fn retain_mc_study_metadata(
    payload: serde_json::Value,
    module: PioModule<PioValue>,
) -> Result<(serde_json::Value, PioModule<PioValue>), String> {
    let payload = crate::with_module_metadata(payload, &module);
    let mut payload = set_mc_study_capability(payload, &module)?;
    payload["input_retained"] = true.into();
    Ok((payload, module))
}

fn set_mc_study_capability(
    mut payload: serde_json::Value,
    module: &PioModule<PioValue>,
) -> Result<serde_json::Value, String> {
    #[cfg(feature = "mc-pf")]
    let mut reason = tellegen::validate_mc_module(module).err();
    #[cfg(not(feature = "mc-pf"))]
    let reason = {
        let _ = module;
        Some("Multiconductor AC power flow is disabled in this build".to_owned())
    };
    #[cfg(feature = "mc-pf")]
    if reason.is_none() {
        if let Some(network) = multiconductor_network(module.value()) {
            match tellegen::mc_unpowered_islands(network) {
                Ok(islands) => {
                    let excluded = islands
                        .iter()
                        .map(|island| island.buses.len())
                        .sum::<usize>();
                    payload["mc_energized_only"] = module
                        .extensions()
                        .contains_key("tellegen.energized_network")
                        .into();
                    payload["mc_excluded_islands"] =
                        serde_json::to_value(islands).map_err(|e| e.to_string())?;
                    if excluded == network.buses().len() {
                        reason = Some("No energized network: no bus island has a voltage source. The full network remains available for inspection.".to_owned());
                    }
                }
                Err(error) => reason = Some(error),
            }
        }
    }
    #[cfg(feature = "mc-pf")]
    {
        payload["mc_fixed_controls"] = module
            .extensions()
            .contains_key(tellegen::FIXED_CONTROLS_EXTENSION)
            .into();
        payload["mc_fixed_controls_available"] =
            (reason.is_some() && tellegen::prepare_mc_fixed_controls(module).is_ok()).into();
    }
    let study = module.diagnostics().iter().find(|d| d.code() == TIME_STUDY);
    let reason = study.map(|d| d.message().to_owned()).or(reason);
    payload["mc_pf_supported"] = reason.is_none().into();
    payload["mc_pf_reason"] = serde_json::to_value(&reason).map_err(|e| e.to_string())?;
    payload["mc_pf_unavailable_reason"] = payload["mc_pf_reason"].clone();
    Ok(payload)
}

pub(crate) fn is_viewable_module_value(value: &PioValue) -> bool {
    multiconductor_network(value).is_some()
}

pub(crate) use tellegen::dist_export::network as multiconductor_network;

/// Everything the drop panel needs from one multiconductor parse: the case
/// name and element counts, total connected load and generation (kW),
/// structured PowerIO diagnostics, coordinate provenance, and the full
/// bus/terminal graph the frontend renders. `graph` is the serde
/// form of [`powerio_dist::DistGraph`]: buses carry their terminals, grounded
/// terminals, optional `xy`, and terminal attachments; edges carry their
/// kind, endpoints, per-conductor terminal pairs, and open/closed state.
fn ingest_dist_value(
    net: &MulticonductorNetwork,
    diagnostics: &[powerio::Diagnostic],
) -> Result<serde_json::Value, String> {
    let graph = net.to_graph();
    let mut graph_value = graph_with_neutral_metadata(net, &graph)?;
    add_limits_and_ratings(net, &mut graph_value);
    add_nominal_voltages(net, &mut graph_value);
    add_connections(net, &mut graph_value);

    let mut n_line = 0usize;
    let mut n_switch = 0usize;
    let mut n_transformer = 0usize;
    for edge in &graph.edges {
        match edge.kind {
            DistGraphEdgeKind::Line => n_line += 1,
            DistGraphEdgeKind::Switch => n_switch += 1,
            DistGraphEdgeKind::Transformer => n_transformer += 1,
            // `DistGraphEdgeKind` is non-exhaustive; a future kind still counts
            // in `n_edge` but not in any of the three named tallies.
            _ => {}
        }
    }

    let load_kw: f64 = graph.buses.iter().map(|b| b.load_kw).sum();
    let gen_kw: f64 = graph.buses.iter().map(|b| b.gen_kw).sum();
    let placed = graph.buses.iter().filter(|b| b.xy.is_some()).count();
    let has_coords = placed > 0;

    let coords_space = coords_space(net.geo().as_ref());
    let coords_kind = coords_kind(coords_space, has_coords);

    let payload = serde_json::json!({
        "name": net.name(),
        // Discriminates this payload from the balanced `ingest_case` shape so the
        // frontend routes it to the viewing-only multiconductor state.
        "model": "multiconductor",
        "mc_pf_enabled": cfg!(feature = "mc-pf"),
        "mc_pf_unavailable_reason": diagnostics.iter()
            .find(|d| d.code() == "PARTNER.TELLEGEN.MC_PF_UNSUPPORTED")
            .map(|d| d.message()),
        "geo_layer": powerio::dist_geo::to_dist_geo_layer(net).to_geojson(),
        "n_bus": graph.buses.len(),
        "n_edge": graph.edges.len(),
        "n_line": n_line,
        "n_switch": n_switch,
        "n_transformer": n_transformer,
        "n_load": net.loads().len(),
        "n_generator": net.generators().len(),
        "n_ibr": net.ibrs().len(),
        "n_source": net.sources().len(),
        "n_shunt": net.shunts().len(),
        // Only the BMOPF reader gives a capacitor its own type. A `.dss` or PMD
        // capacitor reads as a shunt, so the two counts do not overlap.
        "n_capacitor": net.capacitors().len(),
        "load_kw": load_kw,
        "gen_kw": gen_kw,
        "base_frequency": net.base_frequency(),
        "has_coords": has_coords,
        // How many buses carry a position; the rest fall back to the layout.
        "placed_buses": placed,
        "coords_space": coords_space,
        "coords_kind": coords_kind,
        "diagnostics": diagnostics,
        "graph": graph_value,
    });
    let typed: crate::outputs::DistributionIngest = serde_json::from_value(payload)
        .map_err(|e| format!("invalid distribution display output: {e}"))?;
    serde_json::to_value(typed).map_err(|e| e.to_string())
}

/// Add the neutral identity used by the MC Study view to PowerIO's stable
/// graph projection, by PowerIO's terminal classifier ([`neutral_terminal`]):
/// the network's BMOPF terminal conventions when declared, else `n`/`N` and
/// the fourth of exactly `1` to `4`.
fn graph_with_neutral_metadata(
    net: &MulticonductorNetwork,
    graph: &powerio_dist::DistGraph,
) -> Result<serde_json::Value, String> {
    let buses_by_id: std::collections::BTreeMap<_, _> = net
        .buses()
        .iter()
        .map(|bus| (bus.id.to_ascii_lowercase(), bus))
        .collect();
    let mut value = serde_json::to_value(graph).map_err(|e| e.to_string())?;
    let Some(buses) = value
        .get_mut("buses")
        .and_then(serde_json::Value::as_array_mut)
    else {
        return Err("PowerIO graph omitted its bus array".to_owned());
    };
    for graph_bus in buses {
        let Some(id) = graph_bus.get("id").and_then(serde_json::Value::as_str) else {
            continue;
        };
        let Some(bus) = buses_by_id.get(&id.to_ascii_lowercase()) else {
            continue;
        };
        if let Some(neutral) = neutral_terminal(net, bus) {
            graph_bus
                .as_object_mut()
                .expect("serialized graph bus is an object")
                .insert(
                    "neutral_terminal".to_owned(),
                    neutral.map_or(serde_json::Value::Null, serde_json::Value::String),
                );
        }
    }
    Ok(value)
}

/// Add declared bus voltage limits and branch ratings, which PowerIO's graph projection leaves out,
/// so the frontend can rank limit violations and loading against what the model declares. Values
/// keep PowerIO's names and units (volts, amperes, volt-amperes); nothing absent is invented.
///
/// PowerIO's phase-to-ground bounds (`v_min`/`v_max`, from BMOPF `v_min`/`v_max` or PMD
/// `vm_lb`/`vm_ub`) are stated per phase terminal, a uniform bound as one scalar. They are keyed
/// here by the terminal they bound (`v_min_by_terminal`, `v_max_by_terminal`), with the phase
/// terminals PowerIO assigned them to, so the frontend need not repeat that classification. A
/// vector whose length does not match the phase terminals is left out rather than guessed, and so
/// is a non-finite entry (no bound on that terminal).
///
/// Phase-to-phase bounds (`vpp_min`/`vpp_max`) keep PowerIO's vectors, one entry per ordered pair
/// (1,2), (2,3), (3,1) of the phase terminals (BMOPF 0.2.0). `vpp_pairs` names those pairs with
/// the phase terminals PowerIO assigned, for a bus with two or three of them; the schema states no
/// order for more.
fn add_limits_and_ratings(net: &MulticonductorNetwork, graph: &mut serde_json::Value) {
    use serde_json::{json, Map, Value};
    let buses: std::collections::BTreeMap<_, _> = net
        .buses()
        .iter()
        .map(|bus| (bus.id.to_ascii_lowercase(), bus))
        .collect();
    let conventions = net.terminal_conventions();
    let to_ground =
        |bus: &powerio_dist::DistBus, scalar: Option<f64>, phases: &Option<Vec<f64>>| {
            let indices = bus.phase_indices(conventions);
            let per_phase = match (scalar, phases) {
                (Some(volts), _) => vec![volts; indices.len()],
                (None, Some(values)) if values.len() == indices.len() => values.clone(),
                _ => return None,
            };
            let by_terminal: Map<String, Value> = indices
                .iter()
                .zip(per_phase)
                .filter(|(_, volts)| volts.is_finite())
                .map(|(&i, volts)| (bus.terminals[i].clone(), json!(volts)))
                .collect();
            (!by_terminal.is_empty()).then_some(Value::Object(by_terminal))
        };
    let phase_pairs = |bus: &powerio_dist::DistBus| {
        let phases: Vec<&String> = bus
            .phase_indices(conventions)
            .into_iter()
            .map(|i| &bus.terminals[i])
            .collect();
        let order: &[(usize, usize)] = match phases.len() {
            2 => &[(0, 1)],
            3 => &[(0, 1), (1, 2), (2, 0)],
            _ => return None,
        };
        Some(json!(order
            .iter()
            .map(|&(i, j)| [phases[i], phases[j]])
            .collect::<Vec<_>>()))
    };
    if let Some(graph_buses) = graph.get_mut("buses").and_then(Value::as_array_mut) {
        for graph_bus in graph_buses {
            let Some(bus) = graph_bus
                .get("id")
                .and_then(Value::as_str)
                .and_then(|id| buses.get(&id.to_ascii_lowercase()))
            else {
                continue;
            };
            let mut limits = Map::new();
            for (name, value) in [
                ("vpn_min", &bus.vpn_min),
                ("vpn_max", &bus.vpn_max),
                ("vpp_min", &bus.vpp_min),
                ("vpp_max", &bus.vpp_max),
            ] {
                if let Some(values) = value {
                    limits.insert(name.to_owned(), json!(values));
                }
            }
            if bus.vpp_min.is_some() || bus.vpp_max.is_some() {
                if let Some(pairs) = phase_pairs(bus) {
                    limits.insert("vpp_pairs".to_owned(), pairs);
                }
            }
            for (name, scalar, phases) in [
                ("v_min_by_terminal", bus.v_min, &bus.v_min_phase),
                ("v_max_by_terminal", bus.v_max, &bus.v_max_phase),
            ] {
                if let Some(by_terminal) = to_ground(bus, scalar, phases) {
                    limits.insert(name.to_owned(), by_terminal);
                }
            }
            // Sequence-component and neutral-to-ground bounds, as PowerIO states them. The overview
            // does not rank these, but carrying them keeps it from calling such a case unbounded.
            for (name, value) in [
                ("vpos_min", bus.vpos_min),
                ("vpos_max", bus.vpos_max),
                ("vneg_max", bus.vneg_max),
                ("vzero_max", bus.vzero_max),
                ("vn_max", bus.vn_max),
            ] {
                if let Some(volts) = value.filter(|v| v.is_finite()) {
                    limits.insert(name.to_owned(), json!(volts));
                }
            }
            if !limits.is_empty() {
                graph_bus["voltage_limits"] = Value::Object(limits);
            }
        }
    }
    // Index each element family once by name; `first` keeps the first of any duplicate names, as a
    // linear search would.
    fn first<T>(items: &[T], name: impl Fn(&T) -> &str) -> std::collections::HashMap<String, &T> {
        let mut index = std::collections::HashMap::with_capacity(items.len());
        for item in items {
            index.entry(name(item).to_ascii_lowercase()).or_insert(item);
        }
        index
    }
    let lines = first(net.lines(), |line| &line.name);
    let switches = first(net.switches(), |switch| &switch.name);
    let transformers = first(net.transformers(), |t| &t.name);
    let graph_bus_ids: std::collections::HashMap<String, String> = graph
        .get("buses")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|bus| bus.get("id").and_then(Value::as_str))
        .map(|id| (id.to_ascii_lowercase(), id.to_owned()))
        .collect();
    let line_rating = |line: &&powerio_dist::DistLine| {
        line.i_max.clone().or_else(|| {
            net.linecode(&line.linecode)
                .and_then(|code| code.i_max.clone())
        })
    };
    let Some(edges) = graph.get_mut("edges").and_then(Value::as_array_mut) else {
        return;
    };
    for edge in edges {
        let (Some(kind), Some(id)) = (
            edge.get("kind").and_then(Value::as_str),
            edge.get("id")
                .and_then(Value::as_str)
                .map(str::to_ascii_lowercase),
        ) else {
            continue;
        };
        let rating = match kind {
            "line" => lines
                .get(&id)
                .and_then(line_rating)
                .map(|amps| json!({ "i_max": amps })),
            "switch" => switches
                .get(&id)
                .and_then(|switch| switch.i_max.clone())
                .map(|amps| json!({ "i_max": amps })),
            // A transformer projects to one edge per winding pair, so its rating is stated for the
            // whole transformer: the largest winding rating at each bus it connects, and every edge
            // of the transformer carries the same one. Windings that share a bus (the two halves of
            // a centre tap) are each declared at the full nameplate, so they are not summed.
            "transformer" => transformers.get(&id).and_then(|t| {
                let mut by_bus = Map::new();
                for winding in &t.windings {
                    if winding.s_rating <= 0.0 {
                        continue;
                    }
                    let lower = winding.bus.to_ascii_lowercase();
                    let bus = graph_bus_ids.get(&lower).cloned().unwrap_or(lower);
                    let largest = by_bus.get(&bus).and_then(Value::as_f64).unwrap_or(0.0);
                    by_bus.insert(bus, json!(largest.max(winding.s_rating)));
                }
                (!by_bus.is_empty()).then(|| json!({ "s_rating_by_bus": by_bus }))
            }),
            _ => None,
        };
        if let Some(rating) = rating {
            edge["rating"] = rating;
        }
    }
}

/// Add the declared rated voltage of each bus's voltage zone (PowerIO's zones,
/// `calc_voltage_zone_labels`: buses joined by lines and closed switches), so the frontend can
/// tell voltage levels apart before any solve. A transformer winding declares its rating (line to
/// line for a polyphase winding, its own for a single-phase one) and a source its line-to-line base
/// over its phase terminals (`VoltageSource::calc_line_to_line_voltage` in its positive
/// sequence form, PowerIO's one source base); the largest declared value in a zone wins. A level for display and grouping, not a base
/// for calculation. A network PowerIO cannot zone (a line naming an undeclared bus) gets none.
fn add_nominal_voltages(net: &MulticonductorNetwork, graph: &mut serde_json::Value) {
    use serde_json::{json, Value};
    let Ok(zones) = powerio_dist::voltage_zones::calc_voltage_zone_labels(
        net,
        powerio_dist::voltage_zones::ZoneSwitches::Closed,
    ) else {
        return;
    };
    let row_of: std::collections::HashMap<String, usize> = net
        .buses()
        .iter()
        .enumerate()
        .map(|(row, bus)| (bus.id.to_ascii_lowercase(), row))
        .collect();
    let mut nominal: std::collections::HashMap<usize, f64> = std::collections::HashMap::new();
    let mut note = |bus: &str, volts: Option<f64>| {
        let (Some(&row), Some(volts)) = (row_of.get(&bus.to_ascii_lowercase()), volts) else {
            return;
        };
        if volts.is_finite() && volts > 0.0 {
            let entry = nominal.entry(zones[row]).or_insert(0.0);
            *entry = entry.max(volts);
        }
    };
    for t in net.transformers() {
        for w in &t.windings {
            note(&w.bus, Some(w.v_ref));
        }
    }
    let conventions = net.terminal_conventions();
    for vs in net.sources() {
        let Some(bus) = net.bus(&vs.bus) else {
            continue;
        };
        let phases: Vec<usize> = vs
            .terminal_map
            .iter()
            .enumerate()
            .filter(|(_, terminal)| {
                bus.terminal_role(terminal, conventions) == powerio_dist::TerminalRole::Phase
            })
            .map(|(position, _)| position)
            .collect();
        note(
            &vs.bus,
            vs.calc_line_to_line_voltage(
                &phases,
                powerio_dist::sequence::LineVoltageForm::PositiveSequence,
            ),
        );
    }
    let Some(buses) = graph.get_mut("buses").and_then(Value::as_array_mut) else {
        return;
    };
    for bus in buses {
        let volts = bus
            .get("id")
            .and_then(Value::as_str)
            .and_then(|id| row_of.get(&id.to_ascii_lowercase()))
            .and_then(|&row| nominal.get(&zones[row]).copied());
        if let Some(volts) = volts {
            bus["nominal_voltage"] = json!(volts);
        }
    }
}

/// Add how equipment connects, which PowerIO's graph projection reduces to which terminals an
/// attachment touches: each attachment's terminals in its own order and its connection (wye, delta
/// or single-phase; an IBR's topology), and each transformer's windings (bus, wye or delta,
/// terminals, rating). Every edge of a multi-winding transformer carries all its windings.
fn add_connections(net: &MulticonductorNetwork, graph: &mut serde_json::Value) {
    use powerio_dist::{Configuration, DistWindingConn, IbrTopology};
    use serde_json::{json, Value};
    let configuration = |c: &Configuration| match c {
        Configuration::Wye => "wye",
        Configuration::Delta => "delta",
        Configuration::SinglePhase => "single_phase",
        _ => "other",
    };
    let mut by_bus: std::collections::HashMap<String, Vec<Value>> =
        std::collections::HashMap::new();
    let mut add = |bus: &str, item: Value| {
        by_bus
            .entry(bus.to_ascii_lowercase())
            .or_default()
            .push(item);
    };
    for l in net.loads() {
        add(
            &l.bus,
            json!({ "kind": "load", "id": l.name, "terminals": l.terminal_map,
                    "connection": configuration(&l.configuration) }),
        );
    }
    for g in net.generators() {
        add(
            &g.bus,
            json!({ "kind": "generator", "id": g.name, "terminals": g.terminal_map,
                    "connection": configuration(&g.configuration) }),
        );
    }
    for i in net.ibrs() {
        let topology = match i.topology {
            IbrTopology::SinglePhase => "single_phase",
            IbrTopology::ThreeLeg => "three_leg",
            IbrTopology::FourLeg => "four_leg",
            _ => "other",
        };
        add(
            &i.bus,
            json!({ "kind": "ibr", "id": i.name, "terminals": i.terminal_map,
                    "connection": topology }),
        );
    }
    for sh in net.shunts() {
        add(
            &sh.bus,
            json!({ "kind": "shunt", "id": sh.name, "terminals": sh.terminal_map }),
        );
    }
    // PowerIO's graph projects a rated capacitor bank as a shunt attachment, so it is listed here
    // too: the frontend draws from this list whenever a bus has one, and would otherwise drop it.
    for c in net.capacitors() {
        add(
            &c.bus,
            json!({ "kind": "shunt", "id": c.name, "terminals": c.terminal_map,
                    "connection": configuration(&c.configuration) }),
        );
    }
    for vs in net.sources() {
        add(
            &vs.bus,
            json!({ "kind": "source", "id": vs.name, "terminals": vs.terminal_map }),
        );
    }
    if let Some(buses) = graph.get_mut("buses").and_then(Value::as_array_mut) {
        for bus in buses {
            let items = bus
                .get("id")
                .and_then(Value::as_str)
                .and_then(|id| by_bus.remove(&id.to_ascii_lowercase()));
            if let Some(items) = items {
                bus["attachments"] = Value::Array(items);
            }
        }
    }
    let mut windings: std::collections::HashMap<String, Value> = std::collections::HashMap::new();
    for t in net.transformers() {
        let list: Vec<Value> = t
            .windings
            .iter()
            .map(|w| {
                json!({
                    "bus": w.bus,
                    "connection": match w.conn { DistWindingConn::Wye => "wye", DistWindingConn::Delta => "delta", _ => "other" },
                    "terminals": w.terminal_map,
                    "v_ref": w.v_ref,
                    "s_rating": w.s_rating,
                })
            })
            .collect();
        windings
            .entry(t.name.to_ascii_lowercase())
            .or_insert(Value::Array(list));
    }
    if let Some(edges) = graph.get_mut("edges").and_then(Value::as_array_mut) {
        for edge in edges {
            if edge.get("kind").and_then(Value::as_str) != Some("transformer") {
                continue;
            }
            let list = edge
                .get("id")
                .and_then(Value::as_str)
                .and_then(|id| windings.get(&id.to_ascii_lowercase()))
                .cloned();
            if let Some(list) = list {
                edge["windings"] = list;
            }
        }
    }
}

/// The bus's neutral by PowerIO's one terminal classifier
/// (`DistBus::neutral_indices` over the network's terminal conventions):
/// `Some(Some(name))` for exactly one neutral, `Some(None)` when the
/// conventions declare neutrals but none or several are on this bus (or the
/// classifier finds several), and `None` when nothing names one.
fn neutral_terminal(
    net: &MulticonductorNetwork,
    bus: &powerio_dist::DistBus,
) -> Option<Option<String>> {
    let conventions = net.terminal_conventions();
    match bus.neutral_indices(conventions).as_slice() {
        [one] => Some(Some(bus.terminals[*one].clone())),
        [] if conventions.is_none_or(|value| value.get("neutral").is_none()) => None,
        _ => Some(None),
    }
}

/// The network's declared coordinate space as a stable snake-case token. `none`
/// when the network declared no space at all.
fn coords_space(geo: Option<&DistGeoMeta>) -> &'static str {
    match geo.map(|g| &g.space) {
        Some(CoordinateSpace::Geographic { .. }) => "geographic",
        Some(CoordinateSpace::Projected { .. }) => "projected",
        Some(CoordinateSpace::Diagram { .. }) => "diagram",
        Some(CoordinateSpace::Unknown) => "unknown",
        None => "none",
        // `CoordinateSpace` is non-exhaustive; treat any future space as
        // planar (not directly mappable), which `coords_kind` handles.
        Some(_) => "unknown",
    }
}

/// The frontend placement hint. `geographic` positions are longitude/latitude
/// and drop straight onto the map; `planar` positions carry a shape but no
/// earth referent, so the frontend fits them into a box at a placement center;
/// `synthetic` has no usable positions and falls back to the force layout.
fn coords_kind(space: &str, has_coords: bool) -> &'static str {
    if !has_coords {
        return "synthetic";
    }
    if space == "geographic" {
        "geographic"
    } else {
        "planar"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    /// A three-bus three-phase feeder: source, a line to a load bus, and a
    /// transformer to a secondary. No coordinates, so the frontend lays it out
    /// synthetically.
    const MICRO_DSS: &str = include_str!("../tests/fixtures/dist/micro.dss");

    /// A minimal BMOPF network with geographic bus coordinates, one line, one
    /// load, and a voltage source.
    const MICRO_BMOPF: &str = include_str!("../tests/fixtures/dist/micro_bmopf.json");

    /// A minimal PMD ENGINEERING document (one bus), recognized by its
    /// `data_model` marker.
    const MICRO_PMD: &str = include_str!("../tests/fixtures/dist/micro_pmd.json");

    fn parse(out: &str) -> Value {
        serde_json::from_str(out).expect("ingest output is JSON")
    }

    #[cfg(feature = "mc-pf")]
    const PF_BMOPF: &str =
        include_str!("../../tellegen/tests/data/mc_pf/oracle_inputs/pf_1ph_line.json");

    #[test]
    #[cfg(feature = "mc-pf")]
    fn retained_ingest_reports_the_serialized_payload_and_solves_identically() {
        for (text, format) in [
            (PF_BMOPF, "bmopf-json"),
            (MICRO_BMOPF, "bmopf"),
            (MICRO_DSS, "dss"),
        ] {
            let mut expected = parse(&ingest_dist(text, format).unwrap());
            let module_json = expected
                .as_object_mut()
                .unwrap()
                .remove("module_json")
                .expect("serialized payload carries module_json");
            let (mut retained, module) =
                ingest_dist_bytes_retained(text.as_bytes(), format).unwrap();
            assert!(retained.get("module_json").is_none(), "{format}");
            assert_eq!(retained["input_retained"], true, "{format}");
            retained.as_object_mut().unwrap().remove("input_retained");
            // Counts, graph, diagnostics, and the capability decision agree.
            assert_eq!(retained, expected, "{format}");
            if expected["mc_pf_supported"] != true {
                continue;
            }
            // Retained and serialized inputs must make the same solver
            // decision and, when accepted, produce identical voltages.
            let options = tellegen::McPfOptions::default();
            let kept = tellegen::McPfSession::from_module(&module, options);
            let read =
                tellegen::McPfSession::from_module_json(module_json.as_str().unwrap(), options);
            match (kept, read) {
                (Ok(kept), Ok(read)) => {
                    assert_eq!(kept.terminal_ids(), read.terminal_ids(), "{format}");
                    assert_eq!(
                        kept.terminal_voltages(),
                        read.terminal_voltages(),
                        "{format}"
                    );
                }
                (Err(kept), Err(read)) => assert_eq!(kept, read, "{format}"),
                (kept, read) => panic!("{format}: {:?} vs {:?}", kept.err(), read.err()),
            }
        }
    }

    #[test]
    #[cfg(feature = "mc-pf")]
    fn fixed_settings_are_explicit_and_survive_reload() {
        let source = "new circuit.test basekv=11\nnew transformer.t phases=3 windings=2 buses=[sourcebus load] conns=[wye wye] kvs=[11 .4] kvas=[100 100] taps=[1 1.025] xhl=4\nnew load.l bus1=load phases=3 kv=.4 kw=10 kvar=2\nnew regcontrol.r transformer=t winding=2 vreg=120 band=2 ptratio=1\n";
        let original = parse(&ingest_dist(source, "dss").unwrap());
        assert_eq!(original["mc_pf_supported"], false);
        assert_eq!(original["mc_fixed_controls_available"], true);
        assert_eq!(original["mc_fixed_controls"], false);
        let module =
            tellegen::ir::deserialize_module(original["module_json"].as_str().unwrap()).unwrap();
        let fixed = tellegen::prepare_mc_fixed_controls(&module).unwrap();
        let saved = tellegen::ir::serialize_module(&fixed).unwrap();
        let reloaded = parse(&ingest_dist_module(&saved).unwrap());
        assert_eq!(reloaded["mc_pf_supported"], true);
        assert_eq!(reloaded["mc_fixed_controls_available"], false);
        assert_eq!(reloaded["mc_fixed_controls"], true);
        let invalid =
            parse(&ingest_dist(&format!("{source}\nredirect absent.dss"), "dss").unwrap());
        assert_eq!(invalid["mc_fixed_controls_available"], false);
    }

    #[test]
    #[cfg(feature = "mc-pf")]
    fn imported_case_solves_after_geographic_attachment_and_ir_reload() {
        let payload = parse(&ingest_dist(PF_BMOPF, "bmopf-json").unwrap());
        let module = payload["module_json"].as_str().unwrap();
        let options = tellegen::McPfOptions::default();
        let before: tellegen::McPfResult =
            serde_json::from_str(&tellegen::solve_mc_module_json(module, &options).unwrap())
                .unwrap();
        let layer = serde_json::json!({
            "type": "FeatureCollection", "features": [
                {"type": "Feature", "properties": {"bus": "src"},
                 "geometry": {"type": "Point", "coordinates": [-83.9, 35.9]}},
                {"type": "Feature", "properties": {"bus": "lb"},
                 "geometry": {"type": "Point", "coordinates": [-83.8, 35.8]}},
                {"type": "Feature", "properties": {"bus_from": "src", "bus_to": "lb"},
                 "geometry": {"type": "LineString", "coordinates": [[-83.9, 35.9], [-83.85, 35.87], [-83.8, 35.8]]}}
            ]
        });
        let updated = parse(&crate::geo::apply_geo_impl(module, &layer.to_string()).unwrap());
        assert_eq!(updated["report"]["matched_buses"], 2);
        assert_eq!(updated["report"]["matched_branches"], 1);
        assert_eq!(updated["coords_kind"], "geographic");
        let saved = updated["module_json"].as_str().unwrap();
        let reloaded = parse(&ingest_dist_module(saved).unwrap());
        assert_eq!(reloaded["graph"], updated["graph"]);
        assert_eq!(reloaded["geo_layer"], updated["geo_layer"]);
        let after: tellegen::McPfResult =
            serde_json::from_str(&tellegen::solve_mc_module_json(saved, &options).unwrap())
                .unwrap();
        assert_eq!(
            serde_json::to_value(before).unwrap(),
            serde_json::to_value(after).unwrap()
        );
        assert!(crate::geo::extract_geo_impl(saved)
            .unwrap()
            .contains("-83.85"));
    }

    #[test]
    #[cfg(feature = "mc-pf")]
    fn unsupported_source_physics_remains_explicit_after_ir_reload() {
        let mut raw: Value = serde_json::from_str(PF_BMOPF).unwrap();
        raw["voltage_source"]["source"]["r1"] = serde_json::json!(0.1);
        let payload = parse(&ingest_dist(&raw.to_string(), "bmopf-json").unwrap());
        assert!(payload["mc_pf_unavailable_reason"]
            .as_str()
            .unwrap()
            .contains("finite impedance"));
        let saved = payload["module_json"].as_str().unwrap();
        assert!(
            tellegen::solve_mc_module_json(saved, &tellegen::McPfOptions::default())
                .unwrap_err()
                .contains("MC_PF_UNSUPPORTED")
        );
        assert_eq!(
            parse(&ingest_dist_module(saved).unwrap())["mc_pf_unavailable_reason"],
            payload["mc_pf_unavailable_reason"]
        );
    }

    #[test]
    fn dss_feeder_reports_counts_graph_and_synthetic_coords() {
        let v = parse(&ingest_dist(MICRO_DSS, "dss").expect("ingest micro dss"));

        assert_eq!(v["model"], "multiconductor");
        assert_eq!(v["name"], "micro");
        // sourcebus, loadbus, secondary, and the internal bus behind the
        // circuit's source impedance. PowerIO reads the Vsource as an EMF on
        // that bus and a series impedance line to sourcebus.
        assert_eq!(v["n_bus"].as_u64().unwrap(), 4);
        assert_eq!(v["n_line"].as_u64().unwrap(), 2);
        assert_eq!(v["n_transformer"].as_u64().unwrap(), 1);
        assert_eq!(v["n_load"].as_u64().unwrap(), 2);
        assert_eq!(v["n_source"].as_u64().unwrap(), 1);
        // 500 kW + 120 kW of connected load.
        assert!((v["load_kw"].as_f64().unwrap() - 620.0).abs() < 1.0);

        // No coordinates in the file, so the frontend lays it out.
        assert!(!v["has_coords"].as_bool().unwrap());
        assert_eq!(v["coords_kind"], "synthetic");

        // The graph carries buses with terminals and edges with endpoints.
        let buses = v["graph"]["buses"].as_array().unwrap();
        assert_eq!(buses.len(), 4);
        assert!(buses
            .iter()
            .all(|b| !b["terminals"].as_array().unwrap().is_empty()));
        let source_bus = buses.iter().find(|b| b["has_source"] == true).unwrap();
        assert_ne!(source_bus["id"], "sourcebus");
        let edges = v["graph"]["edges"].as_array().unwrap();
        assert!(edges.iter().any(|e| e["kind"] == "line"
            && e["from"] == source_bus["id"]
            && e["to"] == "sourcebus"));
        assert!(edges.iter().any(|e| e["kind"] == "line"));
        assert!(edges.iter().any(|e| e["kind"] == "transformer"));
        // Every edge names two buses that exist in the graph.
        let ids: Vec<&str> = buses.iter().map(|b| b["id"].as_str().unwrap()).collect();
        for e in edges {
            assert!(ids
                .iter()
                .any(|id| id.eq_ignore_ascii_case(e["from"].as_str().unwrap())));
            assert!(ids
                .iter()
                .any(|id| id.eq_ignore_ascii_case(e["to"].as_str().unwrap())));
        }
        #[cfg(feature = "mc-pf")]
        {
            assert_eq!(v["mc_pf_supported"], true);
            let module = v["module_json"].as_str().unwrap();
            tellegen::validate_mc_module_json(module).unwrap();
            let result: tellegen::McPfResult = serde_json::from_str(
                &tellegen::solve_mc_module_json(module, &Default::default()).unwrap(),
            )
            .unwrap();
            assert!(result.converged);
            assert!(result.scaled_kcl_residual <= 1.0);
        }
    }

    #[cfg(feature = "mc-pf")]
    #[test]
    fn retained_energized_input_preserves_full_network_edits_and_result_provenance() {
        let mut raw: Value = serde_json::from_str(PF_BMOPF).unwrap();
        raw["bus"]["unpowered"] = raw["bus"]["lb"].clone();
        let text = raw.to_string();
        let (payload, module) = ingest_dist_bytes_retained(text.as_bytes(), "bmopf").unwrap();
        assert!(payload.get("module_json").is_none());
        assert_eq!(payload["mc_energized_only"], false);
        assert_eq!(payload["mc_excluded_islands"][0]["buses"][0], "unpowered");
        let original = crate::McInput::retain(module);
        let mut prepared = original.prepare_energized().ok().unwrap();
        let metadata: Value = serde_json::from_str(&prepared.take_payload()).unwrap();
        assert!(metadata.get("module_json").is_none());
        assert_eq!(metadata["network_scope"]["excluded_bus_count"], 1);
        let input = prepared.take_input().unwrap();
        assert!(!original
            .0
            .extensions()
            .contains_key("tellegen.energized_network"));
        let mut session = tellegen::McPfSession::from_module(&input.0, Default::default()).unwrap();
        let mut edit = session.load_branches()[0].clone();
        edit.p_w *= 0.9;
        session
            .replace_load_powers(&[tellegen::McLoadPowerEdit {
                load: edit.load,
                branch: edit.branch,
                p_w: edit.p_w,
                q_var: edit.q_var,
            }])
            .unwrap();
        let kept = session.input_module().unwrap();
        let PioValue::MulticonductorNetwork(full) = kept.value() else {
            panic!("full input required")
        };
        assert_eq!(full.buses().len(), 3);
        let rerun = tellegen::McPfSession::from_module(&kept, Default::default()).unwrap();
        let result = rerun.build_result().unwrap();
        let tables = rerun.result_tables().unwrap();
        assert_eq!(tables, tellegen::McPfResultTables::from_result(&result));
        assert_eq!(tables.network_scope.as_ref().unwrap().excluded_bus_count, 1);
        assert!(result.terminals.iter().all(|t| t.bus != "unpowered"));
        let mut buffers = crate::McPfResultBuffers::pack(tables);
        let packed: Value = serde_json::from_str(&buffers.metadata()).unwrap();
        assert_eq!(packed["network_scope"], metadata["network_scope"]);
        assert_eq!(packed["excluded_islands"], metadata["excluded_islands"]);
        let saved = rerun
            .snapshot("retained", "Retained energized study")
            .unwrap();
        let replay =
            tellegen::replay_mc_study_json(&serde_json::to_string(&saved).unwrap()).unwrap();
        let replay: Value = serde_json::from_str(&replay).unwrap();
        assert_eq!(replay["result"]["network_scope"], metadata["network_scope"]);
        assert!(!buffers.take_indices().is_empty());
    }

    #[cfg(feature = "mc-pf")]
    #[test]
    fn energized_import_retains_full_graph_and_rejects_malformed_selection_metadata() {
        let mut raw: Value = serde_json::from_str(MICRO_BMOPF).unwrap();
        raw["bus"]["unpowered"] = raw["bus"]["load_bus"].clone();
        let imported = parse(&ingest_dist(&raw.to_string(), "bmopf").unwrap());
        assert_eq!(imported["mc_pf_supported"], true);
        assert_eq!(imported["mc_energized_only"], false);
        assert_eq!(imported["mc_excluded_islands"][0]["buses"][0], "unpowered");
        assert_eq!(imported["graph"]["buses"].as_array().unwrap().len(), 3);
        let original = deserialize_module(imported["module_json"].as_str().unwrap()).unwrap();
        assert!(!original
            .extensions()
            .contains_key("tellegen.energized_network"));
        let prepared: Value = serde_json::from_str(
            &tellegen::prepare_mc_energized_network_json(imported["module_json"].as_str().unwrap())
                .unwrap(),
        )
        .unwrap();
        let text = prepared["module_json"].as_str().unwrap();
        let reimported = parse(&ingest_dist_module(text).unwrap());
        assert_eq!(reimported["n_bus"], 3);
        assert_eq!(reimported["mc_energized_only"], true);
        assert_eq!(
            reimported["mc_excluded_islands"][0]["buses"][0],
            "unpowered"
        );
        let mut module = deserialize_module(text).unwrap();
        module
            .insert_extension(
                "tellegen.energized_network",
                serde_json::json!({"invalid": true}),
            )
            .unwrap();
        let invalid = ingest_dist_module_value(module).unwrap();
        assert_eq!(invalid["mc_pf_supported"], false);
        assert!(invalid["mc_excluded_islands"].is_null());
    }

    #[cfg(feature = "mc-pf")]
    #[test]
    fn import_detects_source_coverage_without_selecting_or_solving() {
        let covered = parse(&ingest_dist(MICRO_BMOPF, "bmopf").unwrap());
        assert_eq!(covered["mc_pf_supported"], true);
        assert_eq!(covered["mc_excluded_islands"], serde_json::json!([]));
        assert_eq!(covered["mc_energized_only"], false);

        let mut raw: Value = serde_json::from_str(MICRO_BMOPF).unwrap();
        raw["voltage_source"] = serde_json::json!({});
        let unpowered = parse(&ingest_dist(&raw.to_string(), "bmopf").unwrap());
        assert_eq!(unpowered["n_bus"], 2);
        assert_eq!(unpowered["mc_pf_supported"], false);
        assert_eq!(unpowered["mc_energized_only"], false);
        assert!(unpowered["mc_pf_reason"]
            .as_str()
            .unwrap()
            .contains("No energized network"));
        assert_eq!(
            unpowered["mc_excluded_islands"].as_array().unwrap().len(),
            1
        );
        assert_eq!(
            unpowered["mc_excluded_islands"][0]["buses"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
    }

    #[cfg(feature = "mc-pf")]
    #[test]
    fn missing_linecode_stays_viewable_but_cannot_be_a_study() {
        let mut raw: Value = serde_json::from_str(MICRO_BMOPF).unwrap();
        raw.as_object_mut().unwrap().remove("linecode");
        let imported = parse(&ingest_dist(&raw.to_string(), "bmopf").unwrap());
        assert_eq!(imported["n_bus"], 2);
        assert_eq!(imported["n_line"], 1);
        assert_eq!(imported["mc_pf_supported"], false);
        let reason = imported["mc_pf_reason"].as_str().unwrap();
        assert!(reason.contains("linecode"), "{reason}");
        assert!(tellegen::solve_mc_module_json(
            imported["module_json"].as_str().unwrap(),
            &Default::default(),
        )
        .is_err());
    }

    #[test]
    fn bmopf_reports_geographic_coords_and_terminal_attachments() {
        let v = parse(&ingest_dist(MICRO_BMOPF, "bmopf").expect("ingest micro bmopf"));

        assert_eq!(v["model"], "multiconductor");
        assert_eq!(v["name"], "micro-bmopf");
        assert_eq!(v["n_bus"].as_u64().unwrap(), 2);
        assert_eq!(v["n_line"].as_u64().unwrap(), 1);
        assert_eq!(v["n_source"].as_u64().unwrap(), 1);
        assert_eq!(v["n_load"].as_u64().unwrap(), 1);

        // Geographic longitude/latitude ride straight onto the map.
        assert!(v["has_coords"].as_bool().unwrap());
        assert_eq!(v["coords_space"], "geographic");
        assert_eq!(v["coords_kind"], "geographic");
        assert_eq!(v["placed_buses"].as_u64().unwrap(), 2);

        let buses = v["graph"]["buses"].as_array().unwrap();
        let src = buses
            .iter()
            .find(|b| b["id"].as_str().unwrap().eq_ignore_ascii_case("src"))
            .expect("src bus");
        // xy is [x, y] = [lon, lat].
        let xy = src["xy"].as_array().unwrap();
        assert!((xy[0].as_f64().unwrap() - (-83.92)).abs() < 1e-6);
        assert!((xy[1].as_f64().unwrap() - 35.96).abs() < 1e-6);

        // The source and the load badge their bus at their terminals.
        let load_bus = buses
            .iter()
            .find(|b| b["id"].as_str().unwrap() == "load_bus")
            .expect("load bus");
        let attachments = &load_bus["terminal_attachments"];
        let kinds: Vec<&str> = attachments
            .as_object()
            .unwrap()
            .values()
            .flat_map(|v| v.as_array().unwrap())
            .map(|a| a["kind"].as_str().unwrap())
            .collect();
        assert!(
            kinds.contains(&"load"),
            "load attachment present: {kinds:?}"
        );
        #[cfg(feature = "mc-pf")]
        {
            assert_eq!(v["mc_pf_supported"], true);
            assert!(!v["module_json"].as_str().unwrap().is_empty());
            assert!(v["mc_pf_reason"].is_null());
        }
    }

    #[test]
    fn bmopf_preserves_explicit_custom_neutral_terminal_in_each_bus_graph_node() {
        let mut raw: Value = serde_json::from_str(MICRO_BMOPF).expect("fixture JSON");
        raw["terminal_conventions"] = serde_json::json!({
            "phase": ["1", "2", "3"],
            "neutral": ["return"],
            "earth": []
        });
        for bus in raw["bus"].as_object_mut().unwrap().values_mut() {
            let terminals = bus["terminal_names"].as_array_mut().unwrap();
            terminals[3] = Value::String("return".to_owned());
            bus["perfectly_grounded_terminals"] = serde_json::json!(["return"]);
        }
        let value = parse(&ingest_dist(&raw.to_string(), "bmopf").expect("custom neutral"));
        for bus in value["graph"]["buses"].as_array().unwrap() {
            assert_eq!(bus["neutral_terminal"], "return");
        }
    }

    #[cfg(feature = "mc-pf")]
    #[test]
    fn bmopf_preflight_failure_retains_module_with_unsupported_diagnostic() {
        let mut raw: Value = serde_json::from_str(MICRO_BMOPF).expect("fixture JSON");
        raw["load"]["ld1"]["model"] = Value::String("mystery_model".to_owned());
        let v = parse(&ingest_dist(&raw.to_string(), "bmopf").expect("view malformed load"));
        assert_eq!(v["model"], "multiconductor");
        assert_eq!(v["mc_pf_supported"], false);
        assert!(tellegen::validate_mc_module_json(v["module_json"].as_str().unwrap()).is_err());
        assert!(v["mc_pf_reason"].as_str().unwrap().contains("model"));
    }

    #[test]
    fn graph_carries_declared_voltage_limits_and_ratings_only_when_present() {
        let mut raw: Value = serde_json::from_str(MICRO_BMOPF).expect("fixture JSON");
        raw["bus"]["load_bus"]["vpn_min"] = serde_json::json!([207.0, 207.0, 207.0]);
        raw["bus"]["load_bus"]["vpn_max"] = serde_json::json!([253.0, 253.0, 253.0]);
        raw["line"]["l1"]["i_max"] = serde_json::json!([200.0, 200.0, 200.0]);
        let value = parse(&ingest_dist(&raw.to_string(), "bmopf").expect("limits"));
        let bus = |id: &str| {
            value["graph"]["buses"]
                .as_array()
                .unwrap()
                .iter()
                .find(|b| b["id"].as_str().unwrap().eq_ignore_ascii_case(id))
                .unwrap()
                .clone()
        };
        assert_eq!(
            bus("load_bus")["voltage_limits"]["vpn_min"],
            serde_json::json!([207.0, 207.0, 207.0])
        );
        assert_eq!(bus("load_bus")["voltage_limits"]["vpn_max"][2], 253.0);
        assert!(bus("src").get("voltage_limits").is_none());
        let line = value["graph"]["edges"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["kind"] == "line")
            .unwrap();
        assert_eq!(
            line["rating"]["i_max"],
            serde_json::json!([200.0, 200.0, 200.0])
        );

        let plain = parse(&ingest_dist(MICRO_BMOPF, "bmopf").expect("plain"));
        assert!(plain["graph"]["edges"][0].get("rating").is_none());
    }

    /// The `voltage_limits` object of one graph bus, or `Null` when it has none.
    fn bus_limits(value: &Value, id: &str) -> Value {
        value["graph"]["buses"]
            .as_array()
            .unwrap()
            .iter()
            .find(|b| b["id"].as_str().unwrap().eq_ignore_ascii_case(id))
            .unwrap()
            .get("voltage_limits")
            .cloned()
            .unwrap_or(Value::Null)
    }

    #[test]
    fn graph_keys_phase_to_ground_bounds_by_the_phase_terminal_they_bound() {
        let mut raw: Value = serde_json::from_str(MICRO_BMOPF).expect("fixture JSON");
        // Uniform bounds read as one PowerIO scalar; on a numbered four-wire bus terminal 4 is the
        // neutral, so the bounds belong to terminals 1 to 3.
        raw["bus"]["load_bus"]["v_min"] = serde_json::json!([6800.0, 6800.0, 6800.0]);
        raw["bus"]["load_bus"]["v_max"] = serde_json::json!([7600.0, 7600.0, 7600.0]);
        raw["bus"]["src"]["v_min"] = serde_json::json!([6700.0, 6800.0, 6900.0]);
        raw["bus"]["src"]["v_max"] = serde_json::json!([7500.0, 7600.0, 7700.0]);
        let value = parse(&ingest_dist(&raw.to_string(), "bmopf").expect("bounds"));
        let load_bus = bus_limits(&value, "load_bus");
        assert_eq!(
            load_bus["v_min_by_terminal"],
            serde_json::json!({ "1": 6800.0, "2": 6800.0, "3": 6800.0 })
        );
        assert_eq!(
            load_bus["v_max_by_terminal"],
            serde_json::json!({ "1": 7600.0, "2": 7600.0, "3": 7600.0 })
        );
        assert!(load_bus.get("vpn_min").is_none());
        assert_eq!(
            bus_limits(&value, "src")["v_min_by_terminal"],
            serde_json::json!({ "1": 6700.0, "2": 6800.0, "3": 6900.0 })
        );
        assert_eq!(
            bus_limits(&value, "src")["v_max_by_terminal"],
            serde_json::json!({ "1": 7500.0, "2": 7600.0, "3": 7700.0 })
        );

        // Declared terminal roles decide which terminals are phases, not the familiar aliases.
        raw["terminal_conventions"] =
            serde_json::json!({ "phase": ["2", "3", "4"], "neutral": ["1"], "earth": [] });
        let value = parse(&ingest_dist(&raw.to_string(), "bmopf").expect("roles"));
        assert_eq!(
            bus_limits(&value, "src")["v_min_by_terminal"],
            serde_json::json!({ "2": 6700.0, "3": 6800.0, "4": 6900.0 })
        );

        // A vector that does not match the phase terminals has no defined order; it is left out.
        let mut short: Value = serde_json::from_str(MICRO_BMOPF).expect("fixture JSON");
        short["bus"]["src"]["v_min"] = serde_json::json!([6700.0, 6800.0]);
        short["bus"]["src"]["v_max"] = serde_json::json!([7500.0, 7600.0]);
        let out = ingest_dist(&short.to_string(), "bmopf").expect("short bounds");
        assert!(bus_limits(&parse(&out), "src").is_null());
    }

    #[test]
    fn graph_names_the_phase_pairs_of_non_uniform_phase_to_phase_bounds() {
        // BMOPF 0.2.0 orders phase-to-phase bounds by the pairs (1,2), (2,3), (3,1) of the phase
        // terminals; terminal 4 of a numbered four-wire bus is the neutral.
        let mut raw: Value = serde_json::from_str(MICRO_BMOPF).expect("fixture JSON");
        raw["bus"]["load_bus"]["vpp_min"] = serde_json::json!([11800.0, 11900.0, 12000.0]);
        raw["bus"]["load_bus"]["vpp_max"] = serde_json::json!([13000.0, 13100.0, 13200.0]);
        let value = parse(&ingest_dist(&raw.to_string(), "bmopf").expect("pairs"));
        let load_bus = bus_limits(&value, "load_bus");
        assert_eq!(
            load_bus["vpp_min"],
            serde_json::json!([11800.0, 11900.0, 12000.0])
        );
        assert_eq!(
            load_bus["vpp_max"],
            serde_json::json!([13000.0, 13100.0, 13200.0])
        );
        assert_eq!(
            load_bus["vpp_pairs"],
            serde_json::json!([["1", "2"], ["2", "3"], ["3", "1"]])
        );
        assert!(bus_limits(&value, "src").is_null());

        // The pairs follow the declared terminal roles.
        raw["terminal_conventions"] =
            serde_json::json!({ "phase": ["2", "3", "4"], "neutral": ["1"], "earth": [] });
        let value = parse(&ingest_dist(&raw.to_string(), "bmopf").expect("roles"));
        assert_eq!(
            bus_limits(&value, "load_bus")["vpp_pairs"],
            serde_json::json!([["2", "3"], ["3", "4"], ["4", "2"]])
        );

        // Two phase terminals have the one pair; the schema orders no more than three.
        let mut two: Value = serde_json::from_str(MICRO_BMOPF).expect("fixture JSON");
        two["terminal_conventions"] =
            serde_json::json!({ "phase": ["1", "2"], "neutral": ["3", "4"], "earth": [] });
        two["bus"]["load_bus"]["vpp_min"] = serde_json::json!([11800.0]);
        two["bus"]["load_bus"]["vpp_max"] = serde_json::json!([13000.0]);
        let value = parse(&ingest_dist(&two.to_string(), "bmopf").expect("two phases"));
        assert_eq!(
            bus_limits(&value, "load_bus")["vpp_pairs"],
            serde_json::json!([["1", "2"]])
        );
    }

    #[test]
    fn graph_carries_sequence_and_neutral_bounds_as_powerio_states_them() {
        let mut raw: Value = serde_json::from_str(MICRO_BMOPF).expect("fixture JSON");
        raw["bus"]["load_bus"]["vneg_max"] = serde_json::json!(144.0);
        raw["bus"]["load_bus"]["vn_max"] = serde_json::json!(50.0);
        let value = parse(&ingest_dist(&raw.to_string(), "bmopf").expect("caps"));
        assert_eq!(
            bus_limits(&value, "load_bus"),
            serde_json::json!({ "vneg_max": 144.0, "vn_max": 50.0 })
        );
        assert!(bus_limits(&value, "src").is_null());
    }

    #[test]
    fn graph_carries_pmd_conductor_to_ground_bounds_in_volts() {
        // PMD states `vm_lb`/`vm_ub` per conductor in kV; PowerIO keeps the phase conductors' in
        // volts. Values are exact in binary so the kV-to-volt scaling compares exactly.
        let mut raw: Value = serde_json::from_str(MICRO_PMD).expect("fixture JSON");
        raw["bus"]["b1"]["terminals"] = serde_json::json!([1, 2, 3, 4]);
        raw["bus"]["b1"]["grounded"] = serde_json::json!([4]);
        raw["bus"]["b1"]["vm_lb"] = serde_json::json!([0.203125, 0.21875, 0.1875, 0.0]);
        raw["bus"]["b1"]["vm_ub"] = serde_json::json!([0.25, 0.25, 0.25, 0.25]);
        let value = parse(&ingest_dist(&raw.to_string(), "pmd").expect("pmd bounds"));
        let limits = bus_limits(&value, "b1");
        assert_eq!(
            limits["v_min_by_terminal"],
            serde_json::json!({ "1": 203.125, "2": 218.75, "3": 187.5 })
        );
        assert_eq!(
            limits["v_max_by_terminal"],
            serde_json::json!({ "1": 250.0, "2": 250.0, "3": 250.0 })
        );
    }

    #[test]
    fn transformer_ratings_are_stated_per_bus_for_the_whole_transformer() {
        // A centre-tap transformer projects to three winding-pair edges, two of them between the
        // same buses and one from the low-voltage bus to itself.
        let raw =
            include_str!("../../tellegen/tests/data/mc_pf/oracle_inputs/pf_center_tap_loaded.json");
        let value = parse(&ingest_dist(raw, "bmopf").expect("centre tap"));
        let edges: Vec<&Value> = value["graph"]["edges"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|e| e["kind"] == "transformer")
            .collect();
        assert_eq!(edges.len(), 3);
        for edge in &edges {
            assert_eq!(
                edge["rating"],
                serde_json::json!({ "s_rating_by_bus": { "hv": 25000.0, "lv": 25000.0 } })
            );
        }
    }

    #[test]
    fn graph_carries_declared_nominal_voltages_at_windings_and_sources() {
        let raw =
            include_str!("../../tellegen/tests/data/mc_pf/oracle_inputs/pf_center_tap_loaded.json");
        let value = parse(&ingest_dist(raw, "bmopf").expect("centre tap"));
        let nominal = |id: &str| {
            value["graph"]["buses"]
                .as_array()
                .unwrap()
                .iter()
                .find(|b| b["id"].as_str().unwrap().eq_ignore_ascii_case(id))
                .unwrap()["nominal_voltage"]
                .clone()
        };
        // Single-phase windings state their own rating; the source has one energised terminal.
        assert_eq!(nominal("hv"), serde_json::json!(7200.0));
        assert_eq!(nominal("lv"), serde_json::json!(120.0));
        assert!(nominal("src").as_f64().unwrap() > 0.0);
    }

    #[test]
    fn graph_carries_attachment_connections_and_transformer_windings() {
        let raw =
            include_str!("../../tellegen/tests/data/mc_pf/oracle_inputs/pf_center_tap_loaded.json");
        let value = parse(&ingest_dist(raw, "bmopf").expect("centre tap"));
        let lv = value["graph"]["buses"]
            .as_array()
            .unwrap()
            .iter()
            .find(|b| b["id"].as_str().unwrap().eq_ignore_ascii_case("lv"))
            .unwrap()
            .clone();
        let loads: Vec<&Value> = lv["attachments"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|a| a["kind"] == "load")
            .collect();
        assert!(!loads.is_empty());
        assert!(loads
            .iter()
            .all(|l| l["terminals"].as_array().unwrap().len() >= 2));
        assert!(loads.iter().all(|l| l["connection"].is_string()));
        let edge = value["graph"]["edges"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["kind"] == "transformer")
            .unwrap()
            .clone();
        // A centre tap: three windings, two of them on the low-voltage bus.
        let windings = edge["windings"].as_array().unwrap();
        assert_eq!(windings.len(), 3);
        assert_eq!(
            windings
                .iter()
                .filter(|w| w["bus"].as_str().unwrap().eq_ignore_ascii_case("lv"))
                .count(),
            2
        );
        assert!(windings
            .iter()
            .all(|w| w["connection"] == "wye" || w["connection"] == "delta"));
    }

    #[test]
    fn pmd_data_model_marker_is_accepted() {
        // A PMD ENGINEERING document is recognized by its `data_model` marker.
        // A tiny one with a single bus still parses to a graph.
        let v = parse(&ingest_dist(MICRO_PMD, "pmd").expect("ingest pmd"));
        assert_eq!(v["model"], "multiconductor");
        assert_eq!(v["n_bus"].as_u64().unwrap(), 1);
    }

    #[test]
    fn unknown_format_is_rejected() {
        assert!(ingest_dist("", "matpower").is_err());
        assert!(ingest_dist(MICRO_DSS, "m").is_err());
    }

    #[test]
    fn format_tokens_keep_case_and_historical_alias_normalization() {
        assert!(ingest_dist(MICRO_DSS, "DSS").is_ok());
        assert!(ingest_dist(MICRO_BMOPF, "BMOPF_JSON").is_ok());
    }

    #[test]
    fn malformed_and_oversized_input_rejects_without_panicking() {
        // Every one of these must return an `Err` (a wasm panic aborts the
        // instance) rather than crashing the parser.
        let big_open = "{".repeat(50_000);
        let big_array = format!("[{}]", "0,".repeat(100_000));
        let deep = "[".repeat(20_000);
        let jagged = r#"{"bus": {"b1": {"terminal_names": 42}}}"#;
        let bmopf_cases = [
            "",
            "   ",
            "{",
            "]",
            "not json at all",
            "null",
            "[]",
            "42",
            "{\"bus\":",
            jagged,
            big_open.as_str(),
            big_array.as_str(),
            deep.as_str(),
        ];
        for bad in bmopf_cases {
            // BMOPF and PMD are the JSON readers; a bad document must not panic.
            let _ = ingest_dist(bad, "bmopf");
            let _ = ingest_dist(bad, "pmd");
        }
        // The BMOPF reader is liberal (unknown JSON lands in extras/untyped), so a
        // structurally valid but empty object still parses; the guarantee under
        // test is only that none of the above panics. Truncated JSON must error.
        assert!(ingest_dist("{", "bmopf").is_err());
        assert!(ingest_dist("]", "bmopf").is_err());
        assert!(ingest_dist(&deep, "bmopf").is_err());
    }

    #[test]
    fn oversized_dss_input_rejects_without_panicking() {
        // The DSS reader tolerates junk (unknown commands warn), so the requirement
        // is no panic, not necessarily an error. A giant blob must terminate.
        let big = "New Line.".repeat(200_000);
        let _ = ingest_dist(&big, "dss");
        let _ = ingest_dist(&"~".repeat(500_000), "dss");
        let _ = ingest_dist("Clear\nSolve\n", "dss");
    }

    #[test]
    fn balanced_module_is_rejected_by_the_multiconductor_path() {
        // A stored module holding a balanced network must not be viewed as
        // multiconductor; the frontend routes it to the network ingest and
        // study-restore paths instead.
        let net = powerio::BalancedNetwork::in_memory("demo", 100.0, vec![], vec![]);
        let module = powerio::PioModule::new(powerio::PioValue::BalancedNetwork(net));
        let json = tellegen::ir::serialize_module(&module).expect("module json");
        let error = ingest_dist_module(&json).expect_err("balanced module rejected");
        assert!(error.contains("powerio.BalancedNetwork"), "{error}");
    }

    #[test]
    fn module_ingest_rejects_untrusted_input_without_panicking() {
        let big = "\"".repeat(100_000);
        for bad in ["", "   ", "{", "null", "[]", "42", "not json", big.as_str()] {
            assert!(ingest_dist_module(bad).is_err());
        }
    }
}
