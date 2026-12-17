//! Reuse long paths from the hosted network only when the original module
//! already contains the exact array the client can reproduce.
use super::NetworkBranch;
use axum::{
    body::Bytes,
    http::{header, HeaderMap, HeaderValue},
};
use flate2::{write::GzEncoder, Compression};
use serde::Serialize;
use std::io::BufWriter;

pub(super) const PROFILE: &str = "application/json; profile=tellegen-routes-v1";
const OFFER: &str = "application/json; profile=tellegen-routes-v1, application/json";

pub(super) fn accepted(headers: &HeaderMap) -> bool {
    headers
        .get_all(header::ACCEPT)
        .iter()
        .map(HeaderValue::as_bytes)
        .eq([OFFER.as_bytes()])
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

fn array(path: &[[f64; 2]]) -> Option<String> {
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
    Some(
        serde_json::to_string_pretty(&points)
            .ok()?
            .replace('\n', "\n          "),
    )
}

pub(super) fn gzip(source: &str, branches: &[NetworkBranch]) -> Option<Bytes> {
    if !branches.iter().any(|b| b.path.len() > 2) {
        return None;
    }
    // Walk the original branch records once. A different layout, extra point
    // fields or a display-only route must leave the source bytes untouched.
    let (_, tail) = source.split_once("\n      \"branches\": [")?;
    let (rows, _) = tail.split_once("\n      ]")?;
    let mut offset = source.len() - tail.len();
    let mut literal = 0;
    let mut pieces = Vec::new();
    for (index, row) in rows.split_inclusive("\n        }").enumerate() {
        offset += row.len();
        let Some((_, route)) = row.split_once("\n          \"route\": ") else {
            continue;
        };
        let Some(expected) = array(&branches.get(index)?.path) else {
            continue;
        };
        if route.starts_with(&expected) {
            let start = offset - route.len();
            pieces.push(Piece::Literal(&source[literal..start]));
            pieces.push(Piece::Branch(index));
            literal = start + expected.len();
        }
    }
    if pieces.is_empty() {
        return None;
    }
    pieces.push(Piece::Literal(&source[literal..]));
    let compact = Compact {
        id: tellegen::document::content_id(source.as_bytes()),
        pieces,
    };
    let mut writer = BufWriter::new(GzEncoder::new(Vec::new(), Compression::best()));
    serde_json::to_writer(&mut writer, &compact).ok()?;
    writer.into_inner().ok()?.finish().ok().map(Bytes::from)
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
        assert!(array(&path[..2]).is_none());
        for x in [-0.0, -85.0, 1e-8, 1e30, f64::NAN, f64::INFINITY] {
            let mut unsafe_path = path;
            unsafe_path[1][0] = x;
            assert!(array(&unsafe_path).is_none());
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
        let src = format!(
            "\n      \"branches\": [\n        {{\n          \"route\": {}\n        }}\n      ]",
            array(&path).unwrap()
        );
        assert!(gzip(&src, std::slice::from_ref(&branch)).is_some());
        assert!(gzip(&src.replacen("34.25", "34.250", 1), &[branch]).is_none());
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
                if compact { PROFILE } else { "application/json" }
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
                    restored.push_str(
                        &serde_json::to_string_pretty(&points)
                            .unwrap()
                            .replace('\n', "\n          "),
                    );
                } else {
                    restored.push_str(piece.as_str().unwrap());
                }
            }
            assert_eq!(restored.as_bytes(), entry.module.json.as_ref());
        }
    }
}
