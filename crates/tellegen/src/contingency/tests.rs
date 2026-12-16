use super::*;
use crate::model::{parse_matpower, CASE3};
use powerio::{BusId, PsseEquipmentIndex};

#[test]
fn automatic_cases_expand_against_the_source_index() {
    let net = parse_matpower(CASE3).unwrap();
    let index = PsseEquipmentIndex::new(&net);
    let base = ContingencyList::parse_con("SINGLE BRANCH IN SUBSYSTEM 'All'\nEND\n").unwrap();
    let missing = base.expanded(&index);
    assert_eq!(missing.set.automatic.len(), 1);
    assert!(missing
        .notes
        .iter()
        .any(|n| n.code == "CONTINGENCY.SUBSYSTEM_REQUIRED"));
    let (sub, notes) = parse_sub("SUBSYSTEM 'All'\nBUS 1\nBUS 2\nBUS 3\nEND\nEND\n").unwrap();
    assert!(notes.is_empty(), "{notes:?}");
    let list = base.with_subsystems(sub);
    let expanded = list.expanded(&index);
    assert_eq!(expanded.cases().len(), 3, "{expanded:?}");
    assert!(expanded.set.automatic.is_empty());
    assert!(expanded
        .cases()
        .iter()
        .all(|c| contingency_kind(c) == ContingencyKind::Branch));
    assert_eq!(list.set.automatic.len(), 1);
    assert_eq!(expanded, expanded.expanded(&index));
}

#[test]
fn source_names_use_powerio_resolution_and_ambiguous_names_stay_unresolved() {
    let mut grid = parse_matpower(CASE3).unwrap();
    grid.buses_mut()[0].name = Some("Cliff Ledge".into());
    let source = tara::read_con(
        "CONTINGENCY 'Test'\nOPEN LINE FROM BUS 'Cliff Ledge 230' TO BUS 2 CIRCUIT 1\nEND\nEND\n",
    )
    .unwrap();
    assert_eq!(
        contingency_kind(&source.cases()[0]),
        ContingencyKind::Branch
    );
    let bound = source.expanded(&PsseEquipmentIndex::new(&grid));
    assert!(matches!(
        &bound.cases()[0].actions[..],
        [ContingencyAction::OpenBranch {
            from: BusId(1),
            to: BusId(2),
            ..
        }]
    ));
    grid.buses_mut()[2].name = Some("Cliff Ledge".into());
    let ambiguous = source.expanded(&PsseEquipmentIndex::new(&grid));
    assert_eq!(ambiguous, source);
    assert!(!ambiguous.set.resolve(&grid).cases[0].is_resolved());
}

#[test]
fn mixed_decks_keep_named_actions_positions_and_duplicate_names() {
    let t="\u{feff}CONTINGENCY 'Night'\nOPEN LINE FROM BUS 1 TO BUS 2 CIRCUIT '4'\nOPEN WND 2 FROM BUS 4 TO BUS 5 TO BUS 6 CKT A\nCHANGE BUS 2 LOAD BY -20%\nEND\nCONTINGENCY 'Night'\nCLOSE LINE FROM BUS 1 TO BUS 2\nEND\nEND\n";
    let deck = tara::read_con(t).unwrap();
    assert_eq!(deck.cases().len(), 2);
    let first = &deck.cases()[0];
    assert_eq!(first.name, deck.cases()[1].name);
    assert_eq!(contingency_kind(first), ContingencyKind::Mixed);
    assert!(
        matches!(&first.actions[..],[ContingencyAction::OpenBranch{..},ContingencyAction::Unrecognized{text},ContingencyAction::ChangeLoad{..}] if text.starts_with("OPEN WND 2"))
    );
    assert_eq!(
        deck.unsupported_actions()
            .map(|(i, _)| i)
            .collect::<Vec<_>>(),
        [1]
    );
    let json = serde_json::to_string(&deck).unwrap();
    assert_eq!(
        serde_json::from_str::<ContingencyList>(&json).unwrap(),
        deck
    );
}

#[test]
fn a_quoted_winding_circuit_survives_retokenizing() {
    use tara::con::{text_action, TextAction};
    for wanted in ["/", "A//", "A/*", "O' NEIL", "A'"] {
        let text = format!(
            "CONTINGENCY 'D'\nOPEN WND 2 FROM BUS 4 TO BUS 5 TO BUS 6 CKT \"{wanted}\"\nEND\nEND\n"
        );
        let deck = tara::read_con(&text).unwrap();
        let [ContingencyAction::Unrecognized { text }] = &deck.cases()[0].actions[..] else {
            panic!()
        };
        let Some(TextAction::OpenWinding { circuit, .. }) = text_action(text) else {
            panic!("{text}")
        };
        assert_eq!(circuit, wanted);
    }
}

#[test]
fn unsupported_actions_are_counted_before_solving() {
    let t="CONTINGENCY 'D'\nOPEN WND 4 FROM BUS 4 TO BUS 5 TO BUS 6\nEND\nCONTINGENCY 'F'\nOPEN LINE FROM BUS 2 TO BUS 3\nCLOSE LINE FROM BUS 2 TO BUS 1\nEND\nEND\n";
    let deck = tara::read_con(t).unwrap();
    assert_eq!(deck.unsupported_actions().count(), 2);
    assert!(deck
        .cases()
        .iter()
        .all(|c| contingency_kind(c) == ContingencyKind::Unsupported));
}

#[test]
fn partial_or_oversized_decks_fail_without_returning_a_prefix() {
    assert!(tara::read_con("CONTINGENCY_TYPE 'N'\n").is_err());
    assert!(tara::read_con("END\nCONTINGENCY 'AFTER'\nEND\n").is_err());
    let long = " ".repeat(65_537);
    for err in [
        tara::read_con(&long).unwrap_err(),
        parse_sub(&long).unwrap_err(),
        ContingencyList::parse_con(&long).unwrap_err(),
    ] {
        assert!(err.contains("line 1"), "{err}");
    }
}

#[test]
fn directives_cannot_hide_an_early_end() {
    for suffix in ["BUSNUMBERS", "BRANCHNAMES", "LOAD THROWOVER\nEND", "END"] {
        let error = tara::read_con(&format!("END\n! comment\n{suffix}\n")).unwrap_err();
        assert!(error.contains("line 3"), "{error}");
    }
    for text in [
        "DEFAULT DISPATCH DOWN\n",
        "SKIP\n",
        "CONTINGENCY 'T'\nDEFAULT DISPATCH\nEND\n",
        "CONTINGENCY 'T'\nOPEN BUS 11\n",
    ] {
        assert!(tara::read_con(text).is_err());
    }
    let t =
        "SKIP\nEND\nCONTINGENCY 'T'\nDEFAULT DISPATCH DOWN\nEND\nOPEN BUS 11\nEND\nEND\nCOM note\n";
    assert_eq!(tara::read_con(t).unwrap().cases()[0].actions.len(), 2);
    let lines = "\n".repeat(250_001);
    assert!(tara::read_con(&lines).unwrap_err().contains("lines"));
}

#[test]
fn exclusion_order_and_sources_survive_relative_includes() {
    use tara::exc::{Effect, Exclusions, Target};
    let files=[
        ("rules/common.exc".into(),"%INCLUDE '../extra rules.exc'\nEXCLUDE BUS 3 IN CONTINGENCY NAME 'Tie 2'".into()),
        ("extra rules.exc".into(),"\u{feff}SOFT EXCLUDE LINE FROM BUS 2 TO BUS 3 TO BUS 4 CKT 'U' COMMENT 'manual review'".into())
    ].into();
    let x=Exclusions::with_includes("root.exc",
        "EXCLUDE BUS 1 COMMENT 'skip'\n%include rules/common.exc\n%include './extra rules.exc' // extra\n",
        &files).unwrap();
    assert_eq!(x.items.len(), 4);
    assert_eq!(x.notes.len(), 1);
    assert_eq!(x.items[0].effect, Effect::Hard);
    assert_eq!(
        x.items[1].target,
        Target::Branch {
            buses: vec![2, 3, 4],
            circuit: "U".into()
        }
    );
    assert_eq!(x.items[1].effect, Effect::Soft("manual review".into()));
    assert_eq!(x.items[1].origin, "extra rules.exc:1");
    assert_eq!(x.items[2].effect, Effect::InCase("Tie 2".into()));
    assert_eq!(x.items[2].origin, "rules/common.exc:2");
    assert_eq!(x.items[1], x.items[3]);
}

#[test]
fn explicit_files_only_and_bounded_expansion() {
    use tara::Exclusions;
    for line in [
        "%include '../../x'",
        "%include /x",
        "%include C:\\x",
        "%include 'x",
        "%include",
        "%include x y",
        "%include x",
        "%include ./study.exc",
        "SOFT EXCLUDE BUS 9",
        "EXCLUDE BUS 2 IGNORE",
        "EXCLUDE BUS 2 IN CONTINGENCY NAME ''",
    ] {
        assert!(
            Exclusions::parse(&format!("EXCLUDE BUS 1\n{line}")).is_err(),
            "{line}"
        );
    }
    let expansion = [
        ("x".into(), "%include y\n".repeat(17)),
        ("y".into(), String::new()),
    ]
    .into();
    let result = Exclusions::with_includes("a", "%include x\n".repeat(16).as_str(), &expansion);
    assert!(result.unwrap_err().contains("256"));
    let recursive = [("x".into(), "%include ./b/../a".into())].into();
    assert!(Exclusions::with_includes("a", "%include x", &recursive)
        .unwrap_err()
        .contains("recursive"));
    let deep = (0..16)
        .map(|i| (format!("{i}"), format!("%include {}", i + 1)))
        .collect();
    assert!(Exclusions::with_includes("a", "%include 0", &deep)
        .unwrap_err()
        .contains("16 nested"));
}
