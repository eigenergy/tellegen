use super::*;
use powerio::{DcOpfInstance, Termination};
use powerio_prob::BalancedOperatingPointBuilder;
use std::sync::Arc;

#[test]
fn solved_dispatch_is_an_equipment_setting_not_a_starting_point() {
    let source = read("case9.m", CASE);
    let mut net = source.value().clone();
    net.branches_mut()[0].solution = Some(powerio::BranchSolution::new(1., 0., -1., 0.));
    net.branches_mut()[0].extras.insert("pf".into(), 1.into());
    let problem = Arc::new(
        DcOpfInstance::from_network(net)
            .unwrap()
            .with_branch_susceptance_formula(FORMULA),
    );
    let solution = tellegen::solve_dc_opf_instance(problem.clone(), "tellegen").unwrap();
    assert_eq!(solution.termination(), &Termination::Converged);
    assert!(Arc::ptr_eq(&problem, &solution.shared_instance()));
    let (stated, diagnostics) = problem.to_dc_pf().unwrap();
    assert_eq!(stated.branch_susceptance_formula(), FORMULA);
    near(stated.network().generators()[2].pg, 85.);

    // Read from the checked source by UID, even if the destination order changes.
    // This fixture uses MW and has one online generator per generator bus.
    let mut target = stated.network().clone();
    assert!(!target.is_normalized());
    target.generators_mut().reverse();
    let pg: Vec<_> = target
        .generators()
        .iter()
        .map(|g| {
            assert!(g.in_service);
            let mw = solution
                .generator_active_power(g.uid.as_deref().unwrap())
                .unwrap();
            assert!(mw.is_finite());
            mw
        })
        .collect();
    assert_eq!(target.generators()[0].bus, BusId(3));
    assert!((pg[0] - 85.).abs() > 1.);
    let point = BalancedOperatingPointBuilder::for_point(target.clone())
        .generator_active_powers(pg.clone())
        .build_point()
        .unwrap();
    let warm = pf(target).with_initial_point(point.clone());
    assert_eq!(warm.specifications(), stated.specifications());
    let dispatched = powerio::network_with_operating_point(&point);
    assert!(dispatched
        .branches()
        .iter()
        .all(|b| b.solution.is_none() && !b.extras.contains_key("pf")));
    assert!(stated.network().branches()[0].solution.is_some());
    let fixed = stated.clone().with_network(dispatched).unwrap();
    assert!(fixed.initial_point().is_none());
    assert_eq!(fixed.hvdc_treatment(), stated.hvdc_treatment());
    assert_eq!(fixed.branch_susceptance_formula(), FORMULA);
    for (g, mw) in fixed.network().generators().iter().zip(&pg) {
        near(g.pg, *mw);
    }
    let flow = |base| {
        let study = Batch::bind(base, &diagnostics, CON, SUB, MON, Rating::A).unwrap();
        let Outcome::Measured(mw) = study.all().1[1].outcome else {
            panic!("missing flow")
        };
        verify(&study, 1, mw);
        mw
    };
    let control = flow(stated);
    near(control, 15.);
    near(flow(warm), control);
    let post = flow(fixed);
    near(post, 100. - pg[0]);
    assert!((post - control).abs() > 1.);
    println!("OPF Pg MW (buses 3,2,1)={pg:?} opening 7-8 at solved dispatch={post:.12} control={control:.12}");
}
