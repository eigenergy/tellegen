//! An equal-angle snapshot does not determine the transfer on a retained tie.
#![cfg(feature = "contingency")]
use powerio::{BalancedNetwork, Source, SourceFormat};
use tellegen::contingency::{prepare, stated::stated_flows, DcModel, Prepare};

fn raw(general: &str) -> BalancedNetwork {
    let data = format!(
        "0,100,34,0,0,60
Tie
Supply
{general}0 / END OF SYSTEM-WIDE DATA, BEGIN BUS DATA
41,'A',230,3,1,1,1,1,0
72,'B',230,1,1,1,1,1,0
0 / END OF BUS DATA, BEGIN LOAD DATA
72,'1',1,1,1,50,16
0 / END OF LOAD DATA, BEGIN FIXED SHUNT DATA
0 / END OF FIXED SHUNT DATA, BEGIN GENERATOR DATA
41,'1',50,0,100,-100,1,0,100,0,0.2,0,0,1,1,100,150,0
0 / END OF GENERATOR DATA, BEGIN BRANCH DATA
41,72,'1',0,0.00005,0,'L',100,100,100,0,0,0,0,0,0,0,0,0,0,0,0,0,1,1,0
0 / END OF BRANCH DATA, BEGIN TRANSFORMER DATA
0 / END OF TRANSFORMER DATA
Q
"
    );
    let source = Source::from_memory("tie.raw", data.into_bytes()).unwrap();
    let module = tellegen::ir::balanced_module(powerio::parse(source).unwrap()).unwrap();
    module.value().clone()
}

fn check(net: &BalancedNetwork, tie: bool) {
    let dc = DcModel::from_network(net).unwrap();
    let state = stated_flows(&dc).unwrap();
    // With the load supplied and both angles zero the transfer must be
    // recovered by bus balance when the retained line is a PSS/E tie.
    let power = if tie { 0.5 } else { 0. };
    assert!((state.from[0] - power).abs() < 1e-10, "{:?}", state);
    assert!((state.to[0] + power).abs() < 1e-10);
    assert!((state.check.worst.unwrap().1.abs() - (0.5 - power)).abs() < 1e-10);
    assert_eq!(state.check.ties, usize::from(tie));
    assert_eq!(dc.preparation.zero_impedance_lines, usize::from(tie));
    let model = tellegen::contingency::ac::AcModel::from_network(net).unwrap();
    assert_eq!(model.zero_z.line, [tie]);
    assert_eq!(model.zero_z.label[0] == model.zero_z.label[1], tie);
}

#[test]
fn omitted_and_disabled_psse_thresholds_differ_without_merging_buses() {
    let absent = raw("");
    let zero = raw("GENERAL, THRSHZ=0\n");
    for net in [&absent, &zero] {
        let p = prepare(net, &Prepare::planning()).unwrap();
        assert_eq!(p.report().merged_buses, 0);
    }
    check(&zero, false);
    check(&raw("GENERAL, THRSHZ=0.00005\n"), true);
    check(&absent, true);
}

#[test]
fn psse_default_respects_equipment_identity_and_input_units() {
    let mut net = raw("");
    *net.source_format_mut() = SourceFormat::Matpower;
    check(&net, false);
    *net.source_format_mut() = SourceFormat::PsseRawx;
    net.branches_mut()[0].tap = 1.;
    check(&net, false);
    net.branches_mut()[0].tap = 0.;
    net.branches_mut()[0].x = -0.0001;
    check(&net, true);
    net.branches_mut()[0].x = -0.0001001;
    check(&net, false);
    let mut normalized = raw("").to_normalized().unwrap();
    assert!(normalized.is_normalized());
    normalized.branches_mut()[0].tap = 0.;
    check(&normalized, false);
}
