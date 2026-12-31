//! The hosted DC snapshot nests the network in the instance and the instance
//! in the solution. Share only byte-identical text, including number spelling.
use super::{SavedCase, SolutionPayload};
use axum::{
    http::{header, HeaderMap, HeaderValue},
    response::{IntoResponse, Response},
    Json,
};
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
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

fn nested<'a>(source: &str, target: &'a str) -> Option<Nested<'a>> {
    #[derive(Deserialize)]
    struct Parent<'a> {
        #[serde(borrow, rename = "network", alias = "instance")]
        child: &'a RawValue,
    }

    let body = super::module_data::<&RawValue>(source)?.get();
    if !body.starts_with('{') {
        return None;
    }
    let child = super::module_data::<Parent>(target)?.child.get();
    // The client adds two spaces after each newline. In compact IR this is
    // an exact copy. Check the entire slice before offering either form.
    let mut rest = child;
    for (i, line) in body.split('\n').enumerate() {
        if i > 0 {
            rest = rest.strip_prefix("\n  ")?;
        }
        rest = rest.strip_prefix(line)?;
    }
    if !rest.is_empty() {
        return None;
    }
    let start = source.find(body)?;
    let (head, tail) = target.split_once(child)?;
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
        input: nested(&case.base_input, &case.input)?,
        solution: nested(&case.input, &case.solution)?,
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
        for indent in [false, true] {
            let encode = |v: serde_json::Value| {
                if indent {
                    serde_json::to_string_pretty(&v).unwrap()
                } else {
                    v.to_string()
                }
            };
            let data = serde_json::json!({"名字": "ø } ]", "n": -0.0, "nested": [{"data": 1}]});
            let src = encode(serde_json::json!({"préface":"χ", "value":{"data":data}}));
            for field in ["network", "instance"] {
                let dst = encode(serde_json::json!({"value":{"data":{(field):data,"n":42}}}));
                let delta = nested(&src, &dst).unwrap();
                let body = src[delta.start..delta.end].replace('\n', "\n  ");
                assert_eq!(format!("{}{}{}", delta.head, body, delta.tail), dst);
                for changed in [
                    dst.replace("-0.0", "0.0"),
                    dst.replace("名字", "name"),
                    dst.replace("-0.0", " -0.0"),
                ] {
                    assert!(nested(&src, &changed).is_none());
                }
                assert!(nested(&src.replace("data", "other"), &dst).is_none());
            }
        }
    }
}
