//! The simulator against EPANET 2.2 itself: every hydraulic instant EPANET
//! takes over Net1, Net2, and Net3 (`tests/fixtures/epanet-reference`, run with
//! the toolkit bundled in WNTR), heads and flows compared instant by
//! instant.

use powerio_water::inp::read_inp;
use powerio_water::WaterNetwork;
use tellegen_water::{simulate, Simulation, SimulationOptions};

fn network(name: &str) -> WaterNetwork {
    let local = format!(
        "{}/tests/fixtures/epanet-reference/{name}.inp",
        env!("CARGO_MANIFEST_DIR")
    );
    let path = if std::path::Path::new(&local).exists() {
        local
    } else {
        format!(
            "{}/epanet-examples/{name}.inp",
            powerio_water::test_data_dir().display()
        )
    };
    read_inp(&std::fs::read_to_string(&path).unwrap())
        .unwrap()
        .network
}

/// `(ids, rows of (time, values))` of one reference CSV.
fn table(name: &str, kind: &str) -> (Vec<String>, Vec<(u64, Vec<f64>)>) {
    let path = format!(
        "{}/tests/fixtures/epanet-reference/{name}.{kind}.csv",
        env!("CARGO_MANIFEST_DIR")
    );
    let text = std::fs::read_to_string(&path).unwrap();
    let mut lines = text.lines();
    let ids = lines
        .next()
        .unwrap()
        .split(',')
        .skip(1)
        .map(str::to_owned)
        .collect();
    let rows = lines
        .map(|l| {
            let mut f = l.split(',');
            let t = f.next().unwrap().parse().unwrap();
            (t, f.map(|v| v.parse().unwrap()).collect())
        })
        .collect();
    (ids, rows)
}

struct Comparison {
    /// EPANET instants we have no instant at.
    missing: Vec<u64>,
    /// Our instants EPANET has none at.
    extra: Vec<u64>,
    /// `(EPANET's, ours)` instants paired at different times.
    shifted: Vec<(u64, u64)>,
    /// Largest head difference over shared instants, m, with its time and node.
    head: (f64, u64, String),
    /// Largest flow difference, m³/s, with its time and link.
    flow: (f64, u64, String),
}

fn compare(name: &str) -> (Simulation, Comparison) {
    let net = network(name);
    let sim = simulate(&net, SimulationOptions::default()).unwrap();
    let units = net.options.flow_units;
    let (lf, qf) = (units.length_to_m(), units.to_m3_per_s());
    let (node_ids, heads) = table(name, "heads");
    let (link_ids, flows) = table(name, "flows");
    // Pair each EPANET instant with ours at the same time, or within
    // PAIRING seconds (an event whose time rounds differently).
    let ours: Vec<u64> = sim.steps.iter().map(|s| s.time).collect();
    let theirs: Vec<u64> = heads.iter().map(|r| r.0).collect();
    let pair = |t: u64| {
        sim.steps
            .iter()
            .filter(|s| s.time.abs_diff(t) <= PAIRING)
            .min_by_key(|s| s.time.abs_diff(t))
    };
    let mut c = Comparison {
        missing: theirs
            .iter()
            .copied()
            .filter(|t| pair(*t).is_none())
            .collect(),
        extra: ours
            .iter()
            .copied()
            .filter(|t| !theirs.iter().any(|e| e.abs_diff(*t) <= PAIRING))
            .collect(),
        shifted: theirs
            .iter()
            .filter_map(|t| pair(*t).filter(|s| s.time != *t).map(|s| (*t, s.time)))
            .collect(),
        head: (0.0, 0, String::new()),
        flow: (0.0, 0, String::new()),
    };
    for ((t, h), (_, q)) in heads.iter().zip(&flows) {
        let Some(step) = pair(*t) else {
            continue;
        };
        for (id, v) in node_ids.iter().zip(h) {
            let i = sim.nodes.iter().position(|n| n == id).unwrap();
            let d = (step.heads[i] - v * lf).abs();
            if d > c.head.0 {
                c.head = (d, *t, id.clone());
            }
        }
        for (id, v) in link_ids.iter().zip(q) {
            let i = sim.links.iter().position(|l| l == id).unwrap();
            let d = (step.flows[i] - v * qf).abs();
            if d > c.flow.0 {
                c.flow = (d, *t, id.clone());
            }
        }
    }
    eprintln!(
        "{name}: missing {:?}, extra {:?}, shifted {:?}, worst head {:.2e} m at t={} node {}, worst flow {:.2e} m³/s at t={} link {}",
        c.missing, c.extra, c.shifted, c.head.0, c.head.1, c.head.2, c.flow.0, c.flow.1, c.flow.2
    );
    (sim, c)
}

/// Instants of ours and EPANET's this many seconds apart pair up.
const PAIRING: u64 = 5;

/// Every EPANET instant pairs with one of ours and no instant is extra;
/// heads agree to `head` m and flows to `flow` m³/s.
fn agrees(name: &str, head: f64, flow: f64, shifted: usize) {
    let (_, c) = compare(name);
    assert!(
        c.missing.is_empty() && c.extra.is_empty(),
        "{name}: {:?} {:?}",
        c.missing,
        c.extra
    );
    assert!(c.shifted.len() <= shifted, "{name}: {:?}", c.shifted);
    assert!(c.head.0 < head, "{name}: head {:?}", c.head);
    assert!(c.flow.0 < flow, "{name}: flow {:?}", c.flow);
}

/// Net1: pump 9 on tank 2's level controls; the instants match EPANET's.
#[test]
fn net1_against_epanet() {
    agrees("Net1", 5e-4, 1e-5, 0);
}

/// Net2: no pumps, one tank, 55 hours.
#[test]
fn net2_against_epanet() {
    agrees("Net2", 5e-4, 1e-4, 0);
}

/// Net3: time controls on pump 10, level controls on pump 335 and pipe
/// 330, three tanks.
#[test]
fn net3_against_epanet() {
    agrees("Net3", 1e-3, 1e-4, 1);
}

/// A tank filling to its maximum, where EPANET's one-second rule sets it
/// full at the instant it reaches the limit.
#[test]
fn full_tank_against_epanet() {
    agrees("fulltank", 1e-4, 1e-4, 0);
}
