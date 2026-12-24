//! Geographic sidecar ingest, layout stamping, and `.pwd` promotion: the
//! coordinate counterpart of the balanced [`crate::ingest_case`] path.
//!
//! Parsing is powerio's [`GeoLayer`] tolerant reader (the alias table and the
//! positional branch id fallback live upstream); applying goes through
//! `BalancedNetwork::apply_geo_layer`, so matched bus points land in `Bus.location`
//! and matched routes in `Branch.route`, and the frontend re-reads the map
//! view from the network itself. Layers travel across the boundary as the
//! canonical `.geo.json` document (`GeoLayer::to_geojson`), which the same
//! reader accepts back.
//!
//! Every entry point is string-typed and returns `Result<_, String>` so it
//! runs in native unit tests; the `#[wasm_bindgen]` wrappers in `lib.rs` map
//! errors to `JsError` at the boundary. Input is untrusted: a malformed,
//! truncated, or oversized payload rejects as an `Err`, never a panic.

use powerio::geo::{apply_substation_points, CoordsKind, GeoApplyReport, GeoGeometry, GeoLayer};
use powerio::{BalancedNetwork, PioModule, PioValue};
use tellegen::geo::{stamp_layout, Coords};

use crate::{ingest_value, with_module_json};

mod solution;

/// Parse a geographic sidecar (buscoords CSV, aliased CSV/JSON records,
/// GeoJSON) from raw bytes. `hint` is the dropped file's name (picks CSV
/// against JSON; pass "" to sniff). Returns `{ layer, diagnostics, n_points,
/// n_routes }`: the layer as its canonical `.geo.json` document plus the
/// reader's notes on records it could not use.
pub fn parse_geo_impl(bytes: &[u8], hint: &str) -> Result<String, String> {
    let hint = (!hint.trim().is_empty()).then_some(hint);
    let text = std::str::from_utf8(bytes)
        .map_err(|_| "geographic sidecar is not valid UTF-8".to_owned())?;
    let parsed = GeoLayer::parse(text, hint).map_err(|e| e.to_string())?;
    let (mut n_points, mut n_routes) = (0usize, 0usize);
    for f in &parsed.layer.features {
        match f.geometry {
            GeoGeometry::Point(_) => n_points += 1,
            GeoGeometry::LineString(_) => n_routes += 1,
        }
    }
    serde_json::to_string(&crate::outputs::ParsedGeo {
        layer: parsed.layer.to_geojson(),
        diagnostics: crate::outputs::diagnostic_objects(&parsed.diagnostics)?,
        n_points,
        n_routes,
    })
    .map_err(|e| e.to_string())
}

/// Apply a parsed layer (the canonical `.geo.json` from [`parse_geo_impl`])
/// onto a case: matching follows uid, external id, case insensitive name, and
/// the unordered branch endpoint pair. Errors when nothing matched; otherwise
/// returns the refreshed drop-panel payload (its PowerIO IR `module_json`
/// now carries the locations and routes) with a `report` of matched/unmatched
/// counts.
pub fn apply_geo_impl(module_json: &str, layer_geojson: &str) -> Result<String, String> {
    let layer = parse_layer(layer_geojson)?;
    let module = tellegen::ir::deserialize_module(module_json)?;
    if crate::dist::is_viewable_module_value(module.value()) {
        return apply_multiconductor_geo(module, &layer);
    }
    apply_balanced_geo(module, &layer)
}

pub(crate) fn apply_balanced_geo_parts(
    mut module: PioModule<PioValue>,
    layer: &GeoLayer,
) -> Result<(serde_json::Value, PioModule<PioValue>), String> {
    let report = edit_network(&mut module, |network| network.apply_geo_layer(layer))?;
    if report.matched_buses == 0 && report.matched_branches == 0 {
        return Err(format!(
            "no case elements matched the geographic file ({} feature(s) unmatched)",
            report.unmatched_features
        ));
    }
    let diagnostics = module.diagnostics().to_vec();
    let mut value = ingest_value(module_network(&module)?, &diagnostics, Vec::new(), None)?;
    value = crate::with_module_metadata(value, &module);
    let object = value
        .as_object_mut()
        .ok_or("ingest payload is not an object")?;
    object.insert("report".to_owned(), report_value(&report));
    Ok((value, module))
}

pub(crate) fn apply_balanced_geo(
    module: PioModule<PioValue>,
    layer: &GeoLayer,
) -> Result<String, String> {
    let (value, module) = apply_balanced_geo_parts(module, layer)?;
    let value = with_module_json(value, module)?;
    serde_json::to_string(&value).map_err(|e| e.to_string())
}

pub(crate) fn apply_layout_parts(
    mut module: PioModule<PioValue>,
    coords_json: &str,
    kind: &str,
) -> Result<(serde_json::Value, PioModule<PioValue>), String> {
    let kind = match kind {
        "synthetic" => CoordsKind::Synthetic,
        "manual" => CoordsKind::Manual,
        other => {
            return Err(format!(
                "unknown layout kind '{other}'; expected synthetic or manual"
            ))
        }
    };
    let coords: Coords = serde_json::from_str(coords_json)
        .map_err(|e| format!("bad layout coordinates JSON: {e}"))?;
    let placed = edit_network(&mut module, |network| stamp_layout(network, &coords, kind))?;
    if placed == 0 {
        return Err("no layout bus ids matched the case".to_owned());
    }
    let layer = module_network(&module)?
        .to_geo_layer()
        .to_geojson_checked()
        .map_err(|e| e.to_string())?;
    let diagnostics = module.diagnostics().to_vec();
    let mut value = ingest_value(module_network(&module)?, &diagnostics, Vec::new(), None)?;
    value = crate::with_module_metadata(value, &module);
    let object = value
        .as_object_mut()
        .ok_or("ingest payload is not an object")?;
    object.insert("layer".to_owned(), serde_json::Value::String(layer));
    Ok((value, module))
}

/// Stamp a computed layout onto a case: `coords_json` maps bus id to
/// `[lon, lat]`, `kind` is the provenance (`synthetic` for the force layout,
/// `manual` for hand placement). Returns the refreshed drop-panel payload plus
/// `layer`, the stamped layout as a canonical `.geo.json` document — ready to
/// download or to sync onto a live study.
pub fn apply_layout_impl(
    module_json: &str,
    coords_json: &str,
    kind: &str,
) -> Result<String, String> {
    let module = parse_network_module(module_json)?;
    let (value, module) = apply_layout_parts(module, coords_json, kind)?;
    let value = with_module_json(value, module)?;
    serde_json::to_string(&value).map_err(|e| e.to_string())
}

/// Extract coordinates directly from an already-parsed module.
pub(crate) fn extract_geo_module(module: &PioModule<PioValue>) -> Result<String, String> {
    if let Some(network) = crate::dist::multiconductor_network(module.value()) {
        return powerio::dist_geo::to_dist_geo_layer(network)
            .to_geojson_checked()
            .map_err(|e| e.to_string());
    }
    module_network(module)?
        .to_geo_layer()
        .to_geojson_checked()
        .map_err(|e| e.to_string())
}

/// Extract a case's coordinates as a canonical `.geo.json` document: one point
/// per located bus, one route per routed branch, provenance preserved. Errors
/// when the case carries no coordinates.
pub fn extract_geo_impl(module_json: &str) -> Result<String, String> {
    let module = tellegen::ir::deserialize_module(module_json)?;
    extract_geo_module(&module)
}

pub(crate) fn apply_display_geo_parts(
    mut module: PioModule<PioValue>,
    bytes: &[u8],
) -> Result<(serde_json::Value, PioModule<PioValue>), String> {
    let source =
        powerio::Source::from_memory("display.pwd", bytes.to_vec()).map_err(|e| e.to_string())?;
    let display_module = powerio::parse(source).map_err(|e| e.to_string())?;
    let layer = match display_module.into_value() {
        PioValue::GeoLayer(layer) => layer,
        other => {
            return Err(format!(
                "PowerWorld display parsed as {}, expected powerio.GeoLayer",
                other.type_name()
            ))
        }
    };
    let mut report = edit_network(&mut module, |network| {
        let stations = apply_substation_points(network, &layer);
        let mut report = network.apply_geo_layer(&layer);
        report.matched_buses += stations.matched_buses;
        report
    })?;
    if report.matched_buses == 0 {
        return Err("No drawing bus or substation identities matched this case".to_owned());
    }
    report
        .notes
        .push("Positions use drawing coordinates on a diagram canvas".to_owned());
    let diagnostics = module.diagnostics().to_vec();
    let mut value = ingest_value(module_network(&module)?, &diagnostics, Vec::new(), None)?;
    value = crate::with_module_metadata(value, &module);
    let object = value
        .as_object_mut()
        .ok_or("ingest payload is not an object")?;
    object.insert("report".to_owned(), report_value(&report));
    Ok((value, module))
}

/// Apply bus, branch, and substation drawing positions in their declared units.
/// The caller retains the geographic case separately when presenting this view.
pub fn apply_display_geo_impl(module_json: &str, bytes: &[u8]) -> Result<String, String> {
    let module = parse_network_module(module_json)?;
    let (value, module) = apply_display_geo_parts(module, bytes)?;
    let value = with_module_json(value, module)?;
    serde_json::to_string(&value).map_err(|e| e.to_string())
}

fn apply_multiconductor_geo(
    mut module: PioModule<PioValue>,
    layer: &GeoLayer,
) -> Result<String, String> {
    let mut network = crate::dist::multiconductor_network(module.value())
        .ok_or("case does not contain a multiconductor network")?
        .clone();
    let report = powerio::dist_geo::apply_dist_geo_layer(&mut network, layer);
    if report.matched_buses == 0 && report.matched_branches == 0 {
        return Err(format!(
            "no case elements matched the geographic file ({} feature(s) unmatched)",
            report.unmatched_features
        ));
    }
    let value =
        match module.value() {
            PioValue::MulticonductorNetwork(_) => PioValue::MulticonductorNetwork(network),
            PioValue::McAcPfInstance(instance) => PioValue::McAcPfInstance(
                instance
                    .clone()
                    .with_network(network)
                    .map_err(|e| e.to_string())?,
            ),
            PioValue::McAcOpfInstance(instance) => PioValue::McAcOpfInstance(
                instance
                    .clone()
                    .with_network(network)
                    .map_err(|e| e.to_string())?,
            ),
            _ => return Err(
                "Attach coordinates to the multiconductor input case before importing its solution"
                    .to_owned(),
            ),
        };
    *module.value_mut() = value;
    let mut payload = crate::dist::ingest_dist_module_value(module)?;
    payload["report"] = report_value(&report);
    serde_json::to_string(&payload).map_err(|e| e.to_string())
}

fn parse_network_module(module_json: &str) -> Result<PioModule<PioValue>, String> {
    let module = tellegen::ir::deserialize_module(module_json)?;
    module_network(&module)?;
    Ok(module)
}

fn balanced_network(value: &PioValue) -> Option<&BalancedNetwork> {
    match value {
        PioValue::BalancedNetwork(network) => Some(network),
        PioValue::DcOpfInstance(instance) => Some(instance.network()),
        PioValue::AcPfInstance(instance) => Some(instance.network()),
        PioValue::AcOpfInstance(instance) => Some(instance.network()),
        PioValue::DcOpfSolution(s) => Some(s.network()),
        PioValue::AcPfSolution(s) => Some(s.network()),
        PioValue::SocwrOpfSolution(s) => Some(s.network()),
        _ => None,
    }
}

pub(crate) fn module_network(module: &PioModule<PioValue>) -> Result<&BalancedNetwork, String> {
    balanced_network(module.value()).ok_or_else(|| {
        format!(
            "PowerIO IR holds {}, not a viewable balanced value",
            module.value().type_name()
        )
    })
}

fn edit_network<R>(
    module: &mut PioModule<PioValue>,
    edit: impl FnOnce(&mut BalancedNetwork) -> R,
) -> Result<R, String> {
    if matches!(module.value(), PioValue::BalancedNetwork(_)) {
        let PioValue::BalancedNetwork(network) = module.value_mut() else {
            unreachable!("value kind checked")
        };
        return Ok(edit(network));
    }
    let mut network = module_network(module)?.clone();
    let result = edit(&mut network);
    let value = match module.value() {
        PioValue::DcOpfInstance(instance) => PioValue::DcOpfInstance(
            instance
                .clone()
                .with_network(network)
                .map_err(|e| e.to_string())?,
        ),
        PioValue::AcOpfInstance(instance) => PioValue::AcOpfInstance(
            instance
                .clone()
                .with_network(network)
                .map_err(|e| e.to_string())?,
        ),
        PioValue::AcPfInstance(instance) => {
            PioValue::AcPfInstance(solution::ac_instance(instance, network)?)
        }
        PioValue::DcOpfSolution(s) => PioValue::DcOpfSolution(solution::dc_opf(s, network)?),
        PioValue::AcPfSolution(s) => PioValue::AcPfSolution(solution::ac_pf(s, network)?),
        PioValue::SocwrOpfSolution(s) => PioValue::SocwrOpfSolution(solution::socwr(s, network)?),
        _ => unreachable!("supported network kind checked"),
    };
    *module.value_mut() = value;
    Ok(result)
}

pub(crate) fn parse_layer(layer_geojson: &str) -> Result<GeoLayer, String> {
    GeoLayer::parse(layer_geojson, Some("layer.geo.json"))
        .map(|parsed| parsed.layer)
        .map_err(|e| e.to_string())
}

/// The apply report as the JSON object every geo surface returns.
pub(crate) fn report_value(report: &GeoApplyReport) -> serde_json::Value {
    serde_json::to_value(crate::outputs::GeoReport {
        matched_buses: report.matched_buses,
        matched_branches: report.matched_branches,
        unmatched_features: report.unmatched_features,
        notes: report.notes.clone(),
    })
    .expect("serializable geographic report")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    const CASE3: &str = "\
function mpc = case3geo
mpc.version = '2';
mpc.baseMVA = 100;
mpc.bus = [
 1 3 0 0 0 0 1 1 0 230 1 1.1 0.9;
 2 1 60 20 0 0 1 1 0 230 1 1.1 0.9;
 3 1 40 10 0 0 1 1 0 230 1 1.1 0.9;
];
mpc.gen = [
 1 100 0 300 -300 1 100 1 250 0 0 0 0 0 0 0 0 0 0 0 0;
];
mpc.branch = [
 1 2 0.01 0.1 0 250 0 0 0 0 1 -360 360;
 2 3 0.01 0.1 0 250 0 0 0 0 1 -360 360;
];
mpc.gencost = [
 2 0 0 3 0.1 20 0;
];
";

    /// The PowerIO IR a real drop produces, which every geo surface receives.
    fn case3_module_json() -> String {
        let out = crate::ingest_case(CASE3.as_bytes(), "m").expect("ingest case3");
        let v: Value = serde_json::from_str(&out).unwrap();
        v["module_json"].as_str().unwrap().to_owned()
    }

    #[test]
    fn layout_stamp_extract_parse_apply_round_trip() {
        let module_json = case3_module_json();

        // Stamp a synthetic layout onto the coordless case.
        let coords = r#"{"1": [-84.0, 33.0], "2": [-84.1, 33.1], "3": [-84.2, 33.2]}"#;
        let stamped: Value = serde_json::from_str(
            &apply_layout_impl(&module_json, coords, "synthetic").expect("apply_layout"),
        )
        .unwrap();
        assert_eq!(stamped["coords_kind"], "synthetic");
        assert_eq!(stamped["has_coords"], true);
        assert_eq!(stamped["view"]["buses"].as_array().unwrap().len(), 3);
        let stamped_module = stamped["module_json"].as_str().unwrap();
        assert!(stamped_module.contains("\"location\""));
        // A stamped topology layout is not generated geography, on either route.
        assert!(stamped.get("coords_method").is_none());
        #[cfg(feature = "sensitivity")]
        {
            let dropped = crate::ingest_json_drop_value(stamped_module.as_bytes()).expect("drop");
            assert_eq!(dropped.payload["coords_kind"], "synthetic");
            assert!(dropped.payload.get("coords_method").is_none());
        }

        // The returned layer is the canonical document; extraction agrees.
        let layer = stamped["layer"].as_str().unwrap();
        assert!(layer.contains("powerio_geo"));
        assert_eq!(extract_geo_impl(stamped_module).expect("extract"), layer);

        // The layer parses back through the tolerant reader and applies onto
        // the original coordless payload, matching every bus.
        let parsed: Value =
            serde_json::from_str(&parse_geo_impl(layer.as_bytes(), "case3.geo.json").unwrap())
                .unwrap();
        assert_eq!(parsed["n_points"], 3);
        let applied: Value = serde_json::from_str(
            &apply_geo_impl(&module_json, parsed["layer"].as_str().unwrap()).expect("apply_geo"),
        )
        .unwrap();
        assert_eq!(applied["report"]["matched_buses"], 3);
        assert_eq!(applied["report"]["unmatched_features"], 0);
        // Layout provenance rides through the layer: the re-applied case still
        // reads as a synthetic layout.
        assert_eq!(applied["coords_kind"], "synthetic");
    }

    #[test]
    fn geo_edit_preserves_a_declared_dc_opf_instance() {
        let base = tellegen::ir::balanced_module(
            tellegen::ir::deserialize_module(&case3_module_json()).expect("read case"),
        )
        .expect("balanced case");
        let instance =
            powerio::DcOpfInstance::from_network(base.into_value()).expect("DC OPF instance");
        let module = PioModule::new(PioValue::DcOpfInstance(instance));
        let module_json = tellegen::ir::serialize_module(&module).expect("PowerIO IR");

        let stamped: Value = serde_json::from_str(
            &apply_layout_impl(&module_json, r#"{"1":[-84.0,33.0]}"#, "manual")
                .expect("apply layout"),
        )
        .expect("payload JSON");
        let restored = tellegen::ir::deserialize_module(
            stamped["module_json"].as_str().expect("updated PowerIO IR"),
        )
        .expect("read updated PowerIO IR");
        let PioValue::DcOpfInstance(restored) = restored.into_value() else {
            panic!("geo edit changed the declared value type")
        };
        let location = restored.network().buses()[0]
            .location
            .expect("location persisted on instance network");
        assert_eq!((location.x, location.y), (-84.0, 33.0));
    }

    #[test]
    fn geo_edit_preserves_ac_instances_and_declared_bus_values() {
        let net = tellegen::ir::balanced_module(
            tellegen::ir::deserialize_module(&case3_module_json()).unwrap(),
        )
        .unwrap()
        .into_value();
        let pf = powerio::AcPfInstance::from_network(net.clone()).unwrap();
        let mut specifications = pf.specifications().to_vec();
        specifications[1] = powerio::AcBusSpecification::Pq { p: -72.0, q: -24.0 };
        let pf = powerio::AcPfInstance::new(net.clone(), specifications.clone()).unwrap();
        let opf = powerio::AcOpfInstance::from_network(net).unwrap();
        for value in [PioValue::AcPfInstance(pf), PioValue::AcOpfInstance(opf)] {
            let name = value.type_name().to_owned();
            let text = tellegen::ir::serialize_module(&PioModule::new(value)).unwrap();
            let stamped: Value = serde_json::from_str(
                &apply_layout_impl(&text, r#"{"1":[-84.0,33.0],"2":[-84.1,33.1]}"#, "manual")
                    .unwrap(),
            )
            .unwrap();
            let updated = stamped["module_json"].as_str().unwrap();
            let module = tellegen::ir::deserialize_module(updated).unwrap();
            assert_eq!(module.value().type_name(), name);
            let location = module_network(&module).unwrap().buses()[0]
                .location
                .unwrap();
            assert_eq!((location.x, location.y), (-84.0, 33.0));
            if let PioValue::AcPfInstance(instance) = module.value() {
                assert_eq!(stamped["formulation"], "acpf");
                assert_eq!(instance.specifications(), specifications);
            } else {
                assert_eq!(stamped["formulation"], "acopf");
            }
            assert!(extract_geo_impl(updated).unwrap().contains("-84.0"));
        }
    }

    #[test]
    fn buscoords_csv_places_by_external_id_and_partial_match_is_reported() {
        let module_json = case3_module_json();
        let csv = "bus_i,lat,lon\n1,33.0,-84.0\n2,33.1,-84.1\n9,40.0,-80.0\n";
        let parsed: Value =
            serde_json::from_str(&parse_geo_impl(csv.as_bytes(), "coords.csv").unwrap()).unwrap();
        let applied: Value = serde_json::from_str(
            &apply_geo_impl(&module_json, parsed["layer"].as_str().unwrap()).unwrap(),
        )
        .unwrap();
        assert_eq!(applied["report"]["matched_buses"], 2);
        assert_eq!(applied["report"]["unmatched_features"], 1);
        // Bus 3 has no coordinates: it is omitted from the view with a warning.
        assert_eq!(applied["view"]["buses"].as_array().unwrap().len(), 2);
        assert!(applied["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|w| w.as_str().unwrap().contains("lacked coordinates")));
    }

    const ROUTES: &str = r#"{
          "type": "FeatureCollection",
          "features": [
            {"type":"Feature","properties":{"bus_i":1},"geometry":{"type":"Point","coordinates":[-84.0,33.0]}},
            {"type":"Feature","properties":{"bus_i":2},"geometry":{"type":"Point","coordinates":[-84.1,33.1]}},
            {"type":"Feature","properties":{"bus_i":3},"geometry":{"type":"Point","coordinates":[-84.2,33.2]}},
            {"type":"Feature","properties":{"f_bus":1,"t_bus":2},"geometry":{"type":"LineString","coordinates":[[-84.0,33.0],[-84.05,33.08],[-84.1,33.1]]}}
          ]
        }"#;

    #[cfg(feature = "sensitivity")]
    #[test]
    fn saved_solution_with_sidecar_matches_the_live_study_after_the_same_edit() {
        use tellegen::{NetworkEdit, Problem, Study};
        let source = case3_module_json();
        let parsed: Value =
            serde_json::from_str(&parse_geo_impl(ROUTES.as_bytes(), "routes.geojson").unwrap())
                .unwrap();
        let layer = parsed["layer"].as_str().unwrap();
        for problem in [
            Problem::DcOpf,
            Problem::AcPf,
            #[cfg(feature = "conic")]
            Problem::Socwr,
        ] {
            let mut study = Study::new(&source, problem).unwrap();
            study
                .commit(&[NetworkEdit::AddLoad {
                    bus: 2.into(),
                    p_mw: 5.,
                }])
                .unwrap();
            let saved = study.save_solution_module().unwrap();
            let applied: Value =
                serde_json::from_str(&apply_geo_impl(&saved, layer).unwrap()).unwrap();
            assert_eq!(applied["report"]["matched_branches"], 1);
            assert_eq!(applied["report"]["matched_buses"], 3);
            let updated = applied["module_json"].as_str().unwrap();
            let restored = tellegen::ir::deserialize_module(updated).unwrap();
            assert_eq!(
                applied["view"]["branches"][0]["path"]
                    .as_array()
                    .unwrap()
                    .len(),
                3
            );
            // Compare every column, the embedded network, and retained metadata.
            study.apply_geo_layer(&parse_layer(layer).unwrap());
            let expected = study.save_solution_module().unwrap();
            assert_eq!(
                extract_geo_impl(updated).unwrap(),
                extract_geo_impl(&expected).unwrap()
            );
            assert_eq!(
                serde_json::from_str::<Value>(&tellegen::ir::serialize_module(&restored).unwrap())
                    .unwrap(),
                serde_json::from_str::<Value>(&expected).unwrap(),
                "{problem:?}"
            );
        }
    }

    #[test]
    fn linestring_route_lands_in_branch_route_and_view_path() {
        let module_json = case3_module_json();
        let geojson = ROUTES;
        let parsed: Value =
            serde_json::from_str(&parse_geo_impl(geojson.as_bytes(), "routes.geojson").unwrap())
                .unwrap();
        let applied: Value = serde_json::from_str(
            &apply_geo_impl(&module_json, parsed["layer"].as_str().unwrap()).unwrap(),
        )
        .unwrap();
        assert_eq!(applied["report"]["matched_branches"], 1);
        assert!(applied["module_json"]
            .as_str()
            .unwrap()
            .contains("\"route\""));
        let branches = applied["view"]["branches"].as_array().unwrap();
        let routed = &branches[0]["path"].as_array().unwrap();
        assert_eq!(routed.len(), 3, "route polyline reaches the view");
        assert_eq!(branches[1]["path"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn geo_surfaces_reject_untrusted_input_without_panicking() {
        // Dropped files are hostile: malformed, truncated, and oversized inputs
        // must reject as an `Err` (a wasm panic aborts the instance).
        let oversized_json = format!("{{\"a\":{}", "[".repeat(50_000));
        let oversized_csv = "x,".repeat(200_000);
        let bad_bytes: &[&[u8]] = &[
            b"",
            b"   ",
            b"{",
            b"]",
            b"not a geo file",
            b"null",
            b"42",
            b"bus_i,lat,lon\n",
            b"\xff\xfe\x00\x01garbage",
            oversized_json.as_bytes(),
            oversized_csv.as_bytes(),
        ];
        for bad in bad_bytes {
            assert!(parse_geo_impl(bad, "").is_err());
            assert!(parse_geo_impl(bad, "coords.csv").is_err());
            assert!(parse_geo_impl(bad, "coords.json").is_err());
            assert!(apply_display_geo_impl(&case3_module_json(), bad).is_err());
        }

        let module_json = case3_module_json();
        let layer = {
            let parsed: Value = serde_json::from_str(
                &parse_geo_impl(b"bus_i,lat,lon\n1,33.0,-84.0\n", "c.csv").unwrap(),
            )
            .unwrap();
            parsed["layer"].as_str().unwrap().to_owned()
        };
        // Bad halves of every apply pair reject cleanly.
        for bad in ["", "{", "null", "[]", "not json"] {
            assert!(apply_geo_impl(bad, &layer).is_err());
            assert!(apply_geo_impl(&module_json, bad).is_err());
            assert!(apply_layout_impl(bad, r#"{"1":[0.0,0.0]}"#, "synthetic").is_err());
            assert!(apply_layout_impl(&module_json, bad, "synthetic").is_err());
            assert!(extract_geo_impl(bad).is_err());
        }
        // A layer whose keys match nothing errors instead of silently no-oping.
        let unmatched = {
            let parsed: Value = serde_json::from_str(
                &parse_geo_impl(b"bus_i,lat,lon\n99,33.0,-84.0\n", "c.csv").unwrap(),
            )
            .unwrap();
            parsed["layer"].as_str().unwrap().to_owned()
        };
        assert!(apply_geo_impl(&module_json, &unmatched).is_err());
        // Unknown layout kinds and unmatched layout ids fail closed.
        assert!(apply_layout_impl(&module_json, r#"{"1":[0.0,0.0]}"#, "surveyed").is_err());
        assert!(apply_layout_impl(&module_json, r#"{"99":[0.0,0.0]}"#, "manual").is_err());
        // A coordless case has nothing to extract.
        assert!(extract_geo_impl(&module_json).is_err());
    }

    #[cfg(feature = "sensitivity")]
    #[test]
    fn a_saved_module_carries_the_stamped_layout() {
        // The point of stamping: a case saved after a layout lands carries the
        // coordinates, so reloading it places the case without re-dropping files.
        let module_json = case3_module_json();
        let stamped: Value = serde_json::from_str(
            &apply_layout_impl(
                &module_json,
                r#"{"1":[-84.0,33.0],"2":[-84.1,33.1],"3":[-84.2,33.2]}"#,
                "manual",
            )
            .unwrap(),
        )
        .unwrap();
        let mut study = tellegen::Study::new(
            stamped["module_json"].as_str().unwrap(),
            tellegen::Problem::DcOpf,
        )
        .expect("study");
        study
            .commit(&[tellegen::NetworkEdit::AddLoad {
                bus: tellegen::ElementKey::Id(2),
                p_mw: 5.0,
            }])
            .expect("commit");
        let module_json = study.save_module().expect("save_module");
        assert!(module_json.contains("\"location\""));

        // And ingesting the saved module reads them back: the drop payload is
        // placed with the manual coordinate kind.
        let ingested = crate::ingest_json_drop_value(module_json.as_bytes()).expect("ingest");
        assert_eq!(ingested.payload["has_coords"], true);
        assert_eq!(ingested.payload["coords_kind"], "manual");
        assert_eq!(
            ingested.payload["view"]["buses"].as_array().unwrap().len(),
            3
        );
    }

    #[cfg(feature = "sensitivity")]
    #[test]
    fn live_study_geo_sync_lands_in_the_next_save() {
        // The frontend keeps a built Study alive across a geo apply; syncing the
        // layer through Study::apply_geo_layer makes the next save carry it.
        let module_json = case3_module_json();
        let mut study =
            tellegen::Study::new(&module_json, tellegen::Problem::DcOpf).expect("study");
        assert!(!study.save_module().unwrap().contains("\"location\""));
        let layer = {
            let parsed: Value = serde_json::from_str(
                &parse_geo_impl(
                    b"bus_i,lat,lon\n1,33.0,-84.0\n2,33.1,-84.1\n3,33.2,-84.2\n",
                    "c.csv",
                )
                .unwrap(),
            )
            .unwrap();
            parsed["layer"].as_str().unwrap().to_owned()
        };
        let report = study.apply_geo_layer(&parse_layer(&layer).unwrap());
        assert_eq!(report.matched_buses, 3);
        assert!(study.save_module().unwrap().contains("\"location\""));
    }
}
