//! Use the physical preparation and the solver's qualified parameter map.
//! Working-coordinate multipliers are never presented as marginal values.
use super::limits::Reading;
use super::*;
use crate::{
    McOpfMarginalStatus, McOpfParameter, McOpfParameterKind as Kind, McOpfParameterOwner as Family,
};
use num_complex::Complex64 as C;
use powerio_matrix::{
    build_mc_ac_opf_preparation_with_unbalance, McAcOpfAssemblyOptions, McOpfDeviceKind,
};
use std::collections::BTreeMap;

fn norm([re, im]: [f64; 2]) -> f64 {
    re.hypot(im)
}
fn voltage(v: &Node) -> Option<C> {
    Some(C::from_polar(v.voltage_v, v.angle_rad?))
}
fn apparent(p: &Port) -> f64 {
    p.p_w.hypot(p.q_var)
}

impl NonlinearStudy {
    pub fn analyze(&self) -> Result<Analysis> {
        let result = &self.result;
        let input = result.solution.instance();
        let net = input.network();
        let selected = input.constraints();
        let settings = &result.options;
        let vb = settings.voltage_base_v;
        let sb = settings.power_base_va;
        let ib = sb / vb;
        // Reconstruct physical axes without reintroducing a numerical start.
        let original = McAcOpfInstance::from_network(net.clone())
            .map_err(|e| invalid(e.to_string()))?
            .with_objective(input.objective().clone());
        // The solve enforced any unbalance cap; this listing has no row for it.
        let prep = build_mc_ac_opf_preparation_with_unbalance(
            &original,
            &McAcOpfAssemblyOptions::new(vb, sb),
        )
        .map_err(|e| invalid(e.to_string()))?
        .preparation;
        let prices: BTreeMap<_, _> = result
            .duals
            .as_ref()
            .filter(|d| self.stopped.is_none() && d.status == McOpfMarginalStatus::Conditional)
            .into_iter()
            .flat_map(|d| &d.marginals)
            .filter(|m| m.status == McOpfMarginalStatus::Conditional)
            .map(|m| (&m.parameter, m.derivative))
            .collect();
        let derivative = |family, name: &str, axis, kind| {
            prices
                .get(&McOpfParameter::new(family, name, axis, kind))
                .copied()
                .flatten()
        };
        let mut limits = vec![];
        let checked = self.checked.as_ref().ok();
        let actual: BTreeMap<_, _> = checked
            .into_iter()
            .flat_map(|p| &p.nodes)
            .map(|n| ((&n.bus, &n.terminal), n))
            .collect();
        let ac = |i: usize| {
            let t = &prep.terminals[i];
            voltage(actual.get(&(&t.bus, &t.terminal))?)
        };
        let v = |i: usize| {
            let [x, y] = result.terminals[i].voltage_v;
            C::new(x, y)
        };
        for (channel, b) in prep.voltage_limits.iter().enumerate() {
            let n = &prep.terminals[b.positive];
            let mut names = vec![];
            let (value, test) = if b.combination.is_empty() {
                names.push(n.terminal.clone());
                if let Some(k) = b.negative {
                    names.push(prep.terminals[k].terminal.clone());
                }
                let x = v(b.positive) - b.negative.map(v).unwrap_or_default();
                let y = ac(b.positive).and_then(|a| match b.negative {
                    Some(k) => ac(k).map(|z| a - z),
                    None => Some(a),
                });
                (x.norm(), y.map(|z| z.norm()))
            } else {
                let mut x = C::default();
                let mut y = Some(C::default());
                for &(i, [re, im]) in &b.combination {
                    names.push(prep.terminals[i].terminal.clone());
                    let w = C::new(re, im);
                    x += w * v(i);
                    y = y.zip(ac(i)).map(|(a, z)| a + w * z);
                }
                (x.norm(), y.map(|z| z.norm()))
            };
            for (side, bound, kind) in [
                (Side::Lower, b.lower, Kind::VoltageLower),
                (Side::Upper, b.upper, Kind::VoltageUpper),
            ] {
                if let Some(limit) = bound {
                    limits.push(Limit::new(
                        Target {
                            owner: Owner::Bus,
                            element: n.bus.clone(),
                            channel,
                            terminals: names.clone(),
                            location: Location::Terminal,
                        },
                        Quantity::VoltageV,
                        side,
                        Reading {
                            value,
                            limit: limit * vb,
                            checked: test,
                            enforced: selected.terminal_voltage_bounds.selects(&n.bus),
                            marginal: derivative(Family::VoltageLimit, &b.identity, None, kind),
                        },
                    ));
                }
            }
        }
        for (channel, b) in prep.angle_limits.iter().enumerate() {
            let relative = |a: C, d: C| (a * d.conj() * C::from_polar(1.0, -b.offset)).arg();
            let value = relative(v(b.first), v(b.second));
            let test = ac(b.first).zip(ac(b.second)).map(|(x, y)| relative(x, y));
            for (side, limit) in [(Side::Lower, b.lower), (Side::Upper, b.upper)] {
                let terms = [b.first, b.second]
                    .map(|i| format!("{}/{}", prep.terminals[i].bus, prep.terminals[i].terminal));
                limits.push(Limit::new(
                    Target {
                        owner: Owner::Bus,
                        element: b.identity.clone(),
                        channel,
                        terminals: terms.into(),
                        location: Location::Both,
                    },
                    Quantity::AngleRad,
                    side,
                    Reading {
                        value,
                        limit,
                        checked: test,
                        marginal: None,
                        enforced: b.identity.starts_with("line:")
                            || selected
                                .terminal_voltage_bounds
                                .selects(&prep.terminals[b.first].bus),
                    },
                ));
            }
        }
        let measured: BTreeMap<_, _> = checked
            .into_iter()
            .flat_map(|p| &p.conductors)
            .map(|c| ((c.kind, &c.device, c.conductor), c))
            .collect();
        let branches: BTreeMap<_, _> = prep.branches.iter().map(|b| (&b.identity, b)).collect();
        for c in &self.point.conductors {
            let prefix = if c.kind == Edge::Line {
                "line"
            } else {
                "switch"
            };
            let component = format!("{prefix}:{}", c.device);
            let b = branches
                .get(&component)
                .ok_or_else(|| invalid("Missing IVR branch axis"))?;
            let k = c.conductor;
            let pair = measured.get(&(c.kind, &c.device, k));
            for (quantity, kind, bound, scale) in [
                (
                    Quantity::CurrentA,
                    Kind::CurrentRating,
                    b.current_max[k],
                    ib,
                ),
                (
                    Quantity::ApparentVa,
                    Kind::ApparentPowerRating,
                    b.apparent_max[k],
                    sb,
                ),
            ] {
                let Some(cap) = bound else { continue };
                let peak = |d: &Conductor| {
                    if quantity == Quantity::CurrentA {
                        d.from.current_a.max(d.to.current_a)
                    } else {
                        apparent(&d.from).max(apparent(&d.to))
                    }
                };
                limits.push(Limit::new(
                    Target::branch(c, Location::Both),
                    quantity,
                    Side::Upper,
                    Reading {
                        value: peak(c),
                        limit: cap * scale,
                        checked: pair.map(|p| peak(p)),
                        enforced: selected.conductor_limits.selects(&component),
                        marginal: derivative(Family::Branch, &component, Some(k), kind),
                    },
                ));
            }
        }
        let cards = DispatchPlan::rated_channels(input)?;
        let inventory: BTreeMap<_, _> = cards
            .iter()
            .map(|(c, axis)| (&c.target, (c, *axis)))
            .collect();
        for (spec, g) in prep.devices.iter().zip(&result.devices) {
            let (kind, owner) = match g.kind {
                McOpfDeviceKind::Generator => (DeviceKind::Generator, Family::Generator),
                McOpfDeviceKind::Ibr => (DeviceKind::Inverter, Family::Inverter),
                _ => continue,
            };
            let mut total = Some(C::default());
            for (k, h) in spec.coils.iter().enumerate() {
                let id = ChannelId {
                    kind,
                    device: g.identity.clone(),
                    channel: k,
                };
                let &(card, current_axis) = inventory
                    .get(&id)
                    .ok_or_else(|| invalid("Missing dispatch channel"))?;
                let [p, q] = g.coil_power_va[k];
                let s = p.hypot(q);
                let i = norm(g.coil_current_a[k]);
                let winding = ac(h.positive).and_then(|a| match h.negative {
                    None => Some(a),
                    Some(n) => ac(n).map(|b| a - b),
                });
                let current = winding
                    .filter(|u| u.norm() > 0.)
                    .map(|u| (C::new(p, q) / u).conj());
                total = total.zip(current).map(|(sum, i)| sum + i);
                for (side, qty, kind, cap, value, scale) in [
                    (
                        Side::Lower,
                        Quantity::ActiveW,
                        Kind::ActivePowerLower,
                        h.p_min,
                        p,
                        sb,
                    ),
                    (
                        Side::Upper,
                        Quantity::ActiveW,
                        Kind::ActivePowerUpper,
                        h.p_max,
                        p,
                        sb,
                    ),
                    (
                        Side::Lower,
                        Quantity::ReactiveVar,
                        Kind::ReactivePowerLower,
                        h.q_min,
                        q,
                        sb,
                    ),
                    (
                        Side::Upper,
                        Quantity::ReactiveVar,
                        Kind::ReactivePowerUpper,
                        h.q_max,
                        q,
                        sb,
                    ),
                    (
                        Side::Upper,
                        Quantity::ApparentVa,
                        Kind::ApparentPowerRating,
                        h.apparent_max,
                        s,
                        sb,
                    ),
                    (
                        Side::Upper,
                        Quantity::CurrentA,
                        Kind::CurrentRating,
                        h.current_max,
                        i,
                        ib,
                    ),
                ] {
                    if let Some(limit) = cap {
                        let (axis, replay) = if qty == Quantity::CurrentA {
                            (current_axis, current.map(|i| i.norm()))
                        } else {
                            (k, checked.map(|_| value))
                        };
                        limits.push(Limit::new(
                            Target::device(card),
                            qty,
                            side,
                            Reading {
                                value,
                                limit: limit * scale,
                                enforced: true,
                                checked: replay,
                                marginal: derivative(owner, &g.identity, Some(axis), kind),
                            },
                        ));
                    }
                }
            }
            if let Some([lo, hi]) = spec.net_active_bounds {
                let value = g.coil_power_va.iter().map(|s| s[0]).sum::<f64>();
                for (side, limit) in [(Side::Lower, lo), (Side::Upper, hi)] {
                    limits.push(Limit::new(
                        Target {
                            owner: Owner::Inverter,
                            element: g.identity.clone(),
                            channel: 0,
                            terminals: g.terminals.iter().map(|t| t.terminal.clone()).collect(),
                            location: Location::DcLink,
                        },
                        Quantity::ActiveW,
                        side,
                        Reading {
                            value,
                            limit: limit * sb,
                            checked: checked.map(|_| value),
                            enforced: true,
                            marginal: None,
                        },
                    ));
                }
            }
            if let Some(limit) = spec.neutral_current_max {
                let neutral = spec
                    .coils
                    .first()
                    .and_then(|c| c.negative)
                    .and_then(|id| spec.terminals.iter().position(|&term| term == id))
                    .ok_or_else(|| invalid("Missing device neutral terminal"))?;
                limits.push(Limit::new(
                    Target {
                        owner: if kind == DeviceKind::Generator {
                            Owner::Generator
                        } else {
                            Owner::Inverter
                        },
                        element: g.identity.clone(),
                        channel: neutral,
                        terminals: vec![g.terminals[neutral].terminal.clone()],
                        location: Location::Terminal,
                    },
                    Quantity::CurrentA,
                    Side::Upper,
                    Reading {
                        value: norm(g.terminal_current_a[neutral]),
                        limit: limit * ib,
                        checked: total.map(|i| i.norm()),
                        enforced: true,
                        marginal: derivative(
                            owner,
                            &g.identity,
                            Some(neutral),
                            Kind::CurrentRating,
                        ),
                    },
                ));
            }
        }
        for (t, spec) in result.transformers.iter().zip(&prep.transformers) {
            for (k, port) in t.ports.iter().enumerate() {
                let active = selected
                    .conductor_limits
                    .selects(&format!("transformer:{}", t.identity));
                for (qty, kind, bound, value, scale) in [
                    (
                        Quantity::ApparentVa,
                        Kind::ApparentPowerRating,
                        spec.ports[k].apparent_max,
                        norm(port.power_va),
                        sb,
                    ),
                    (
                        Quantity::CurrentA,
                        Kind::CurrentRating,
                        spec.ports[k].current_max,
                        norm(port.current_a),
                        ib,
                    ),
                ] {
                    if let Some(limit) = bound {
                        let terms = std::iter::once(&port.positive)
                            .chain(port.negative.as_ref())
                            .map(|p| format!("{}/{}", p.bus, p.terminal))
                            .collect();
                        limits.push(Limit::new(
                            Target {
                                owner: Owner::Transformer,
                                element: t.identity.clone(),
                                channel: k,
                                terminals: terms,
                                location: Location::Coil,
                            },
                            qty,
                            Side::Upper,
                            Reading {
                                value,
                                limit: limit * scale,
                                enforced: active,
                                checked: None,
                                marginal: derivative(
                                    Family::Transformer,
                                    &t.identity,
                                    Some(k),
                                    kind,
                                ),
                            },
                        ));
                    }
                }
            }
            if let (Some(value), Some([a, b])) = (t.tap, spec.tap_bounds) {
                let (a, b) = (spec.calc_physical_tap(a), spec.calc_physical_tap(b));
                for (limit, side, kind) in [
                    (a.min(b), Side::Lower, Kind::TapLower),
                    (a.max(b), Side::Upper, Kind::TapUpper),
                ] {
                    limits.push(Limit::new(
                        Target {
                            owner: Owner::Transformer,
                            element: t.identity.clone(),
                            channel: 0,
                            terminals: vec![],
                            location: Location::Terminal,
                        },
                        Quantity::Tap,
                        side,
                        Reading {
                            value,
                            limit,
                            checked: None,
                            enforced: true,
                            marginal: derivative(Family::Transformer, &t.identity, None, kind),
                        },
                    ));
                }
            }
        }
        let mut analysis = Analysis::from_limits(limits);
        if let Some(exact) = checked {
            analysis.compare(&self.point, exact);
        }
        for d in &result.diagnostics {
            analysis.findings.push(Finding {
                group: FindingGroup::Applicability,
                code: d.code.clone(),
                message: d.message.clone(),
                source: d.target.clone(),
            });
        }
        Ok(analysis)
    }
}
