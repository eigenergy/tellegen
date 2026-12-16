#![cfg(feature = "ots")]

use tellegen::ots::{OtsModel, OtsSearch};

#[test]
fn callers_can_construct_a_search_without_solver_controls() {
    let search = OtsSearch {
        model: OtsModel::Dcots,
        best: None,
        initial_objective: None,
        exhausted: false,
        visited: 0,
        policy_rejected: 0,
        solved: 0,
        infeasible: 0,
        failed: 0,
        first_failure: None,
    };
    let report = serde_json::to_value(search).unwrap();
    assert_eq!(report["model"], "dcots");
    assert!(report.get("stopped").is_none());
}
