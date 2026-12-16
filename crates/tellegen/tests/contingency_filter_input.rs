//! A malformed filter must never expand the monitored network silently.
#![cfg(feature = "contingency")]
use serde_json::{from_value, json, to_value};
use tellegen::contingency::{ac::AcScreenOptions, report::ScreenOptions, BranchFilter, KvRange};

#[test]
fn ac_reads_legacy_kv_ranges_and_complete_branch_filters() {
    let kv = KvRange {
        low: 110.,
        high: 237.,
    };
    for (input, expected) in [
        (json!({}), BranchFilter::default()),
        (json!({"monitor_kv":null}), BranchFilter::default()),
        (json!({"monitor_kv":kv}), BranchFilter::new(Some(kv), None)),
        (
            json!({"monitor":{"kv":null,"areas":[7,9]}}),
            BranchFilter::new(None, Some(vec![7, 9])),
        ),
        (
            json!({"monitor":{"kv":kv,"areas":[7,9]}}),
            BranchFilter::new(Some(kv), Some(vec![7, 9])),
        ),
    ] {
        let opts: AcScreenOptions = from_value(input).unwrap();
        assert_eq!(opts.monitor, expected);
        let output: AcScreenOptions = from_value(to_value(&opts).unwrap()).unwrap();
        assert_eq!(output.monitor, expected);
    }
}

#[test]
fn ac_rejects_partial_legacy_ranges_and_ambiguous_filter_shapes() {
    for input in [
        json!({"monitor_kv":{"low":110.}}),
        json!({"monitor_kv":{"low":110.,"high":"230"}}),
        json!({"monitor":{"low":110.,"high":237.,"areas":[7,9]}}),
        json!({"monitor":{"low":110.,"high":237.,"kv":{"low":114.,"high":220.}}}),
    ] {
        assert!(
            from_value::<AcScreenOptions>(input.clone()).is_err(),
            "{input}"
        );
    }
}

#[test]
fn ac_and_dc_reject_unknown_or_incomplete_branch_filter_fields() {
    for filter in [
        json!({"area":[7,9]}),
        json!({"kv":{"low":110.}}),
        json!({"kv":{"low":110.,"high":237.,"areas":[7,9]}}),
        json!({"kv":{"low":110.,"high":237.},"area":[7,9]}),
    ] {
        let input = json!({"monitor":filter});
        assert!(
            from_value::<ScreenOptions>(input.clone()).is_err(),
            "{input}"
        );
        assert!(
            from_value::<AcScreenOptions>(input.clone()).is_err(),
            "{input}"
        );
    }
    let opts: ScreenOptions =
        from_value(json!({"monitor":{"kv":{"low":110.,"high":237.},"areas":[7,9]}})).unwrap();
    assert_eq!(opts.monitor.areas, Some(vec![7, 9]));
    assert_eq!(
        opts.monitor.kv,
        Some(KvRange {
            low: 110.,
            high: 237.
        })
    );
}
