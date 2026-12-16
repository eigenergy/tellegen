//! The `parse` operation's coordinates: the file's map units, and longitude
//! and latitude when the caller names the projected coordinate system.

use serde_json::{json, Value};
use tellegen_water::api::call;

/// Two junctions fed by a reservoir, in GDA2020 / MGA zone 55 metres
/// (north Queensland), with a pipe vertex.
const NETWORK: &str = "[JUNCTIONS]
J1 10 1
J2 12 1
[RESERVOIRS]
R 50
[PIPES]
P1 R J1 500 300 100 0 Open
P2 J1 J2 500 200 100 0 Open
[COORDINATES]
R 478982.8975 7870391.6169
J1 479482.8975 7870391.6169
J2 479982.8975 7870891.6169
[VERTICES]
P2 479700 7870500
[BACKDROP]
UNITS Meters
[END]
";

fn parse(crs: Option<&str>) -> Result<Value, String> {
    let mut args = json!({ "text": NETWORK });
    if let Some(c) = crs {
        args["crs"] = json!(c);
    }
    call("parse", &args.to_string(), None).map(|s| serde_json::from_str(&s).unwrap())
}

#[test]
fn reports_the_map_units_and_keeps_coordinates_without_a_crs() {
    let v = parse(None).unwrap();
    assert_eq!(v["map_units"], "meters");
    assert!(v["crs"].is_null());
    let r = v["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["id"] == "R")
        .unwrap();
    assert_eq!(r["x"], 478_982.897_5);
}

#[test]
fn converts_to_longitude_and_latitude_with_a_crs() {
    let v = parse(Some("EPSG:7855")).unwrap();
    assert_eq!(v["crs"]["code"], "EPSG:7855");
    assert_eq!(v["crs"]["name"], "GDA2020 / MGA zone 55");
    let nodes = v["nodes"].as_array().unwrap();
    let r = nodes.iter().find(|n| n["id"] == "R").unwrap();
    // PROJ's longitude and latitude of these MGA coordinates.
    assert!((r["x"].as_f64().unwrap() - 146.8).abs() < 1e-8);
    assert!((r["y"].as_f64().unwrap() + 19.26).abs() < 1e-8);
    let p2 = v["links"]
        .as_array()
        .unwrap()
        .iter()
        .find(|l| l["id"] == "P2")
        .unwrap();
    let [x, y] = [
        p2["vertices"][0][0].as_f64().unwrap(),
        p2["vertices"][0][1].as_f64().unwrap(),
    ];
    assert!(
        (146.80..146.82).contains(&x) && (-19.26..-19.25).contains(&y),
        "{x}, {y}"
    );
}

#[test]
fn rejects_a_coordinate_system_it_cannot_convert() {
    let e = parse(Some("EPSG:27700")).unwrap_err();
    assert!(e.contains("EPSG:27700"), "{e}");
}

/// A canonical `.geo.json` layer, as the main engine's reader writes it.
fn layer(space: &str, crs: Option<&str>, features: Value) -> String {
    let mut member = json!({ "space": space });
    if let Some(c) = crs {
        member["crs"] = json!(c);
    }
    json!({ "type": "FeatureCollection", "powerio_geo": member, "features": features }).to_string()
}

fn point(id: &str, x: f64, y: f64) -> Value {
    json!({ "type": "Feature", "properties": { "target": "bus", "id": id },
            "geometry": { "type": "Point", "coordinates": [x, y] } })
}

fn parse_with(crs: Option<&str>, layers: &[String]) -> Result<Value, String> {
    let mut args =
        json!({ "text": NETWORK.replace("[BACKDROP]\nUNITS Meters\n", ""), "layers": layers });
    if let Some(c) = crs {
        args["crs"] = json!(c);
    }
    call("parse", &args.to_string(), None).map(|s| serde_json::from_str(&s).unwrap())
}

fn node<'a>(v: &'a Value, id: &str) -> &'a Value {
    v["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["id"] == id)
        .unwrap()
}

#[test]
fn a_projected_layer_places_nodes_and_lends_its_system() {
    // R moves 500 m west; a route for P2 named only by its ends, stated
    // backwards, with one interior vertex; one feature matches nothing.
    let l = layer(
        "projected",
        Some("EPSG:7855"),
        json!([
            point("R", 478482.8975, 7870391.6169),
            point("nowhere", 0.0, 0.0),
            { "type": "Feature", "properties": { "target": "branch", "from": "J2", "to": "J1" },
              "geometry": { "type": "LineString", "coordinates":
                [[479982.8975, 7870891.6169], [479900.0, 7870600.0], [479482.8975, 7870391.6169]] } }
        ]),
    );
    let v = parse_with(None, &[l]).unwrap();
    assert_eq!(v["crs"]["code"], "EPSG:7855");
    let g = &v["geo"];
    assert_eq!(g["matched_nodes"], 1);
    assert_eq!(g["matched_links"], 1);
    assert_eq!(g["unmatched_features"], 1);
    assert_eq!(g["unlocated_nodes"], 0);
    assert_eq!(g["crs_adopted"], "EPSG:7855");
    // R from the layer, J1 from the file, both converted.
    let r = node(&v, "R");
    assert!(r["x"].as_f64().unwrap() < 146.8 && (r["y"].as_f64().unwrap() + 19.26).abs() < 1e-3);
    assert!((node(&v, "J1")["y"].as_f64().unwrap() + 19.26).abs() < 1e-3);
    // P2 runs J1 → J2, so the reversed route's vertex is its only interior one.
    let p2 = v["links"]
        .as_array()
        .unwrap()
        .iter()
        .find(|l| l["id"] == "P2")
        .unwrap();
    assert_eq!(p2["vertices"].as_array().unwrap().len(), 1);
}

#[test]
fn a_geographic_layer_drops_file_coordinates_of_unknown_system() {
    let l = layer(
        "geographic",
        None,
        json!([point("R", 146.8, -19.26), point("J1", 146.805, -19.26)]),
    );
    let v = parse_with(None, &[l]).unwrap();
    assert_eq!(v["crs"]["code"], "EPSG:4326");
    assert_eq!(v["geo"]["crs_adopted"], Value::Null);
    // J2's file coordinates are MGA metres in an unnamed system: left out.
    assert!(node(&v, "J2")["x"].is_null());
    assert_eq!(v["geo"]["unlocated_nodes"], 1);
    // Naming the file's system brings J2 back.
    let l = layer("geographic", None, json!([point("R", 146.8, -19.26)]));
    let v = parse_with(Some("EPSG:7855"), &[l]).unwrap();
    assert_eq!(v["geo"]["unlocated_nodes"], 0);
}

#[test]
fn layers_merge_and_must_agree() {
    let nodes = layer(
        "projected",
        Some("EPSG:7855"),
        json!([point("R", 478482.0, 7870391.0)]),
    );
    let more = layer(
        "projected",
        Some("EPSG:7855"),
        json!([point("j2", 479982.0, 7870891.0)]),
    );
    let v = parse_with(None, &[nodes.clone(), more]).unwrap();
    // `j2` matches J2 ignoring case.
    assert_eq!(v["geo"]["matched_nodes"], 2);
    let other = layer(
        "projected",
        Some("EPSG:7856"),
        json!([point("J1", 0.0, 0.0)]),
    );
    assert!(parse_with(None, &[nodes, other])
        .unwrap_err()
        .contains("disagree"));
}

#[test]
fn a_layer_matching_nothing_is_an_error() {
    let l = layer("geographic", None, json!([point("X", 146.8, -19.26)]));
    assert!(parse_with(None, &[l])
        .unwrap_err()
        .contains("no water network elements matched"));
}

/// A `[COORDINATES]` comment naming the system converts the coordinates
/// without the caller naming it; a system the caller names wins, and one
/// the reader cannot convert is reported and leaves them as they are.
#[test]
fn the_file_can_name_its_coordinate_system() {
    let with = |comment: &str| {
        let text = NETWORK.replacen("[COORDINATES]", &format!("[COORDINATES]\n;{comment}"), 1);
        move |crs: Option<&str>| {
            let mut args = json!({ "text": text });
            if let Some(c) = crs {
                args["crs"] = json!(c);
            }
            call("parse", &args.to_string(), None)
                .map(|s| serde_json::from_str::<Value>(&s).unwrap())
                .unwrap()
        }
    };
    let r_x = |v: &Value| {
        v["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|n| n["id"] == "R")
            .unwrap()["x"]
            .as_f64()
            .unwrap()
    };

    let named = with("EPSG:7855 GDA2020 / MGA zone 55");
    let v = named(None);
    assert_eq!(v["crs"]["code"], "EPSG:7855");
    assert_eq!(v["crs"]["source"], "file");
    assert!((r_x(&v) - 146.8).abs() < 1e-8);

    let v = named(Some("EPSG:7856"));
    assert_eq!(v["crs"]["code"], "EPSG:7856");
    assert_eq!(v["crs"]["source"], "caller");

    let v = with("EPSG:2056")(None);
    assert!(v["crs"].is_null());
    assert_eq!(r_x(&v), 478_982.897_5);
    assert!(v["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .any(|d| d["message"].as_str().unwrap().contains("EPSG:2056")));
}

#[test]
fn a_named_but_unknown_projection_cannot_borrow_a_different_one() {
    let parse_pair = |file_code: &str, layer_code: &str| {
        let text = NETWORK.replacen("[COORDINATES]", &format!("[COORDINATES]\n;{file_code}"), 1);
        let external = layer(
            "projected",
            Some(layer_code),
            json!([point("R", 478482.8975, 7870391.6169)]),
        );
        let args = json!({ "text": text, "layers": [external] });
        serde_json::from_str::<Value>(&call("parse", &args.to_string(), None).unwrap()).unwrap()
    };
    // A valid layer can still place the matching node, not its neighbours.
    let v = parse_pair("EPSG:2056", "EPSG:7855");
    assert!(node(&v, "J1")["x"].is_null());
    assert!(node(&v, "R")["x"].as_f64().unwrap() < 146.8);
    assert!(v["geo"]["crs_adopted"].is_null());
    // An unknown layer cannot move the node that the input already locates.
    let v = parse_pair("EPSG:7855", "EPSG:2056");
    assert!((node(&v, "R")["x"].as_f64().unwrap() - 146.8).abs() < 1e-8);
    assert!(v["geo"]["notes"]
        .as_array()
        .unwrap()
        .iter()
        .any(|d| d.as_str().unwrap().contains("2056")));
}
