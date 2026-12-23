//! The highest head each junction can have, to name a pressure floor that no
//! schedule can meet before a solver looks for one.

use powerio_water::hydraulics::{HydraulicSnapshot, LinkKind, LinkLaw};

/// Path-halving find.
fn root(parent: &mut [usize], mut i: usize) -> usize {
    while parent[i] != i {
        parent[i] = parent[parent[i]];
        i = parent[i];
    }
    i
}

/// An upper bound on each node's head, m, over every pump speed up to
/// `max_speed(id)` and every tank level up to `tank_top(node)`.
///
/// Pipes and valves only lose head, so within a zone they join no head
/// exceeds the highest source there plus the shutoff heads of the pumps that
/// boost inside it. A pump from one zone to another carries its zone's bound
/// plus its shutoff head. `None` where a junction feeds water in, or a pump's
/// head has no such limit.
pub(super) fn highest_heads(
    snapshot: &HydraulicSnapshot,
    max_speed: impl Fn(&str) -> f64,
    tank_top: impl Fn(usize) -> Option<f64>,
) -> Option<Vec<f64>> {
    let nodes = &snapshot.nodes;
    if nodes.iter().any(|n| n.demand < 0.0) {
        return None;
    }
    let mut parent: Vec<usize> = (0..nodes.len()).collect();
    let mut pumps = Vec::new();
    for link in &snapshot.links {
        match (link.kind, &link.law) {
            (_, LinkLaw::Closed) => {}
            (LinkKind::Pump, LinkLaw::PumpCurve { a, .. }) => {
                pumps.push((link.from, link.to, a * max_speed(&link.id).powi(2)));
            }
            (LinkKind::Pump, _) => return None,
            _ => {
                let (a, b) = (root(&mut parent, link.from), root(&mut parent, link.to));
                parent[a] = b;
            }
        }
    }
    let zone: Vec<usize> = (0..nodes.len()).map(|i| root(&mut parent, i)).collect();
    let mut boost = vec![0.0; nodes.len()];
    for &(from, to, gain) in &pumps {
        if zone[from] == zone[to] {
            boost[zone[to]] += gain;
        }
    }
    let mut top = vec![f64::NEG_INFINITY; nodes.len()];
    for (i, node) in nodes.iter().enumerate() {
        if let Some(h) = tank_top(i).or(node.fixed_head) {
            top[zone[i]] = top[zone[i]].max(h + boost[zone[i]]);
        }
    }
    // One pass per pump reaches every zone however the pumps are chained.
    for _ in &pumps {
        let mut raised = false;
        for &(from, to, gain) in &pumps {
            let (a, b) = (zone[from], zone[to]);
            let lifted = top[a] + gain + boost[b];
            if a != b && lifted > top[b] {
                top[b] = lifted;
                raised = true;
            }
        }
        if !raised {
            break;
        }
    }
    Some(zone.iter().map(|&z| top[z]).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use powerio_water::hydraulics::ResistanceOptions;

    /// `R -> A` is lifted by `P1`; `A - B` is a pipe with a booster `P2`
    /// beside it; `P3` lifts `B` to `C`; a closed pipe leads to `D`.
    #[test]
    fn pumps_add_their_shutoff_head_along_the_way() {
        let text = "\
[JUNCTIONS]
A  0  1
B  0  1
C  0  1
D  0  0

[RESERVOIRS]
R  10

[PIPES]
L1  A  B  100  300  130  0  Open
L2  C  D  100  300  130  0  Closed

[PUMPS]
P1  R  A  HEAD K
P2  A  B  HEAD K
P3  B  C  HEAD K

[CURVES]
K  100  30

[OPTIONS]
Units     CMH
Headloss  H-W

[END]
";
        let net = powerio_water::inp::read_inp(text).unwrap().network;
        let snapshot = HydraulicSnapshot::build(&net, 0, ResistanceOptions::default()).unwrap();
        let speed = |id: &str| if id == "P3" { 2.0 } else { 1.0 };
        let top = highest_heads(&snapshot, speed, |_| None).unwrap();
        // Each pump's shutoff head is 40 m, four times that at twice the speed.
        let expected = [90.0, 90.0, 250.0, f64::NEG_INFINITY, 10.0];
        for (node, want) in snapshot.nodes.iter().zip(expected) {
            let got = top[snapshot.nodes.iter().position(|n| n.id == node.id).unwrap()];
            assert!(
                got == want || (got - want).abs() < 0.01,
                "{}: {got}",
                node.id
            );
        }
        // Water fed in at a junction can raise heads past any pump.
        let mut fed = snapshot.clone();
        fed.nodes[0].demand = -1.0;
        assert!(highest_heads(&fed, speed, |_| None).is_none());
    }
}
