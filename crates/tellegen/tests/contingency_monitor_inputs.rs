//! A narrower or excluded scope cannot make invalid limits valid.
#![cfg(feature = "contingency")]
use powerio::{
    BalancedNetwork, Branch, Bus, BusId, BusType, Generator, MonitorScope, MonitorStatement,
};
use tellegen::contingency::{parse_mon, parse_sub, tara, DcModel, Monitored, SubsystemSet};

fn study() -> (DcModel, SubsystemSet) {
    let buses = vec![
        Bus::new(BusId(41), BusType::Ref, 230.),
        Bus::new(BusId(72), BusType::Pq, 230.),
    ];
    let mut net = BalancedNetwork::in_memory(
        "limits",
        100.,
        buses,
        vec![Branch::new(BusId(41), BusId(72), 0., 0.2)],
    );
    net.generators_mut().push(Generator::new(BusId(41)));
    let (sub, _) = parse_sub("SUBSYSTEM 'All'\nBUS 41\nBUS 72\nEND\nEND\n").unwrap();
    (DcModel::from_network(&net).unwrap(), sub)
}
#[test]
fn check_each_voltage_statement_before_combining_scopes() {
    let (dc, sub) = study();
    let valid = "MONITOR VOLTAGE RANGE SUBSYSTEM 'All' 0.95 1.05 0.97 1.03";
    let narrow = "MONITOR VOLTAGE DEVIATION SUBSYSTEM 'All' 0.09 0.1";
    for first in [
        "MONITOR VOLTAGE RANGE SUBSYSTEM 'All' -1 1.1",
        "MONITOR VOLTAGE RANGE SUBSYSTEM 'All' 0.9 1.1 -1 1.05",
        "MONITOR VOLTAGE RANGE SUBSYSTEM 'All' 0.9 inf",
        "MONITOR VOLTAGE DEVIATION SUBSYSTEM 'All' inf",
    ] {
        let text = format!("{first}\n{valid}\n{narrow}\nEND\n");
        let (mon, _) = parse_mon(&text).unwrap();
        assert!(Monitored::resolve_dc(&dc, &mon, &sub).is_err(), "{text}");
        let err = tara::read_mon(&dc, &text, &sub).unwrap_err();
        assert!(err.contains("line 1"), "{err}");
    }
    let text = format!("{valid}\n{narrow}\nEND\n");
    let (mon, _) = parse_mon(&text).unwrap();
    assert_eq!(
        Monitored::resolve_dc(&dc, &mon, &sub).unwrap().band(1),
        Some((0.95, 1.05))
    );
    assert_eq!(
        tara::read_mon(&dc, &text, &sub).unwrap().base_band(1),
        Some((0.97, 1.03))
    );
}
#[test]
fn invalid_voltage_selectors_fail_even_on_empty_or_excluded_scopes() {
    let (dc, sub) = study();
    let excluded = tara::Exclusions::parse("EXCLUDE BUS 72").unwrap();
    for text in [
        "MONITOR VOLTAGE RANGE SUBSYSTEM 'All' KV NaN 0.9 1.1",
        "MONITOR VOLTAGE RANGE SUBSYSTEM 'All' KV 500 -1 1.1",
        "MONITOR VOLTAGE RANGE BUS 72 -1 1.1",
    ] {
        let err =
            tara::monitored(&dc, &format!("{text}\nEND\n"), &sub, Some(&excluded)).unwrap_err();
        assert!(err.contains("line 1"), "{err}");
    }
    for statement in [
        MonitorStatement::VoltageRange {
            scope: MonitorScope::Kv { kv: f64::NAN },
            vmin: 0.9,
            vmax: 1.1,
        },
        MonitorStatement::VoltageDeviation {
            scope: MonitorScope::Kv { kv: 500. },
            down: f64::INFINITY,
            up: None,
        },
        MonitorStatement::TiesFromSubsystemKvRange {
            subsystem: "All".into(),
            kv_range: (-1., 230.),
        },
    ] {
        let mut set = powerio::MonitoredSet::default();
        set.statements.push(statement);
        assert!(Monitored::resolve_dc(&dc, &set, &sub).is_err());
    }
}
