//! Bind named edits to their source records before applying the model's reductions.

use super::*;
use crate::contingency::error::{unsupported, Result as ModelResult};
use crate::contingency::model::DcModel;
use crate::contingency::prepare::Placed;
use crate::contingency::tara::lex::{con_tokens, upper};
use powerio::{AutomaticSpec, ChangeOp, ChangeUnit, LoadVoltageModel};

/// The load's `(p, q)` split into constant power, constant current, and
/// constant impedance parts, in the source's units. [`crate::contingency::list`] reads it
/// to tell the loads whose removal the AC screen applies exactly.
pub(crate) fn load_components(load: &powerio::Load) -> ModelResult<([f64; 3], [f64; 3])> {
    match &load.voltage_model {
        None | Some(LoadVoltageModel::ConstantPower) => Ok(([load.p, 0.0, 0.0], [load.q, 0.0, 0.0])),
        Some(LoadVoltageModel::Zip {
            p_constant_power,
            q_constant_power,
            p_constant_current,
            q_constant_current,
            p_constant_impedance,
            q_constant_impedance,
            ..
        }) => Ok((
            [*p_constant_power, *p_constant_current, *p_constant_impedance],
            [*q_constant_power, *q_constant_current, *q_constant_impedance],
        )),
        Some(LoadVoltageModel::Exponential { .. }) => Err(unsupported(format!(
            "the load at bus {} has an exponential voltage model, which the AC power flow does not represent",
            load.bus
        ))),
        Some(_) => Err(unsupported(format!(
            "the load at bus {} has a voltage model the AC power flow does not represent",
            load.bus
        ))),
    }
}

// Bound equipment actions.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct ResolvedCase {
    pub branches: Vec<u32>,

    pub injections: Vec<(u32, f64)>,

    pub generators: Vec<u32>,

    pub added_generators: Vec<u32>,

    // Solver rows address the prepared network. Keep the original positions
    // separately for the report when an island cut has compacted the tables.
    pub added_generator_sources: Vec<usize>,
    pub load_sources: Vec<usize>,

    pub shunt_buses: Vec<u32>,

    pub shunt_rows: Vec<u32>,

    pub load_rows: Vec<u32>,

    pub bus_changes: Vec<(u32, f64, f64)>,

    pub zip_changes: Vec<(u32, [f64; 2], [f64; 2])>,

    pub quiet_buses: Vec<u32>,

    pub unresolved: Option<String>,

    pub ac_unresolved: Option<String>,

    pub notes: Vec<Note>,
}

impl ResolvedCase {
    pub(crate) fn columns(&self) -> usize {
        self.branches.len() + usize::from(!self.injections.is_empty())
    }

    fn unresolved(reason: String) -> Self {
        ResolvedCase {
            unresolved: Some(reason),
            ..ResolvedCase::default()
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct CaseHead {
    pub name: String,
    pub kind: ContingencyKind,
    pub elements: usize,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct ResolvedList {
    pub heads: Vec<CaseHead>,
    pub cases: Vec<ResolvedCase>,
    pub notes: Vec<Note>,

    pub dialect: Option<String>,
}

impl ResolvedList {
    pub(crate) fn for_ac(mut self) -> Self {
        let mut dropped = Vec::new();
        for case in &mut self.cases {
            if case.unresolved.is_none() {
                if let Some(reason) = case.ac_unresolved.take() {
                    dropped.append(&mut case.notes);
                    *case = ResolvedCase::unresolved(reason);
                }
            }
        }
        self.notes.retain(|note| !dropped.contains(note));
        self
    }
}

fn spec_statement(spec: &AutomaticSpec) -> String {
    let set = ContingencySet {
        automatic: vec![spec.clone()],
        ..ContingencySet::default()
    };
    set.to_con()
        .lines()
        .next()
        .unwrap_or_default()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn order_reason(case: &ContingencyCase) -> Option<String> {
    let mut load_changed: Vec<powerio::BusId> = Vec::new();
    let mut generation_changed: Vec<powerio::BusId> = Vec::new();
    for action in &case.actions {
        let follows_a_change = match action {
            ContingencyAction::ChangeLoad { bus, .. } => {
                load_changed.push(*bus);
                false
            }
            ContingencyAction::ChangeGeneration { bus, .. } => {
                generation_changed.push(*bus);
                false
            }
            ContingencyAction::RemoveLoad { bus, .. } => load_changed.contains(bus),
            ContingencyAction::AddMachine { bus, .. }
            | ContingencyAction::RemoveMachine { bus, .. } => generation_changed.contains(bus),
            _ => false,
        };
        if follows_a_change {
            return Some(format!(
                "unsupported: {} (a change at the bus comes before it, so the result turns on the statements' order)",
                statement(action)
            ));
        }
    }
    None
}

fn self_loop(action: &ContingencyAction) -> bool {
    match action {
        ContingencyAction::OpenBranch { from, to, .. } => from == to,
        ContingencyAction::Unrecognized { text } => {
            let words = upper(&con_tokens(text));
            let buses: Vec<&str> = words
                .windows(2)
                .filter(|w| w[0] == "BUS")
                .map(|w| w[1].as_str())
                .collect();
            let from = words.iter().position(|w| w == "FROM");
            from.is_some() && buses.len() == 2 && buses[0] == buses[1]
        }
        _ => false,
    }
}

fn drop_self_loops(set: &ContingencySet, notes: &mut Vec<Note>) -> Option<ContingencySet> {
    if !set.cases.iter().any(|c| c.actions.iter().any(self_loop)) {
        return None;
    }
    let mut out = set.clone();
    for case in &mut out.cases {
        case.actions.retain(|action| {
            if !self_loop(action) {
                return true;
            }
            notes.push(Note::new(
                "BUILD.CON.SELF_LOOP_DROPPED",
                format!(
                    "contingency '{}': {} names a branch from a bus to itself; the statement is dropped and the rest of the case runs",
                    case.name,
                    statement(action)
                ),
            ));
            false
        });
    }
    Some(out)
}

fn bound_here(action: &ContingencyAction) -> bool {
    match action {
        ContingencyAction::ChangeLoad { .. }
        | ContingencyAction::ChangeGeneration { .. }
        | ContingencyAction::AddMachine { .. } => true,
        ContingencyAction::Unrecognized { text } => match text_action(text) {
            Some(TextAction::OpenWinding { .. }) => true,
            Some(TextAction::Close) => false,
            None => named_buses(text).is_some(),
        },
        _ => false,
    }
}

// A positive fraction removes demand. AC constant-power terms are
// injections, whereas current and impedance terms are demand coefficients.
fn change_ac_load(
    r: &mut ResolvedCase,
    k: u32,
    load: &powerio::Load,
    bus: BusId,
    fraction: f64,
    scale: f64,
) {
    if fraction == 0. {
        return;
    }
    let invalid = || {
        format!(
        "not_screened: a load at bus {bus} has a voltage model the AC screen does not represent"
    )
    };
    let Ok((p, q)) = load_components(load) else {
        r.ac_unresolved.get_or_insert_with(invalid);
        return;
    };
    let p = p.map(|v| v / scale * fraction);
    let q = q.map(|v| v / scale * fraction);
    if p.iter().chain(&q).any(|v| !v.is_finite()) {
        r.ac_unresolved.get_or_insert_with(invalid);
        return;
    }
    if p[0] != 0. || q[0] != 0. {
        r.bus_changes.push((k, p[0], q[0]));
    }
    if p[1] != 0. || p[2] != 0. || q[1] != 0. || q[2] != 0. {
        r.zip_changes.push((k, [-p[1], -p[2]], [-q[1], -q[2]]));
    }
}

fn bind_here(
    case: &ContingencyCase,
    action: &ContingencyAction,
    binding: &crate::contingency::binding::Binder<'_>,
    pg: &[f64],
    r: &mut ResolvedCase,
    notes: &mut Vec<Note>,
    changes: &mut HashMap<(BusId, bool), (f64, f64)>,
) -> Result<(), String> {
    let net = binding.dc();
    let index = &binding.index;
    let line = statement(action);
    let source = net.source();
    let scale = if source.is_normalized() {
        1.0
    } else {
        net.base_mva
    };
    let (bus, change, load) = match action {
        ContingencyAction::Unrecognized { text } if text_action(text).is_none() => {
            let reason = match named_buses(text) {
                Some(named) => match named.restate(|name| bus_by_name(index, name)) {
                    Err(reason) => reason,
                    Ok(_) => UnresolvedReason::Unrecognized,
                },
                None => return Ok(()),
            };
            return Err(format!("{}: {line}", reason.name()));
        }
        ContingencyAction::Unrecognized { text } => {
            let Some(TextAction::OpenWinding {
                buses,
                circuit,
                winding,
            }) = text_action(text)
            else {
                return Ok(());
            };
            let row = match index.transformer_3w_rows(buses, &circuit).as_slice() {
                [] => return Err(format!("no_such_transformer_3w: {line}")),
                &[row] => row,
                _ => return Err(format!("ambiguous_transformer_3w: {line}")),
            };

            let stored = &net.parsed().transformers_3w()[row].windings;
            if stored[winding - 1].bus != buses[winding - 1] {
                return Err(format!("ambiguous_winding: {line}"));
            }
            let row = match binding.row("transformer_3w", row) {
                Placed::Row(row) => row,
                Placed::Gone(reason) => return Err(format!("{reason}: {line}")),
            };
            if let Some(e) = net.winding_index(row, winding - 1) {
                if net.sw[e as usize] > 0.0 && !r.branches.contains(&e) {
                    r.branches.push(e);
                }
            }
            return Ok(());
        }
        ContingencyAction::AddMachine { bus, id } => {
            let Some(parsed) = index.machine_row(*bus, id) else {
                return Err(format!("no_such_machine: {line}"));
            };
            let removed = case.actions.iter().any(|a| {
                matches!(a, ContingencyAction::RemoveMachine { bus, id }
                    if index.machine_row(*bus, id) == Some(parsed))
            });
            if removed {
                return Err(format!(
                    "unsupported: {line} (the case also removes the machine)"
                ));
            }
            let row = match binding.row("generator", parsed) {
                Placed::Row(row) => row,
                Placed::Gone(reason) => return Err(format!("{reason}: {line}")),
            };
            let machine = &source.generators()[row];
            if crate::contingency::devices::is_synthetic(machine) {
                return Err(format!(
                    "not_screened: {line} names a converter or FACTS device added by the network preparation step"
                ));
            }
            let row = row as u32;

            let Some(k) = binding.dense_bus(machine.bus.0) else {
                return Ok(());
            };
            if machine.in_service || !net.live[k] || r.added_generators.contains(&row) {
                return Ok(());
            }
            r.added_generators.push(row);
            r.added_generator_sources.push(parsed);
            let p = machine.pg / scale;
            if !p.is_finite() {
                return Err(format!("invalid machine setpoint: {line}"));
            }
            if p != 0.0 {
                r.injections.push((k as u32, p));
            }
            return Ok(());
        }
        ContingencyAction::ChangeLoad { bus, change } => (*bus, change, true),
        ContingencyAction::ChangeGeneration { bus, change } => (*bus, change, false),
        _ => return Ok(()),
    };
    // A bus edit selects the equipment originally at that bus. Only the
    // resulting injection belongs to the carrier after bus contraction.
    let original = index
        .bus_row(bus)
        .ok_or_else(|| format!("no_such_bus: {line}"))?;
    let carrier = BusId(binding.carrier(bus.0));
    let row = index.bus_row(carrier).unwrap_or(original);
    if let Placed::Gone(reason) = binding.row("bus", row) {
        return Err(format!("{reason}: {line}"));
    }
    let k = binding
        .dense_bus(carrier.0)
        .filter(|&k| net.live[k])
        .ok_or_else(|| format!("inactive_bus: {line}"))? as u32;
    if !change.amount.is_finite() {
        return Err(format!("invalid change amount: {line}"));
    }
    if change.op == ChangeOp::Set && change.amount < 0.0 {
        return Err(format!("unsupported: {line} (a SET to a negative amount)"));
    }
    let mut loads = Vec::new();
    let mut base = 0.;
    if load {
        for raw in index.load_rows(bus, None) {
            let row = match binding.row("load", raw) {
                Placed::Row(row) => row,
                Placed::Gone(reason) => return Err(format!("{reason}: {line}")),
            };
            let demand = &source.loads()[row];
            if demand.in_service && !r.load_rows.contains(&(row as u32)) {
                base += demand.p / scale;
                loads.push(demand);
            }
        }
        if loads.is_empty() {
            return Err(format!("no_such_load: {line}"));
        }
    } else {
        let mut found = false;
        for (raw, g) in binding
            .parsed()
            .generators()
            .iter()
            .enumerate()
            .filter(|(_, g)| g.bus == bus)
        {
            let row = match binding.row("generator", raw) {
                Placed::Row(row) => row,
                Placed::Gone(reason) => return Err(format!("{reason}: {line}")),
            };
            if r.added_generators.contains(&(row as u32)) {
                base += g.pg / scale;
            } else if let Some(j) = binding.dense_generator(row) {
                if net.gen_synthetic[j] || r.generators.contains(&(j as u32)) {
                    continue;
                }
                base += pg[j];
            } else {
                continue;
            }
            found = true;
        }
        if !found {
            return Err(format!("no_such_machine: {line}"));
        }
    }

    // Successive statements act on the present power at this file bus.
    // Percent changes also scale purely reactive loads with zero active MW.
    let state = changes.entry((bus, load)).or_insert((base, 1.));
    let (p0, multiplier) = *state;
    let delta = |amount: f64, previous: f64| match change.op {
        ChangeOp::Increase => Ok(amount),
        ChangeOp::Decrease => Ok(-amount),
        ChangeOp::Set => Ok(amount - previous),
        _ => Err(format!("not_screened: {line}")),
    };
    let (dp, fraction) = match change.unit {
        ChangeUnit::Mw => {
            let dp = delta(change.amount / net.base_mva, p0)?;
            (dp, if load && base != 0. { dp / base } else { 0. })
        }
        ChangeUnit::Percent => {
            let relative = delta(change.amount / 100., 1.)?;
            (p0 * relative, if load { multiplier * relative } else { 0. })
        }
        _ => return Err(format!("not_screened: {line}")),
    };
    *state = (p0 + dp, multiplier + fraction);
    if !dp.is_finite() || !state.0.is_finite() || !state.1.is_finite() {
        return Err(format!("invalid bus change: {line}"));
    }
    if load && p0 + dp < -1e-9 {
        notes.push(Note::new(
            "BUILD.CON.LOAD_BELOW_ZERO",
            format!(
                "contingency '{}': {line} takes the in-service load at bus {} from {} MW to {} MW",
                case.name,
                bus.0,
                p0 * net.base_mva,
                (p0 + dp) * net.base_mva
            ),
        ));
    }
    let ip = if load { -dp } else { dp };
    if ip != 0. {
        r.injections.push((k, ip));
        // With no initial active demand there is no active ZIP profile
        // to scale. A specified MW increment is a constant-power change.
        if !load || base == 0. {
            r.bus_changes.push((k, ip, 0.));
        }
    }
    for demand in loads {
        change_ac_load(r, k, demand, bus, -fraction, scale);
    }
    Ok(())
}

struct Reach {
    start: Vec<usize>,
    next: Vec<(u32, u32)>,

    enter: Vec<u32>,
    exit: Vec<u32>,

    child: Vec<u32>,
}

const NONE: u32 = u32::MAX;

impl Reach {
    fn new(net: &DcModel) -> Reach {
        let mut start = vec![0usize; net.n + 1];
        for e in (0..net.m).filter(|&e| net.sw[e] > 0.0) {
            start[net.br_from[e] + 1] += 1;
            start[net.br_to[e] + 1] += 1;
        }
        for i in 0..net.n {
            start[i + 1] += start[i];
        }
        let mut fill = start.clone();
        let mut next = vec![(0u32, 0u32); start[net.n]];
        for e in (0..net.m).filter(|&e| net.sw[e] > 0.0) {
            let (f, t) = (net.br_from[e], net.br_to[e]);
            next[fill[f]] = (e as u32, t as u32);
            fill[f] += 1;
            next[fill[t]] = (e as u32, f as u32);
            fill[t] += 1;
        }

        let mut child = vec![NONE; net.m];
        let mut held = vec![false; net.n];
        held[net.ref_bus] = true;
        let mut queue = std::collections::VecDeque::from([net.ref_bus]);
        while let Some(v) = queue.pop_front() {
            for &(e, w) in &next[start[v]..start[v + 1]] {
                if !held[w as usize] {
                    held[w as usize] = true;
                    child[e as usize] = w;
                    queue.push_back(w as usize);
                }
            }
        }

        let mut enter = vec![NONE; net.n];
        let mut exit = vec![NONE; net.n];
        let mut clock = 0u32;
        enter[net.ref_bus] = clock;
        clock += 1;
        let mut stack = vec![(net.ref_bus, start[net.ref_bus])];
        while let Some(top) = stack.last_mut() {
            let (v, arc) = *top;
            if arc == start[v + 1] {
                exit[v] = clock;
                clock += 1;
                stack.pop();
                continue;
            }
            top.1 += 1;
            let (e, w) = next[arc];
            if child[e as usize] == w && enter[w as usize] == NONE {
                enter[w as usize] = clock;
                clock += 1;
                stack.push((w as usize, start[w as usize]));
            }
        }
        Reach {
            start,
            next,
            enter,
            exit,
            child,
        }
    }

    fn below_open(&self, open: &[u32], bus: usize) -> bool {
        let (a, b) = (self.enter[bus], self.exit[bus]);
        open.iter().any(|&e| {
            let c = self.child[e as usize];
            c != NONE && self.enter[c as usize] <= a && b <= self.exit[c as usize]
        })
    }

    fn reached(&self, open: &[u32], bus: usize, known: &mut HashMap<usize, bool>) -> bool {
        if self.enter[bus] == NONE {
            return false;
        }
        if open.is_empty() || !self.below_open(open, bus) {
            return true;
        }
        if let Some(&r) = known.get(&bus) {
            return r;
        }
        let mut seen = std::collections::HashSet::from([bus]);
        let mut stack = vec![bus];
        let mut connected = false;
        'search: while let Some(v) = stack.pop() {
            for &(e, w) in &self.next[self.start[v]..self.start[v + 1]] {
                let w = w as usize;
                if open.contains(&e) || seen.contains(&w) {
                    continue;
                }
                if !self.below_open(open, w) {
                    connected = true;
                    break 'search;
                }

                if let Some(&k) = known.get(&w) {
                    connected = k;
                    break 'search;
                }
                seen.insert(w);
                stack.push(w);
            }
        }
        for v in seen {
            known.insert(v, connected);
        }
        connected
    }
}

fn block_dc_links(
    net: &DcModel,
    reach: &Reach,
    disconnected: &[u32],
    r: &mut ResolvedCase,
    pg: &[f64],
) {
    let open = r.branches.clone();
    let mut known = HashMap::new();
    block_dc_links_with(net, disconnected, r, pg, |bus| {
        reach.reached(&open, bus, &mut known)
    });
}

fn block_dc_links_with(
    net: &DcModel,
    disconnected: &[u32],
    r: &mut ResolvedCase,
    pg: &[f64],
    mut reached: impl FnMut(usize) -> bool,
) {
    for link in &net.dc_links {
        let blocked = link.machines.iter().any(|j| r.generators.contains(j))
            || link.buses.iter().any(|&b| {
                disconnected.contains(&b) || (net.live[b as usize] && !reached(b as usize))
            });
        if !blocked {
            continue;
        }
        for &j in &link.machines {
            let bus = net.gen_bus[j as usize];
            if r.generators.contains(&j) || !reached(bus) {
                continue;
            }
            r.injections.push((bus as u32, -pg[j as usize]));
            r.generators.push(j);
        }
    }
}

fn open_lone_windings(net: &DcModel, winding_rows: &HashMap<u32, usize>, branches: &mut Vec<u32>) {
    let mut rows: Vec<usize> = branches
        .iter()
        .filter_map(|e| winding_rows.get(e).copied())
        .collect();
    rows.sort_unstable();
    rows.dedup();
    for row in rows {
        let left: Vec<u32> = net.transformer_3w_windings[row]
            .iter()
            .copied()
            .filter(|&e| net.sw[e as usize] > 0.0 && !branches.contains(&e))
            .collect();
        if let [e] = left[..] {
            branches.push(e);
        }
    }
}

pub(crate) fn resolve_list(list: &ContingencyList, net: &DcModel, pg: &[f64]) -> ResolvedList {
    let source = net.source();
    let scale = if source.is_normalized() {
        1.0
    } else {
        net.base_mva
    };

    let binding = net.binding();
    let expanded = expand_with(list, &binding.index);
    let list = expanded.as_ref().unwrap_or(list);

    let restated = restate_names(&list.set, &binding.index);
    let named = restated.as_ref().unwrap_or(&list.set);
    let mut loop_notes = Vec::new();
    let cleaned = drop_self_loops(named, &mut loop_notes);
    let set = cleaned.as_ref().unwrap_or(named);

    let rest = set
        .cases
        .iter()
        .any(|case| case.actions.iter().any(bound_here))
        .then(|| ContingencySet {
            cases: set
                .cases
                .iter()
                .map(|case| ContingencyCase {
                    name: case.name.clone(),
                    actions: case
                        .actions
                        .iter()
                        .filter(|a| !bound_here(a))
                        .cloned()
                        .collect(),
                })
                .collect(),
            ..ContingencySet::default()
        });
    let resolution = rest.as_ref().unwrap_or(set).resolve_with(&binding.index);

    let mut bus_shunt_g: HashMap<usize, f64> = HashMap::new();
    for shunt in source.shunts().iter().filter(|s| s.in_service) {
        *bus_shunt_g.entry(shunt.bus.0).or_default() += shunt.g;
    }
    let reach = (!net.dc_links.is_empty()).then(|| Reach::new(net));

    let winding_rows: HashMap<u32, usize> = net
        .transformer_3w_windings
        .iter()
        .enumerate()
        .filter(|&(row, _)| source.transformers_3w()[row].in_service)
        .flat_map(|(row, windings)| windings.iter().map(move |&e| (e, row)))
        .collect();

    let mut out = ResolvedList {
        notes: [list.notes.clone(), loop_notes].concat(),
        dialect: list.dialect.clone(),
        ..ResolvedList::default()
    };
    for (case, bound) in set.cases.iter().zip(&resolution.cases) {
        out.heads.push(CaseHead {
            name: case.name.clone(),
            kind: contingency_kind(case),
            elements: case.actions.len(),
        });
        let reason = screened_set_reason(case).or_else(|| {
            bound
                .unresolved
                .first()
                .map(|u| format!("{}: {}", u.reason.name(), statement(&u.action)))
        });
        let reason = reason.or_else(|| order_reason(case));
        if let Some(reason) = reason {
            out.cases.push(ResolvedCase::unresolved(reason));
            continue;
        }
        let mut r = ResolvedCase::default();
        let mut removed_g: Vec<(u32, f64)> = Vec::new();
        let mut disconnected: Vec<u32> = Vec::new();

        let open = |e: u32, r: &mut ResolvedCase| {
            if net.sw[e as usize] > 0.0 && !r.branches.contains(&e) {
                r.branches.push(e);
            }
        };
        for component in &bound.components {
            let row = match binding.row(component.component_type, component.row) {
                Placed::Row(row) => row,
                Placed::Gone(reason) => {
                    r = ResolvedCase::unresolved(format!(
                        "{reason} ({} row {})",
                        component.component_type, component.row
                    ));
                    break;
                }
            };
            match component.component_type {
                "branch" => {
                    if let Some(e) = binding.dense_branch(row).map(|e| e as u32) {
                        open(e, &mut r);
                    }
                }
                "transformer_3w" => {
                    for &e in &net.transformer_3w_windings[row] {
                        open(e, &mut r);
                    }
                }

                "switch" => {
                    if let Some(e) = net.switch_branch(row) {
                        open(e, &mut r);
                    }
                }
                "bus" => {
                    let bus = source.buses()[row].id;
                    let Some(k) = binding.dense_bus(bus.0).map(|k| k as u32) else {
                        continue;
                    };
                    if k as usize == net.ref_bus {
                        r = ResolvedCase::unresolved(format!(
                            "reference_bus: DISCONNECT BUS {}",
                            bus.0
                        ));
                        break;
                    }
                    disconnected.push(k);
                    for e in 0..net.m {
                        if net.br_from[e] == k as usize || net.br_to[e] == k as usize {
                            open(e as u32, &mut r);
                        }
                    }
                }
                "generator" => {
                    if let Some(j) = binding.dense_generator(row).map(|j| j as u32) {
                        if net.gen_synthetic[j as usize] {
                            r = ResolvedCase::unresolved(format!(
                                "not_screened: REMOVE MACHINE at bus {} names a converter or FACTS device added by the network preparation step",
                                net.bus_ids[net.gen_bus[j as usize]]
                            ));
                            break;
                        }
                        if !r.generators.contains(&j) {
                            let bus = net.gen_bus[j as usize] as u32;
                            r.injections.push((bus, -pg[j as usize]));
                            r.generators.push(j);
                        }
                    }
                }
                "shunt" => {
                    let shunt = &source.shunts()[row];
                    let Some(dense) = binding.dense_bus(shunt.bus.0).map(|k| k as u32) else {
                        continue;
                    };
                    if !r.shunt_buses.contains(&dense) {
                        r.shunt_buses.push(dense);
                    }
                    let row = row as u32;
                    if !shunt.in_service || r.shunt_rows.contains(&row) {
                        continue;
                    }
                    r.shunt_rows.push(row);
                    if shunt.control.is_none() {
                        match removed_g.iter_mut().find(|(b, _)| *b == dense) {
                            Some((_, g)) => *g += shunt.g,
                            None => removed_g.push((dense, shunt.g)),
                        }
                    }
                }

                "load" => {
                    let load = &source.loads()[row];
                    let Some(k) = binding.dense_bus(load.bus.0) else {
                        continue;
                    };
                    let row = row as u32;

                    if !load.in_service || !net.live[k] || r.load_rows.contains(&row) {
                        continue;
                    }
                    r.load_rows.push(row);
                    r.load_sources.push(component.row);
                    let p = load.p / scale;
                    if p != 0.0 {
                        r.injections.push((k as u32, p));
                    }
                    let bus = binding.parsed().loads()[component.row].bus;
                    change_ac_load(&mut r, k as u32, load, bus, 1., scale);
                }
                other => {
                    r = ResolvedCase::unresolved(format!(
                        "not_screened: a {other} the case binds to"
                    ));
                    break;
                }
            }
        }
        let mut case_notes = Vec::new();
        if r.unresolved.is_none() {
            let mut changes = HashMap::new();
            for action in case.actions.iter().filter(|a| bound_here(a)) {
                let bound = bind_here(
                    case,
                    action,
                    &binding,
                    pg,
                    &mut r,
                    &mut case_notes,
                    &mut changes,
                );
                if let Err(reason) = bound {
                    r = ResolvedCase::unresolved(reason);
                    break;
                }
            }
        }
        // Both screens keep the prepared reference. Check after all edits so
        // a replacement can take over, but a converter cannot balance the case.
        if r.generators
            .iter()
            .any(|&j| net.gen_bus[j as usize] == net.ref_bus)
            && !net.gen_bus.iter().enumerate().any(|(j, &bus)| {
                bus == net.ref_bus && !net.gen_synthetic[j] && !r.generators.contains(&(j as u32))
            })
            && !r.added_generators.iter().any(|&row| {
                binding.dense_bus(source.generators()[row as usize].bus.0) == Some(net.ref_bus)
            })
        {
            r.unresolved = Some(format!(
                "reference_bus: no balancing generator remains at bus {}",
                net.report_bus(net.ref_bus)
            ));
        }
        if r.unresolved.is_none() {
            out.notes.extend(case_notes.iter().cloned());
            r.notes = case_notes;
        }
        if r.unresolved.is_none() {
            open_lone_windings(net, &winding_rows, &mut r.branches);
            if let Some(reach) = &reach {
                block_dc_links(net, reach, &disconnected, &mut r, pg);
            }
            for (dense, removed) in removed_g {
                let total = bus_shunt_g
                    .get(&net.bus_ids[dense as usize])
                    .copied()
                    .unwrap_or(0.0);
                let g = net.shunt_conductance[dense as usize];
                if g != 0.0 && total != 0.0 && removed != 0.0 {
                    r.injections.push((dense, g * removed / total));
                }
            }
        }
        out.cases.push(r);
    }

    let reason = match list.subsystems {
        None => "needs_subsystems",
        Some(_) => "no_such_subsystem",
    };
    for spec in &set.automatic {
        let line = spec_statement(spec);
        out.heads.push(CaseHead {
            name: line.clone(),
            kind: ContingencyKind::Unsupported,
            elements: 0,
        });
        out.cases
            .push(ResolvedCase::unresolved(format!("{reason}: {line}")));
    }
    out
}

pub(crate) fn expand_list(list: &ContingencyList, net: &DcModel) -> ContingencyList {
    expand_with(list, &net.binding().index).unwrap_or_else(|| list.clone())
}

#[cfg(test)]
mod source_tests;
