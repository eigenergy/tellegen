//! The synthetic Austin, Texas trunk network (scripts/datasets/texas-water.mjs) as
//! the app serves it: its coordinates are longitude and latitude, and a day
//! simulates with GGA alone, every hour balanced, no tank at a limit.

use powerio_water::inp::read_inp;
use tellegen_water::{simulate, InstantMethod, SimulationOptions, StepSolver};

const NETWORK: &str = include_str!("../../../apps/web/static/examples/texas/water/texas-water.inp");

#[test]
fn the_texas_network_is_in_longitude_and_latitude() {
    let net = read_inp(NETWORK).expect("the network parses").network;
    assert_eq!(net.coordinate_system.as_deref(), Some("EPSG:4326"));
}

#[test]
fn the_texas_network_simulates_a_balanced_day_with_gga() {
    let net = read_inp(NETWORK).expect("the network parses").network;
    let options = SimulationOptions {
        method: InstantMethod::Gga,
        ..SimulationOptions::default()
    };
    let sim = simulate(&net, options).expect("every instant solves with GGA");
    assert_eq!(sim.steps.len(), 25, "hourly instants from 0:00 to 24:00");
    assert!(!sim.stopped);
    assert!(sim.notes.is_empty(), "notes: {:?}", sim.notes);
    assert!(sim.events.is_empty(), "events: {:?}", sim.events);
    for step in &sim.steps {
        assert_eq!(step.solver, StepSolver::Gga);
        let r = &step.residuals;
        assert!(
            r.max_head_residual < 1e-6 && r.max_balance_residual < 1e-6,
            "unbalanced at {} s: {r:?}",
            step.time
        );
        assert!(
            step.tank_closed.is_empty(),
            "a tank reached a limit at {} s",
            step.time
        );
    }
}
