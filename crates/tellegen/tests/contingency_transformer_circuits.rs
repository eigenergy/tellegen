//! Match PSS/E three-winding circuits before lowering the star.
#![cfg(feature = "contingency")]

use powerio::{BalancedNetwork, BusId, Source, SourceFormat};
use serde_json::json;
use tellegen::contingency::{
    engine::Screener, report::ScreenOptions, tara, Basis, ContingencyList, DcModel,
};

fn parallel(status: usize) -> BalancedNetwork {
    let transformer = |ckt: &str, x: f64| {
        json!([41, 72, 93, ckt, 1, 1, 1, status, 0, x, 100, 0, x, 100, 0, x, 100, 1, 1, 1])
    };
    let doc = json!({"network":{
        "caseid":{"fields":["rev","sbase","basfrq"],"data":[35,100,60]},
        "bus":{"fields":["ibus","name","baskv","ide"],"data":[[41,"A",230,3],[72,"B",230,1],[93,"C",230,1]]},
        "generator":{"fields":["ibus","machid","stat","pg","vs","pt","pb"],"data":[[41,"G",1,50,1,100,0]]},
        "load":{"fields":["ibus","loadid","stat","pl"],"data":[[72,"L",1,50]]},
        "acline":{"fields":["ibus","jbus","ckt","rpu","xpu","stat","rate1","rate2","rate3"],"data":[[41,72,"L",0,0.2,1,100,120,140]]},
        "transformer":{
            "fields":["ibus","jbus","kbus","ckt","cw","cz","cm","stat","r1_2","x1_2","sbase1_2","r2_3","x2_3","sbase2_3","r3_1","x3_1","sbase3_1","windv1","windv2","windv3"],
            "data":[transformer("2",0.30),transformer("1",0.15)]
        }
    }});
    let source = Source::from_memory("pair.rawx", serde_json::to_vec(&doc).unwrap()).unwrap();
    let parsed = powerio::parse(source).unwrap();
    tellegen::ir::balanced_module(parsed)
        .unwrap()
        .value()
        .clone()
}

#[test]
fn a_default_circuit_after_a_numbered_one_keeps_its_own_outages_and_labels() {
    for status in [1, 3] {
        let source = parallel(status);
        let model = DcModel::from_network(&source).unwrap();
        let buses = [41, 72, 93].map(BusId);
        let screen = Screener::new(model, Basis::Setpoints).unwrap();
        let m = screen.model();
        let index = m.equipment_index();
        for (row, circuit, x) in [(0, "2", 0.15), (1, "1", 0.30)] {
            assert_eq!(index.transformer_3w_rows(buses, circuit), [row]);
            let legs = &m.transformer_3w_windings[row];
            assert_eq!(legs.len(), if status == 1 { 3 } else { 2 });
            for (j, &leg) in legs.iter().enumerate() {
                let id = m.branch_identity(leg as usize);
                assert_eq!(id.three_winding_circuit.as_deref(), Some(circuit));
                assert_eq!(id.winding, Some(j as u8 + 1));
            }
            let text =
                format!("MONITOR BRANCH FROM BUS 41 TO BUS 72 TO BUS 93 CKT {circuit}\nEND\n");
            let mon = screen
                .tara_monitored(&text, &Default::default(), None)
                .unwrap();
            for (i, &enabled) in mon.branches.iter().enumerate() {
                assert_eq!(enabled, legs.contains(&(i as u32)));
            }
            let text = format!(
                "CONTINGENCY 'trip'\nOPEN THREEWINDING AT BUS 41 TO BUS 72 TO BUS 93 CIRCUIT {circuit}\nEND\nEND\n"
            );
            let list = ContingencyList::parse_con(&text).unwrap();
            let case = &list.cases()[0];
            let mut options = ScreenOptions::default();
            options.flow_table = Some(true);
            let detail = screen.case_detail(case, &options).unwrap();
            assert!(detail.unresolved.is_none(), "{detail:?}");
            let rebuilt = screen.case_brute_force(case, &options).unwrap();
            // The remaining transformer has pair reactance x in parallel with the 0.2 pu line.
            for flows in [&detail.flows, &rebuilt] {
                let line = flows
                    .iter()
                    .find(|f| f.branch == 1)
                    .unwrap_or_else(|| panic!("{flows:?}"));
                assert!((line.pre_mw - 50. / 3.).abs() < 1e-8);
                assert!((line.post_mw - 50. * x / (x + 0.2)).abs() < 1e-8);
            }
            let text = format!(
                "CONTINGENCY 'leg'\nOPEN WND 2 FROM BUS 41 TO BUS 72 TO BUS 93 CKT {circuit}\nEND\nEND\n"
            );
            let list = tara::read_con(&text).unwrap();
            let leg = screen.case_detail(&list.cases()[0], &options).unwrap();
            assert!(leg.unresolved.is_none(), "{leg:?}");
            let report = screen.screen_list(&list, &options).unwrap();
            let mut opened = vec![m.branch_ids[legs[1] as usize]];
            if status == 3 {
                // Winding 3 was already open. A single remaining leg also disconnects.
                opened.push(m.branch_ids[legs[0] as usize]);
            }
            assert_eq!(report.cases[0].branches, opened);
        }
        assert_eq!(m.parsed().transformers_3w(), source.transformers_3w());
    }
}

#[test]
fn positional_circuits_on_other_networks_stay_positional() {
    let mut source = parallel(1);
    *source.source_format_mut() = SourceFormat::Matpower;
    for t in source.transformers_3w_mut() {
        t.extras.remove("id");
    }
    let m = DcModel::from_network(&source).unwrap();
    assert_eq!(m.equipment_index().transformer_3w_ids(), ["1", "2"]);
}

#[test]
fn detailed_and_duplicate_identifiers_are_never_renumbered() {
    let mut source = parallel(1);
    *source.source_format_mut() = SourceFormat::Psse;
    source.transformers_3w_mut()[1].uid = Some("T".into());
    let component = powerio::ComponentId::new("transformer", "T").unwrap();
    let detailed = std::sync::Arc::make_mut(
        source
            .detailed_connectivity_mut()
            .get_or_insert_with(Default::default),
    );
    detailed.component_metadata.push(
        serde_json::from_value(json!({
            "component":component, "properties":{"psse_eqid":"X"}
        }))
        .unwrap(),
    );
    let m = DcModel::from_network(&source).unwrap();
    assert_eq!(m.equipment_index().transformer_3w_ids(), ["2", "X"]);
    source.transformers_3w_mut()[1]
        .extras
        .insert("id".into(), json!("2"));
    let m = DcModel::from_network(&source).unwrap();
    let buses = [41, 72, 93].map(BusId);
    assert_eq!(m.equipment_index().transformer_3w_rows(buses, "2"), [0, 1]);
}
