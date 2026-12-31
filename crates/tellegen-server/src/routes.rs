//! Reuse long paths from the hosted network only when the original module
//! already contains the exact array the client can reproduce.
use super::NetworkBranch;
use axum::{
    body::Bytes,
    http::{header, HeaderMap, HeaderValue},
};
use flate2::{write::GzEncoder, Compression};
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use std::io::BufWriter;

const PRETTY: &str = "application/json; profile=tellegen-routes-v1";
const COMPACT: &str = "application/json; profile=tellegen-routes-v2";
const LEGACY_OFFER: &str = "application/json; profile=tellegen-routes-v1, application/json";
const OFFER: &str = "application/json; profile=tellegen-routes-v2, application/json; profile=tellegen-routes-v1, application/json";

pub(super) fn accepted(headers: &HeaderMap, profile: &str) -> bool {
    // Older clients always rebuild indented arrays. Never send them v2.
    let mut accepts = headers
        .get_all(header::ACCEPT)
        .iter()
        .map(HeaderValue::as_bytes);
    let first = accepts.next();
    accepts.next().is_none()
        && (first == Some(OFFER.as_bytes())
            || (profile == PRETTY && first == Some(LEGACY_OFFER.as_bytes())))
}

#[derive(Serialize)]
struct Compact<'a> {
    id: String,
    pieces: Vec<Piece<'a>>,
}

#[derive(Serialize)]
#[serde(untagged)]
enum Piece<'a> {
    Literal(&'a str),
    Branch(usize),
}

#[derive(Serialize)]
struct Point {
    x: f64,
    y: f64,
}

fn array(path: &[[f64; 2]], compact: bool) -> Option<String> {
    // Restrict substitutions to non-integral geographic decimals. Integer
    // suffixes, signed zero and exponent notation can differ in JSON.stringify.
    if path.len() <= 2
        || !path
            .iter()
            .flatten()
            .all(|v| (0.001..=180.0).contains(&v.abs()) && v.fract() != 0.0)
    {
        return None;
    }
    let points: Vec<_> = path.iter().map(|&[x, y]| Point { x, y }).collect();
    if compact {
        return serde_json::to_string(&points).ok();
    }
    Some(
        serde_json::to_string_pretty(&points)
            .ok()?
            .replace('\n', "\n          "),
    )
}

pub(super) fn gzip(source: &str, branches: &[NetworkBranch]) -> Option<(&'static str, Bytes)> {
    #[derive(Deserialize)]
    struct Network<'a> {
        #[serde(borrow)]
        branches: Vec<Branch<'a>>,
    }
    #[derive(Deserialize)]
    struct Branch<'a> {
        #[serde(borrow)]
        route: Option<&'a RawValue>,
    }

    if !branches.iter().any(|b| b.path.len() > 2) {
        return None;
    }
    let compact = !source.contains('\n');
    let network = super::module_data::<Network>(source)?;
    let mut literal = 0;
    let mut pieces = Vec::new();
    for (index, row) in network.branches.iter().enumerate() {
        let Some(route) = row.route else { continue };
        let Some(expected) = array(&branches.get(index)?.path, compact) else {
            continue;
        };
        // The borrowed RawValue is the exact span of this branch's route.
        // Keep alternate spellings, extra fields and display-only paths literal.
        if route.get() == expected {
            let start = route
                .get()
                .as_ptr()
                .addr()
                .checked_sub(source.as_ptr().addr())?;
            pieces.push(Piece::Literal(source.get(literal..start)?));
            pieces.push(Piece::Branch(index));
            literal = start + expected.len();
        }
    }
    if pieces.is_empty() {
        return None;
    }
    pieces.push(Piece::Literal(&source[literal..]));
    let payload = Compact {
        id: tellegen::document::content_id(source.as_bytes()),
        pieces,
    };
    let mut writer = BufWriter::new(GzEncoder::new(Vec::new(), Compression::best()));
    serde_json::to_writer(&mut writer, &payload).ok()?;
    let bytes = writer.into_inner().ok()?.finish().ok()?;
    Some((if compact { COMPACT } else { PRETTY }, Bytes::from(bytes)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        build_entry, parse_balanced, router, synthetic_layout, AppState, BranchPathKey,
        BranchPaths, FALLBACK_SPECS,
    };
    use axum::body::{to_bytes, Body};
    use axum::http::Request;
    use std::{io::Read, sync::Arc};
    use tower::ServiceExt;

    #[test]
    fn uncertain_or_changed_paths_stay_literal() {
        let path = [[-85.125, 34.25]; 3];
        assert!(array(&path[..2], true).is_none());
        for x in [-0.0, -85.0, 1e-8, 1e30, f64::NAN, f64::INFINITY] {
            let mut unsafe_path = path;
            unsafe_path[1][0] = x;
            assert!(array(&unsafe_path, true).is_none());
        }
        let branch = NetworkBranch {
            id: 1,
            uid: None,
            from: 1,
            to: 2,
            rate_mw: 10.0,
            status: 1,
            transformer: false,
            editable: true,
            path: path.to_vec(),
        };
        for (compact, profile) in [(false, PRETTY), (true, COMPACT)] {
            let raw = array(&path, compact).unwrap();
            let src = format!(r#"{{"value":{{"data":{{"branches":[{{"route":{raw}}}]}}}}}}"#);
            let branches = std::slice::from_ref(&branch);
            assert_eq!(gzip(&src, branches).unwrap().0, profile);
            assert!(gzip(&src.replacen("34.25", "34.250", 1), branches).is_none());
            assert!(gzip(&src.replace("route", "other"), branches).is_none());
        }
    }

    #[test]
    fn legacy_clients_only_receive_indented_routes() {
        let mut headers = HeaderMap::new();
        headers.insert(header::ACCEPT, HeaderValue::from_static(LEGACY_OFFER));
        assert!(accepted(&headers, PRETTY));
        assert!(!accepted(&headers, COMPACT));
        headers.insert(header::ACCEPT, HeaderValue::from_static(OFFER));
        assert!(accepted(&headers, PRETTY));
        assert!(accepted(&headers, COMPACT));
        headers.append(header::ACCEPT, HeaderValue::from_static(OFFER));
        assert!(!accepted(&headers, COMPACT));
    }

    #[tokio::test]
    async fn routes_require_an_exact_offer_and_gzip_and_restore_the_original_bytes() {
        let spec = &FALLBACK_SPECS[0];
        let module = parse_balanced(spec.text, "<fallback>", "m").unwrap();
        let coords = synthetic_layout(module.value(), spec.bbox);
        let mut paths = BranchPaths::default();
        let long = (0..2048)
            .map(|i| {
                let d = f64::from(i) / 16384.0;
                [-86.125 + d, 34.875 + d]
            })
            .collect();
        paths.insert(vec![BranchPathKey::Id(1)], long);
        paths.insert(vec![BranchPathKey::Id(2)], vec![[-85.0, 34.25]; 3]);
        paths.insert(vec![BranchPathKey::Id(4)], vec![[-85.125, 34.25]; 3]);
        let entry = Arc::new(
            build_entry(spec.id, spec.name, module, coords, Some(paths), true, None).unwrap(),
        );
        let profile = if entry.saved_case.base_input.contains('\n') {
            PRETTY
        } else {
            COMPACT
        };
        let mut state = AppState::load("/definitely/no/tellegen/data".into(), true).unwrap();
        state.cases = Arc::new([(spec.id.into(), entry.clone())].into());
        let app = router(Arc::new(state), None);
        for (offer, encoding, compact) in [
            (OFFER, "gzip", true),
            (OFFER, "identity", false),
            (OFFER, "gzip;q=0, *", false),
            ("application/json", "gzip", false),
            (
                "application/json; profile=tellegen-routes-v1;q=0, application/json",
                "gzip",
                false,
            ),
        ] {
            let res = app
                .clone()
                .oneshot(
                    Request::get("/api/cases/case200/case")
                        .header("accept", offer)
                        .header("accept-encoding", encoding)
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            assert!(res.status().is_success());
            assert_eq!(res.headers()["vary"], "accept, accept-encoding");
            assert_eq!(
                res.headers()["content-type"],
                if compact { profile } else { "application/json" }
            );
            assert_eq!(
                res.headers().contains_key("content-encoding"),
                encoding == "gzip"
            );
            let bytes = to_bytes(res.into_body(), usize::MAX).await.unwrap();
            if !compact {
                let expected = if encoding == "gzip" {
                    &entry.module.gzip
                } else {
                    &entry.module.json
                };
                assert_eq!(&bytes, expected);
                continue;
            }
            assert!(bytes.len() < entry.module.gzip.len());
            let mut wire = String::new();
            flate2::read::GzDecoder::new(&bytes[..])
                .read_to_string(&mut wire)
                .unwrap();
            let body: serde_json::Value = serde_json::from_str(&wire).unwrap();
            assert_eq!(
                body["id"],
                tellegen::document::content_id(&entry.module.json)
            );
            let pieces = body["pieces"].as_array().unwrap();
            assert_eq!(pieces.len(), 5);
            assert_eq!(pieces[1], 0);
            assert_eq!(pieces[3], 3);
            let network: serde_json::Value =
                serde_json::from_slice(&entry.network_json.body.json).unwrap();
            let mut restored = String::new();
            for piece in pieces {
                if let Some(index) = piece.as_u64() {
                    let path = network["branches"][index as usize]["path"]
                        .as_array()
                        .unwrap();
                    let points: Vec<_> = path
                        .iter()
                        .map(|p| serde_json::json!({"x": p[0], "y": p[1]}))
                        .collect();
                    if profile == COMPACT {
                        restored.push_str(&serde_json::to_string(&points).unwrap());
                    } else {
                        restored.push_str(
                            &serde_json::to_string_pretty(&points)
                                .unwrap()
                                .replace('\n', "\n          "),
                        );
                    }
                } else {
                    restored.push_str(piece.as_str().unwrap());
                }
            }
            assert_eq!(restored.as_bytes(), entry.module.json.as_ref());
        }
    }
}
