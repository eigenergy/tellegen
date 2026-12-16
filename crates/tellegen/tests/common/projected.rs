use powerio::{BalancedNetwork, Branch, Bus, BusId, BusType, Generator, Hvdc, Load};
use tellegen::contingency::ContingencyList;

const A: BusId = BusId(41);
const B: BusId = BusId(72);
const C: BusId = BusId(93);
const D: BusId = BusId(106);
const E: BusId = BusId(119);

// Two identical feeders carry the net real demand at B. Opening A–C
// removes the C–D spur. A transfer wholly inside A–B stays in service.
// E is isolated in the base. Each tuple gives B's pre-cut and post-cut
// demand and the lost area's pre-cut net demand in MW.
pub fn studies() -> impl Iterator<Item = (BalancedNetwork, f64, f64, f64)> {
    [
        (B, C, 65., 50., 8.),
        (C, B, 36., 50., 37.),
        (A, B, 36., 36., 22.),
        (B, A, 65., 65., 22.),
        (C, D, 50., 50., 23.),
        (D, C, 50., 50., 23.),
        (B, E, 65., 65., 22.),
        (E, B, 36., 36., 22.),
    ]
    .into_iter()
    .map(|(from, to, pre, post, cut)| {
        let mut buses = vec![
            Bus::new(A, BusType::Ref, 230.),
            Bus::new(B, BusType::Pq, 230.),
            Bus::new(C, BusType::Pq, 230.),
            Bus::new(D, BusType::Pq, 230.),
        ];
        if from == E || to == E {
            buses.push(Bus::new(E, BusType::Pq, 230.));
        }
        let mut branches = vec![
            Branch::new(A, B, 0., 0.2),
            Branch::new(A, B, 0., 0.2),
            Branch::new(A, C, 0., 0.15),
            Branch::new(C, D, 0., 0.12),
        ];
        for line in &mut branches {
            line.rate_a = 20.;
            line.rate_b = 20.;
            line.rate_c = 20.;
        }
        let mut net = BalancedNetwork::in_memory("supply", 100., buses, branches);
        let mut g = Generator::new(A);
        g.pg = 73.;
        g.pmax = 150.;
        g.qmin = -100.;
        g.qmax = 100.;
        net.generators_mut().push(g);
        net.loads_mut().extend([
            Load::new(B, 50., 10.),
            Load::new(C, 10., 2.),
            Load::new(D, 12., 3.),
        ]);
        let mut link = Hvdc::new(from, to);
        link.pf = 15.;
        link.pt = 14.;
        net.hvdc_mut().push(link);
        (net, pre, post, cut)
    })
}

pub fn event() -> ContingencyList {
    ContingencyList::parse_con(
        "CONTINGENCY 'drop'\nOPEN LINE FROM BUS 41 TO BUS 93 CKT 1\nEND\nEND\n",
    )
    .unwrap()
}

pub fn near(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-6, "{a} != {b}");
}
