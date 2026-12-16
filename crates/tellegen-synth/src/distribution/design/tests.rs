use super::*;
use crate::distribution::{plan, Settings};
use crate::Region;

const STREETS: &str = include_str!("../circuit/synthetic-streets.json");

fn request() -> Request {
    Request {
        region: Region::bbox(-0.1, -0.1, 1.1, 0.1, "street"),
        seed: 73,
        settings: Settings::default(),
    }
}

// One long 4.16 kV trunk with a large three-phase customer at the far end.
const WEAK: &str = include_str!("weak-street.json");

#[test]
fn session_steps_once_per_feeder_operating_point_and_is_repeatable() {
    let mut r = request();
    r.settings.feeder_kw = 100.;
    let mut s = Session::new(r.clone(), STREETS, None).unwrap();
    assert_eq!(s.progress(), Progress::Inputs);
    assert!(s.report().is_err());
    assert!(s.snapshot(0, Demand::Hour(1)).is_err());
    assert_eq!(s.step().unwrap(), Progress::Territories);
    for feeder in 0..3 {
        assert_eq!(s.step().unwrap(), Progress::Route { feeder });
    }
    for feeder in 0..3 {
        assert_eq!(
            s.step().unwrap(),
            Progress::Peak {
                feeder,
                revision: 0
            }
        );
        assert_eq!(
            s.step().unwrap(),
            Progress::Light {
                feeder,
                revision: 0
            }
        );
    }
    assert_eq!(s.step().unwrap(), Progress::Done);
    assert!(s.step().is_err());
    let report = s.report().unwrap();
    assert!(report.passed);
    assert_eq!(
        report.feeders.iter().map(|r| r.customers).sum::<usize>(),
        12
    );
    let replay = Session::new(r, STREETS, None).unwrap().finish().unwrap();
    assert_eq!(report, replay);
    for i in [2, 0, 1] {
        let n = s.snapshot(i, Demand::Hour(17)).unwrap();
        let base = s.snapshot(i, Demand::Fraction(1.)).unwrap();
        assert_eq!(n.lines(), base.lines());
        assert_eq!(n.transformers(), base.transformers());
    }
    assert!(s.snapshot(3, Demand::Hour(0)).is_err());
}

#[test]
fn one_weak_bus_revises_the_path_and_both_checks_replay_on_the_returned_design() {
    let streets = WEAK;
    let p = plan(request(), streets, None).unwrap();
    let original = p.circuit(0, 1.).unwrap();
    let mut s = Session::new(request(), streets, None).unwrap();
    let report = s.finish().unwrap();
    let f = &report.feeders[0];
    assert!(report.passed);
    assert_eq!(f.corrections.len(), 1);
    let fix = &f.corrections[0];
    assert_eq!(fix.reason, Reason::LowVoltage);
    assert_eq!(fix.after_check, 0);
    assert_eq!(fix.bus, "meter_0");
    assert_eq!(fix.lines, 2);
    assert_eq!(fix.transformer.as_deref(), Some("xf_0"));
    assert_eq!(f.checks.len(), 3);
    assert!(f.checks[0].min_service.pu < 0.95);
    for (i, demand) in [Demand::Fraction(1.), Demand::Fraction(0.3)]
        .into_iter()
        .enumerate()
    {
        let n = s.snapshot(0, demand).unwrap();
        assert_eq!(n.extras()["synth"]["corrections"], json!(f.corrections));
        let before = &original.lines()[0];
        let after = &n.lines()[0];
        let a = original.linecode(&before.linecode).unwrap();
        let b = n.linecode(&after.linecode).unwrap();
        assert_eq!(2. * b.r_series[0][0], a.r_series[0][0]);
        assert_eq!(2. * b.x_series[0][0], a.x_series[0][0]);
        assert_eq!(b.b_from[0][0], 2. * a.b_from[0][0]);
        assert_eq!(
            b.i_max.as_ref().unwrap()[0],
            2. * a.i_max.as_ref().unwrap()[0]
        );
        assert!(
            n.transformers()[0].windings[0].s_rating
                > original.transformers()[0].windings[0].s_rating
        );
        let c = check::run(&p.feeders[0], n, demand).unwrap().0;
        assert_eq!(c, f.checks[i + 1]);
        assert!(c.passed());
    }
}

#[test]
fn solver_divergence_is_reported_and_never_yields_a_qualified_case() {
    let mut remote: serde_json::Value = serde_json::from_str(WEAK).unwrap();
    for way in [1, 2] {
        for point in remote["elements"][way]["geometry"].as_array_mut().unwrap() {
            let x = point["lon"].as_f64().unwrap();
            if x > 0. {
                point["lon"] = json!(x + 0.17);
            }
        }
    }
    let mut s = Session::new(request(), &remote.to_string(), None).unwrap();
    let r = s.finish().unwrap();
    assert!(!r.passed);
    let bad = &r.feeders[0];
    assert!(!bad.passed && bad.checks.is_empty());
    assert!(bad.stopped.as_ref().unwrap().contains("did not converge"));
    assert!(s.snapshot(0, Demand::Fraction(1.)).is_err());
}

#[test]
fn a_bad_extract_stops_the_session() {
    let mut s = Session::new(request(), "{}", None).unwrap();
    assert!(s.step().is_err());
    assert_eq!(s.progress(), Progress::Failed);
    assert!(s.finish().is_err());
}

#[test]
fn a_thermal_violation_only_changes_the_affected_device() {
    let p = plan(request(), STREETS, None).unwrap();
    let n = p.circuit(0, 1.).unwrap();
    let mut c = p.check(0, Demand::Fraction(1.)).unwrap();
    let mut t = Trial::default();
    c.line.ratio = 1.01;
    let line = t.reinforce(&c, &n).unwrap();
    assert_eq!(line.reason, Reason::LineCurrent);
    assert_eq!(line.lines, 1);
    assert!(line.transformer.is_none());
    assert_eq!(t.upgrades.lines.len(), 1);
    assert!(t.upgrades.transformers.is_empty());
    c.line.ratio = 1.;
    c.winding.ratio = 1.01;
    let xf = t.reinforce(&c, &n).unwrap();
    assert_eq!(xf.reason, Reason::WindingRating);
    assert_eq!(xf.transformer.as_deref(), Some(c.winding.element.as_str()));
    assert_eq!(t.upgrades.transformers.len(), 1);
}

#[test]
fn four_independent_weak_paths_exhaust_the_three_revision_budget() {
    let weak: serde_json::Value = serde_json::from_str(WEAK).unwrap();
    let mut elements = vec![weak["elements"][0].clone()];
    for ray in 0..4 {
        for k in [1, 2] {
            let mut item = weak["elements"][k].clone();
            item["id"] = json!(elements.len() + 1);
            for point in item["geometry"].as_array_mut().unwrap() {
                let mut x = point["lon"].as_f64().unwrap();
                let mut y = point["lat"].as_f64().unwrap();
                for _ in 0..ray {
                    (x, y) = (-y, x);
                }
                *point = json!({"lon":x,"lat":y});
            }
            elements.push(item);
        }
    }
    let streets = json!({"elements":elements}).to_string();
    let mut s = Session::new(request(), &streets, None).unwrap();
    let report = s.finish().unwrap();
    assert!(!report.passed);
    let f = &report.feeders[0];
    assert_eq!(f.checks.len(), 4);
    assert_eq!(f.corrections.len(), 3);
    assert_eq!(
        f.corrections
            .iter()
            .map(|c| &c.bus)
            .collect::<std::collections::BTreeSet<_>>()
            .len(),
        3
    );
    assert!(f.stopped.as_ref().unwrap().contains("three revisions"));
    assert!(s.snapshot(0, Demand::Fraction(1.)).is_err());
}
