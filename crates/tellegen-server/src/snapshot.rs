//! The hosted DC snapshot nests the network in the instance and the instance
//! in the solution. Share only byte-identical text, including number spelling.
use super::{SavedCase, SolutionPayload};
use axum::{
    http::{header, HeaderMap, HeaderValue},
    response::{IntoResponse, Response},
    Json,
};
use serde::Serialize;
use tellegen::document::content_id;

const COMPACT: &str = "application/json; profile=tellegen-snapshot-v1";
const ACCEPT: &str = "application/json; profile=tellegen-snapshot-v1, application/json";

#[derive(Serialize)]
struct Compact<'a> {
    base_id: String,
    input: Nested<'a>,
    solution: Nested<'a>,
    view: &'a tellegen::SolveOutput,
    display_solution: &'a SolutionPayload,
}

#[derive(Serialize)]
struct Nested<'a> {
    // Half-open UTF-8 byte range in the preceding module. Each newline in
    // the slice gains two spaces in its new parent.
    start: usize,
    end: usize,
    head: &'a str,
    tail: &'a str,
    id: String,
}

fn nested<'a>(source: &str, target: &'a str, marker: &str) -> Option<Nested<'a>> {
    let (_, data) = source.split_once("\n    \"data\": ")?;
    let start = source.len() - data.len();
    let (body, _) = data.split_once("\n  }")?;
    if !body.starts_with('{') || !body.ends_with('}') {
        return None;
    }
    let (_, mut tail) = target.split_once(marker)?;
    let head = &target[..target.len() - tail.len()];
    // Check the original serializations line by line without allocating a
    // second network or relying on a particular PowerIO version.
    for (i, line) in body.split('\n').enumerate() {
        if i > 0 {
            tail = tail.strip_prefix("\n  ")?;
        }
        tail = tail.strip_prefix(line)?;
    }
    Some(Nested {
        start,
        end: start + body.len(),
        head,
        tail,
        id: content_id(target.as_bytes()),
    })
}

fn compact(case: &SavedCase) -> Option<Compact<'_>> {
    Some(Compact {
        input: nested(&case.base_input, &case.input, "\n      \"network\": ")?,
        solution: nested(&case.input, &case.solution, "\n      \"instance\": ")?,
        base_id: content_id(case.base_input.as_bytes()),
        view: &case.view,
        display_solution: &case.display_solution,
    })
}

pub(super) fn response(case: &SavedCase, headers: &HeaderMap) -> Response {
    // Only the explicit two-format offer opts in. A different serializer,
    // older clients and ordinary JSON requests always get a full snapshot.
    let accepts = headers.get_all(header::ACCEPT);
    let mut result = if accepts
        .iter()
        .map(HeaderValue::as_bytes)
        .eq([ACCEPT.as_bytes()])
    {
        compact(case).map(|body| ([(header::CONTENT_TYPE, COMPACT)], Json(body)).into_response())
    } else {
        None
    }
    .unwrap_or_else(|| Json(case).into_response());
    result
        .headers_mut()
        .append(header::VARY, HeaderValue::from_static("accept"));
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshot_nesting_requires_every_original_byte() {
        let src =
            "préface\n    \"data\": {\n      \"名字\": \"ø\",\n      \"n\": -0.0\n    }\n  }\n}";
        let dst="χ\n      \"network\": {\n        \"名字\": \"ø\",\n        \"n\": -0.0\n      },\n      \"n\": 42";
        let marker = "\n      \"network\": ";
        let delta = nested(src, dst, marker).unwrap();
        let body = src[delta.start..delta.end].replace('\n', "\n  ");
        assert_eq!(format!("{}{}{}", delta.head, body, delta.tail), dst);
        for changed in [
            dst.replace("-0.0", "0.0"),
            dst.replace("名字", "name"),
            dst.replace("\n ", "\n"),
        ] {
            assert!(nested(src, &changed, marker).is_none());
        }
        assert!(nested(&src.replace("data", "other"), dst, marker).is_none());
    }
}
