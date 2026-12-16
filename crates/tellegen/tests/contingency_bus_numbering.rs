//! Legacy reports may predate the distinction between source and survivor buses.
#![cfg(feature = "contingency")]
use powerio::{BalancedNetwork, Branch, Bus, BusId, BusType, Generator, Load};
use serde::{de::DeserializeOwned, Serialize};
use serde_json::{from_value, to_value};
use tellegen::contingency::{
    ac::{AcModel, AcScreenOptions, AcScreener, CpfOptions, PowerFlowReport},
    engine::Screener,
    report::ScreenOptions,
    Basis, ContingencyList, DcModel, Hvdc, IslandChoice, MergeRule, Prepare, Rating,
};

fn check<T: Serialize + DeserializeOwned>(report: &T, expected: &str) {
    let mut row = to_value(report).unwrap();
    assert_eq!(row["bus_numbering"], expected);
    let restored: T = from_value(row.clone()).unwrap();
    assert_eq!(to_value(&restored).unwrap()["bus_numbering"], expected);
    row.as_object_mut().unwrap().remove("bus_numbering");
    let legacy: T = from_value(row).unwrap();
    let output = to_value(&legacy).unwrap();
    assert_eq!(
        output["bus_numbering"],
        "unknown",
        "{}",
        std::any::type_name::<T>()
    );
    let restored: T = from_value(output).unwrap();
    assert_eq!(to_value(restored).unwrap()["bus_numbering"], "unknown");
}

fn study(x: f64, expected: &str) {
    let (a, b, c) = (BusId(41), BusId(72), BusId(93));
    let buses = vec![
        Bus::new(a, BusType::Ref, 230.),
        Bus::new(b, BusType::Pq, 230.),
        Bus::new(c, BusType::Pq, 230.),
    ];
    let lines = vec![
        Branch::new(a, b, 0., 0.2),
        Branch::new(b, c, 0., x),
        Branch::new(a, c, 0., 0.3),
    ];
    let mut net = BalancedNetwork::in_memory("triangle", 100., buses, lines);
    net.loads_mut().push(Load::new(c, 20., 4.));
    let mut gen = Generator::new(a);
    gen.pg = 20.;
    gen.pmax = 100.;
    net.generators_mut().push(gen);
    let list = ContingencyList::parse_con(
        "CONTINGENCY 'open'\nOPEN LINE FROM BUS 41 TO BUS 72 CKT 1\nEND\nEND\n",
    )
    .unwrap();
    let prep = Prepare::new(MergeRule::Exact, IslandChoice::Whole, Hvdc::Inject);
    let d = ScreenOptions::default();
    let dc = Screener::new(DcModel::prepared(&net, &prep).unwrap(), Basis::Setpoints).unwrap();
    check(&dc.operating_point(&d).unwrap(), expected);
    check(&dc.screen_list(&list, &d).unwrap(), expected);
    let o = AcScreenOptions::default();
    let ac = AcScreener::new(
        AcModel::prepared(&net, &prep).unwrap(),
        Basis::Setpoints,
        &o.pf,
    )
    .unwrap();
    check(&ac.model().dc.preparation, expected);
    check(
        &PowerFlowReport::new(ac.model(), ac.base(), Rating::A).unwrap(),
        expected,
    );
    check(&ac.screen_all(&o).unwrap(), expected);
    check(&ac.screen_list(&list, &o).unwrap(), expected);
    let event = &list.cases()[0];
    check(&ac.case_detail(event, &o).unwrap(), expected);
    check(
        &ac.continuation(event, &o, &CpfOptions::default())
            .unwrap()
            .trace,
        expected,
    );
}

#[test]
fn source_numbering_requires_explicit_provenance() {
    study(0.1, "source");
}

#[test]
fn legacy_reports_cannot_claim_merged_buses_are_source_buses() {
    study(0., "survivor");
}
