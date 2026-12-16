//! An independent check of a hydraulic state against the link laws and mass
//! balance. It reads only the snapshot, flows, and heads, never the conic
//! program, so it also checks the program's derivation.

use crate::gga::CSMALL;
use powerio_water::hydraulics::{curve_segment, FlowDirection, HydraulicSnapshot, LinkLaw};
use powerio_water::model::ValveKind;
use serde::{Deserialize, Serialize};

/// The largest violations of a hydraulic state.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct HydraulicResiduals {
    /// Largest head loss law violation on any link, m. For a check valve or
    /// pump carrying no flow it is the amount by which the heads would drive
    /// flow through it. For an active control valve it is the smallest
    /// violation over the valve's EPANET states (open, active, closed); the
    /// flow terms of those (a flow below zero, an FCV's flow above its
    /// setting) count in m³/s.
    pub max_head_residual: f64,
    /// The link where it occurs.
    pub worst_link: Option<String>,
    /// Largest mass balance violation at any junction, m³/s.
    pub max_balance_residual: f64,
    /// Largest emitter law violation, m³/s.
    pub max_emitter_residual: f64,
}

/// Flow below which a one-sided link counts as carrying none, m³/s.
pub(crate) const ZERO_FLOW: f64 = 1e-9;

/// Check `flows` (per snapshot link) and `heads` (per snapshot node).
#[must_use]
pub fn check_solution(
    snapshot: &HydraulicSnapshot,
    flows: &[f64],
    heads: &[f64],
    emitter_flows: &[f64],
) -> HydraulicResiduals {
    let mut max_head: f64 = 0.0;
    let mut worst_link = None;
    let mut balance = vec![0.0; snapshot.nodes.len()];
    for (l, &q) in snapshot.links.iter().zip(flows) {
        let dh = heads[l.from] - heads[l.to];
        let residual = match &l.law {
            &LinkLaw::Resistance {
                r,
                alpha,
                m,
                direction,
            } => {
                // A lossless link (an open valve without a minor loss) has
                // GGA's small linear loss, as EPANET's `valvecoeff`.
                let phi = if r <= 0.0 && m <= 0.0 {
                    CSMALL * q
                } else {
                    r * q * q.abs().powf(alpha - 1.0) + m * q * q.abs()
                };
                if direction == FlowDirection::Forward && q <= ZERO_FLOW {
                    // Closed check valve: heads must not push flow forward.
                    (dh.max(0.0)).max(-q)
                } else {
                    (phi - dh).abs()
                }
            }
            LinkLaw::PumpTable { points, speed } => {
                let gain = |q: f64| {
                    let (h0, r) = curve_segment(points, q / speed);
                    speed * speed * h0 + speed * r * q
                };
                if q <= ZERO_FLOW {
                    (gain(0.0) - (-dh)).max(0.0).max(-q)
                } else {
                    (gain(q) + dh).abs()
                }
            }
            // Constant power: the rise is k / q; no idle state of its own.
            &LinkLaw::PumpPower { k } => {
                if q <= ZERO_FLOW {
                    q.abs()
                } else {
                    (k / q + dh).abs()
                }
            }
            &LinkLaw::PumpCurve { a, b, c } => {
                if q <= ZERO_FLOW {
                    // Idle pump: the head rise must reach shutoff head.
                    (a - (-dh)).max(0.0).max(-q)
                } else {
                    ((a - b * q.powf(c)) + dh).abs()
                }
            }
            LinkLaw::Closed => q.abs(),
            &LinkLaw::Control { kind, setting, m } => {
                let nodes = &snapshot.nodes;
                valve_residual(
                    kind,
                    setting,
                    m,
                    q,
                    heads[l.from],
                    heads[l.to],
                    nodes[l.from].elevation,
                    nodes[l.to].elevation,
                )
            }
            _ => f64::INFINITY,
        };
        // A NaN (from a NaN flow or head) is no state: it counts as an
        // infinite violation, which `>` and `max` would otherwise skip.
        let residual = if residual.is_nan() {
            f64::INFINITY
        } else {
            residual
        };
        if residual > max_head {
            max_head = residual;
            worst_link = Some(l.id.clone());
        }
        balance[l.from] -= q;
        balance[l.to] += q;
    }
    let mut max_balance: f64 = 0.0;
    let mut max_emitter: f64 = 0.0;
    for (i, n) in snapshot.nodes.iter().enumerate() {
        if n.fixed_head.is_some() {
            continue;
        }
        let qe = emitter_flows.get(i).copied().unwrap_or(0.0);
        let b = (balance[i] - qe - n.demand).abs();
        max_balance = if b.is_nan() {
            f64::INFINITY
        } else {
            max_balance.max(b)
        };
        if let Some((k, gamma)) = n.emitter {
            let pressure = heads[i] - n.elevation;
            let expected = if pressure > 0.0 {
                k * pressure.powf(gamma)
            } else {
                0.0
            };
            let e = (qe - expected).abs();
            max_emitter = if e.is_nan() {
                f64::INFINITY
            } else {
                max_emitter.max(e)
            };
        }
    }
    HydraulicResiduals {
        max_head_residual: max_head,
        worst_link,
        max_balance_residual: max_balance,
        max_emitter_residual: max_emitter,
    }
}

/// The smallest violation of a control valve's EPANET states, given its
/// flow `q` and end heads. Each state is a set of conditions; a state's
/// violation is the largest of its conditions'.
#[allow(clippy::too_many_arguments, clippy::similar_names)]
fn valve_residual(
    kind: ValveKind,
    setting: f64,
    m: f64,
    q: f64,
    h_from: f64,
    h_to: f64,
    z_from: f64,
    z_to: f64,
) -> f64 {
    let pos = |x: f64| x.max(0.0);
    let dh = h_from - h_to;
    // The open-valve law: its minor loss, else GGA's small linear loss.
    let open_loss = if m > 0.0 { m * q * q.abs() } else { CSMALL * q };
    // Open: the open-valve law with forward flow.
    let open = (open_loss - dh).abs().max(pos(-q));
    // Active: forward flow, at least the open loss across the valve.
    let throttled = pos(open_loss - dh).max(pos(-q));
    match kind {
        ValveKind::Prv => {
            let set = z_to + setting;
            let open = open.max(pos(h_to - set));
            let active = throttled.max((h_to - set).abs());
            // Closed: no flow, and the heads would not push flow through an
            // open valve below its set point.
            let closed = q.abs().max(pos(dh).min(pos(set - h_to)));
            open.min(active).min(closed)
        }
        ValveKind::Psv => {
            let set = z_from + setting;
            let open = open.max(pos(set - h_from));
            let active = throttled.max((h_from - set).abs());
            let closed = q.abs().max(pos(dh).min(pos(h_from - set)));
            open.min(active).min(closed)
        }
        ValveKind::Fcv => {
            // EPANET: active at the setting, else open in either direction
            // (a reversed FCV passes flow as an open valve).
            let open = (open_loss - dh).abs().max(pos(q - setting));
            let active = throttled.max((q - setting).abs());
            open.min(active)
        }
        ValveKind::Pbv => (dh - setting.max(open_loss)).abs(),
        _ => f64::INFINITY,
    }
}
