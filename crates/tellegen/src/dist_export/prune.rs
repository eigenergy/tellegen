//! Remove only unused grounded terminals from a network copy. A source's
//! return conductor and every winding are references, including open devices.
use std::collections::{BTreeMap, BTreeSet};

use powerio::MulticonductorNetwork;
use powerio_dist::TerminalRole;

pub(super) fn unused(net: &MulticonductorNetwork) -> BTreeMap<String, BTreeSet<String>> {
    let mut candidates = BTreeMap::new();
    // We cannot exclude a reference inside an opaque object or command.
    if !net.untyped_objects().is_empty() || !net.commands().is_empty() {
        return candidates;
    }
    let roles = net.terminal_conventions();
    for b in net.buses() {
        if b.grounded.is_empty() || b.extras.keys().any(|k| k.starts_with("pmd_")) {
            continue;
        }
        let neutral_limit = b.vn_max.is_some() || b.vpn_min.is_some() || b.vpn_max.is_some();
        let mut remaining = b.terminals.clone();
        remaining.retain(|t| {
            !b.grounded.contains(t)
                || match b.terminal_role(t, roles) {
                    TerminalRole::Neutral => neutral_limit,
                    TerminalRole::Earth => false,
                    _ => true,
                }
        });
        if remaining.is_empty()
            || remaining.len() == b.terminals.len()
            || remaining.iter().any(|t| {
                b.terminal_role(t, roles) != powerio_dist::calc_terminal_role(&remaining, t, roles)
            })
        {
            continue;
        }
        candidates.insert(
            b.id.clone(),
            b.terminals
                .iter()
                .filter(|t| !remaining.contains(t))
                .cloned()
                .collect::<BTreeSet<_>>(),
        );
    }
    if candidates.is_empty() {
        return candidates;
    }
    let mut keep = |id: &str, terminals: &[String]| {
        let Some(bus) = net.bus(id) else { return };
        if let Some(unused) = candidates.get_mut(&bus.id) {
            for t in terminals {
                unused.remove(t);
            }
        }
    };
    for l in net.lines() {
        keep(&l.bus_from, &l.terminal_map_from);
        keep(&l.bus_to, &l.terminal_map_to);
    }
    for s in net.switches() {
        keep(&s.bus_from, &s.terminal_map_from);
        keep(&s.bus_to, &s.terminal_map_to);
    }
    for t in net.transformers() {
        for w in &t.windings {
            keep(&w.bus, &w.terminal_map);
        }
    }
    for s in net.sources() {
        keep(&s.bus, &s.terminal_map);
        keep(&s.bus, s.reference_terminal.as_slice());
    }
    for d in net.loads() {
        keep(&d.bus, &d.terminal_map);
    }
    for d in net.generators() {
        keep(&d.bus, &d.terminal_map);
    }
    for d in net.ibrs() {
        keep(&d.bus, &d.terminal_map);
    }
    for d in net.shunts() {
        keep(&d.bus, &d.terminal_map);
    }
    for d in net.capacitors() {
        keep(&d.bus, &d.terminal_map);
    }
    candidates.retain(|_, ts| !ts.is_empty());
    candidates
}
