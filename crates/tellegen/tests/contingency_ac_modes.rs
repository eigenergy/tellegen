//! Switched-shunt modes use the same voltage controls in RAW and RAWX.
#![cfg(feature = "contingency")]

use serde_json::json;
use tellegen::contingency::{
    ac::{power_flow, AcModel, Adjust, PfOptions, PfStatus, Start},
    Basis,
};

fn raw(mode: usize) -> Vec<u8> {
    // Revision 33, with no transformers through FACTS devices.
    format!(
        "0,100,33,0,0,60
Bank
Two bus
41,'A',230,3,1,1,1,1,0
72,'B',230,1,1,1,1,1,0
0 / END OF BUS DATA, BEGIN LOAD DATA
72,'1',1,1,1,50,16
0 / END OF LOAD DATA, BEGIN FIXED SHUNT DATA
0 / END OF FIXED SHUNT DATA, BEGIN GENERATOR DATA
41,'1',50,0,100,-100,1,0,100,0,0.2,0,0,1,1,100,150,0
0 / END OF GENERATOR DATA, BEGIN BRANCH DATA
41,72,'1',0,0.2,0,100,100,100,0,0,0,0,1
0 / END OF BRANCH DATA, BEGIN TRANSFORMER DATA
0 / END OF TRANSFORMER DATA, BEGIN AREA DATA
0 / END OF AREA DATA, BEGIN TWO-TERMINAL DC DATA
0 / END OF TWO-TERMINAL DC DATA, BEGIN VSC DC LINE DATA
0 / END OF VSC DC LINE DATA, BEGIN IMPEDANCE CORRECTION DATA
0 / END OF IMPEDANCE CORRECTION DATA, BEGIN MULTI-TERMINAL DC DATA
0 / END OF MULTI-TERMINAL DC DATA, BEGIN MULTI-SECTION LINE DATA
0 / END OF MULTI-SECTION LINE DATA, BEGIN ZONE DATA
0 / END OF ZONE DATA, BEGIN INTER-AREA TRANSFER DATA
0 / END OF INTER-AREA TRANSFER DATA, BEGIN OWNER DATA
0 / END OF OWNER DATA, BEGIN FACTS DEVICE DATA
0 / END OF FACTS DEVICE DATA, BEGIN SWITCHED SHUNT DATA
72,{mode},0,1,0.99,0.99,0,100,'',0,2,8
0 / END OF SWITCHED SHUNT DATA, BEGIN GNE DEVICE DATA
0 / END OF GNE DEVICE DATA, BEGIN INDUCTION MACHINE DATA
0 / END OF INDUCTION MACHINE DATA
Q
"
    )
    .into_bytes()
}
fn rawx(mode: usize) -> Vec<u8> {
    serde_json::to_vec(&json!({"network":{
        "caseid":{"fields":["rev","sbase","basfrq"],"data":[35,100,60]},
        "bus":{"fields":["ibus","name","baskv","ide","vm","va"],"data":[[41,"A",230,3,1,0],[72,"B",230,1,1,0]]},
        "generator":{"fields":["ibus","machid","pg","qg","qt","qb","vs","ireg","mbase","stat","pt","pb"],"data":[[41,"1",50,0,100,-100,1,0,100,1,150,0]]},
        "load":{"fields":["ibus","loadid","stat","pl","ql"],"data":[[72,"1",1,50,16]]},
        "acline":{"fields":["ibus","jbus","ckt","rpu","xpu","stat"],"data":[[41,72,"1",0,0.2,1]]},
        "swshunt":{"fields":["ibus","shntid","modsw","adjm","stat","vswhi","vswlo","swreg","nreg","rmpct","rmidnt","binit","s1","n1","b1"],"data":[[72,"1",mode,0,1,0.99,0.99,0,0,100,"",0,1,2,8]]}
    }})).unwrap()
}

#[test]
fn only_voltage_modes_move_a_switched_bank() {
    let mut pf = PfOptions::default();
    pf.tolerance = 1e-10;
    pf.controls.switched_shunts = Adjust::Enabled;
    for mode in 0..=6 {
        for (filename, data) in [("bank.raw", raw(mode)), ("bank.rawx", rawx(mode))] {
            let input = powerio::Source::from_memory(filename, data).unwrap();
            let module = tellegen::ir::balanced_module(powerio::parse(input).unwrap()).unwrap();
            let model = AcModel::from_network(module.value()).unwrap();
            assert_eq!(model.dc.network.shunts().len(), 1, "{filename} mode {mode}");
            assert_eq!(Start::Auto.resolve(&model), Start::Solved);
            let result = power_flow(&model, &Basis::Setpoints, &pf).unwrap();
            assert_eq!(result.status, PfStatus::Converged);
            assert!(result.unsettled.is_empty());
            assert!((result.s_from[0].0 - 0.5).abs() < 1e-8);
            let v = result.vm[1];
            let support = (0.16 + (v * v - (v * v - 0.01).sqrt()) / 0.2) / (v * v);
            let expected = match mode {
                1 => {
                    assert!(!model.switched_shunts[0].continuous);
                    0.16
                }
                2 => {
                    assert!(model.switched_shunts[0].continuous);
                    assert!((v - 0.99).abs() < 1e-8);
                    support
                }
                _ => {
                    assert!(model.switched_shunts.is_empty());
                    0.
                }
            };
            assert!(
                (support - expected).abs() < 1e-8,
                "{filename} mode {mode}: {support}"
            );
            assert!((result.shunt_b.first().copied().unwrap_or(0.) - expected).abs() < 1e-8);
        }
    }
}
