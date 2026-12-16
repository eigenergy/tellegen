//! Connectivity of the switched DC network. Parallel circuits retain their
//! individual column identities. A zero DC slope provides no angle constraint.

use super::error::{invalid, Result};
use super::DcModel;
use powerio_tx::union_find::calc_component_labels;

/// Closed columns whose slopes couple two bus angles.
pub(crate) fn dc_closed(model: &DcModel) -> Vec<bool> {
    model
        .sw
        .iter()
        .zip(&model.b)
        .map(|(&s, &b)| s > 0. && b != 0.)
        .collect()
}

pub(crate) fn components(n: usize, from: &[usize], to: &[usize], closed: &[bool]) -> Vec<usize> {
    let edges = from
        .iter()
        .copied()
        .zip(to.iter().copied())
        .zip(closed)
        .filter_map(|(ends, &on)| on.then_some(ends));
    calc_component_labels(n, edges)
}

// PowerIO leaves an untouched row at zero angle. That treatment applies to
// isolated rows, but a live bus with no DC path needs an explicit decision.
pub(crate) fn connected_columns(dc: &DcModel) -> Result<Vec<bool>> {
    if dc.n > u32::MAX as usize
        || dc.m > u32::MAX as usize
        || dc.live.len() != dc.n
        || dc.bus_ids.len() != dc.n
        || dc.ref_bus >= dc.n
        || !dc.live[dc.ref_bus]
    {
        return Err(invalid(
            "the DC model needs valid bus rows and an energized reference",
        ));
    }
    if [dc.br_from.len(), dc.br_to.len(), dc.b.len(), dc.sw.len()]
        .iter()
        .any(|&n| n != dc.m)
    {
        return Err(invalid(
            "branch endpoints, switches and slopes must follow the same columns",
        ));
    }
    for e in 0..dc.m {
        if !dc.b[e].is_finite() || !matches!(dc.sw[e], 0. | 1.) {
            return Err(invalid(format!(
                "column {e} needs a finite slope and a switch state of 0 or 1"
            )));
        }
        for i in [dc.br_from[e], dc.br_to[e]] {
            if i >= dc.n || (dc.sw[e] > 0. && !dc.live[i]) {
                return Err(invalid(format!(
                    "invalid or isolated endpoint at column {e}"
                )));
            }
        }
    }
    let closed = dc_closed(dc);
    let labels = components(dc.n, &dc.br_from, &dc.br_to, &closed);
    if let Some(i) = (0..dc.n).find(|&i| dc.live[i] && labels[i] != labels[dc.ref_bus]) {
        return Err(invalid(format!(
            "energized bus {} has no DC path to reference bus {} through closed branches with nonzero slope",
            dc.bus_ids[i], dc.bus_ids[dc.ref_bus]
        )));
    }
    Ok(closed)
}

/// Bridges rooted at the reference. Each bridge carries the subtree of
/// analysis buses that would lose their path to the reference if it opened.
#[derive(Clone, Debug)]
pub struct BridgeTree {
    pub(crate) bridge: Vec<bool>,
    pub(crate) child: Vec<u32>,
    pub(crate) tin: Vec<u32>,
    pub(crate) tout: Vec<u32>,
}

impl BridgeTree {
    /// Inspect a connected study at its current switch states. Rebuild this
    /// tree after changing slopes or opening branches.
    pub fn from_model(dc: &DcModel) -> Result<Self> {
        let closed = connected_columns(dc)?;
        Ok(bridge_tree(
            dc.n,
            &dc.br_from,
            &dc.br_to,
            &closed,
            dc.ref_bus,
        ))
    }

    /// Number of dense bus rows cut off by a single opening, including
    /// synthetic star points. An unknown column returns `None`.
    pub fn cut_size(&self, column: usize) -> Option<u32> {
        Some(if *self.bridge.get(column)? {
            self.subtree_size(self.child[column])
        } else {
            0
        })
    }

    /// Whether a single opening cuts the given dense bus off from the
    /// reference. An unknown column or bus returns `None`.
    pub fn separates(&self, column: usize, bus: usize) -> Option<bool> {
        self.tin.get(bus)?;
        Some(*self.bridge.get(column)? && self.in_subtree(self.child[column], bus as u32))
    }

    pub(crate) fn in_subtree(&self, child: u32, v: u32) -> bool {
        let t = self.tin[v as usize];
        self.tin[child as usize] <= t && t <= self.tout[child as usize]
    }

    pub(crate) fn subtree_size(&self, child: u32) -> u32 {
        self.tout[child as usize] - self.tin[child as usize] + 1
    }
}

// Iterative depth first traversal keeps long radial networks off the call
// stack. Discovery intervals support constant-time membership checks.
pub(crate) fn bridge_tree(
    n: usize,
    br_from: &[usize],
    br_to: &[usize],
    closed: &[bool],
    root: usize,
) -> BridgeTree {
    let m = br_from.len();
    let mut adj: Vec<Vec<(usize, usize)>> = vec![Vec::new(); n];
    for e in 0..m {
        if !closed[e] || br_from[e] == br_to[e] {
            continue;
        }
        adj[br_from[e]].push((br_to[e], e));
        adj[br_to[e]].push((br_from[e], e));
    }
    let mut bridge = vec![false; m];
    let mut child = vec![u32::MAX; m];
    let mut disc = vec![u32::MAX; n];
    let mut tout = vec![0u32; n];
    let mut low = vec![u32::MAX; n];
    let mut time = 0u32;

    let mut stack: Vec<(usize, usize, usize)> = Vec::new();
    let roots = std::iter::once(root).chain(0..n);
    for r in roots {
        if r >= n || disc[r] != u32::MAX {
            continue;
        }
        disc[r] = time;
        low[r] = time;
        time += 1;
        stack.push((r, usize::MAX, 0));
        while let Some(&mut (v, in_edge, ref mut cursor)) = stack.last_mut() {
            if *cursor < adj[v].len() {
                let (w, e) = adj[v][*cursor];
                *cursor += 1;
                // Skip only the incoming column. A parallel return edge closes a cycle.
                if e == in_edge {
                    continue;
                }
                if disc[w] == u32::MAX {
                    disc[w] = time;
                    low[w] = time;
                    time += 1;
                    stack.push((w, e, 0));
                } else {
                    low[v] = low[v].min(disc[w]);
                }
            } else {
                stack.pop();
                tout[v] = time - 1;
                if let Some(&mut (p, _, _)) = stack.last_mut() {
                    low[p] = low[p].min(low[v]);
                    if low[v] > disc[p] {
                        bridge[in_edge] = true;
                        child[in_edge] = v as u32;
                    }
                }
            }
        }
    }
    BridgeTree {
        bridge,
        child,
        tin: disc,
        tout,
    }
}

#[cfg(test)]
mod tests;
