//! Physical acceptance calculations. Does not evaluate the expression graph.
use super::{
    model::{Model, Pair},
    McOpfBranchResult, McOpfCoilAxis, McOpfDeviceResult, McOpfError, McOpfErrorKind,
    McOpfPortResult, McOpfResiduals, McOpfShuntResult, McOpfStage, McOpfTerminalId, McOpfViolation,
};
use num_complex::Complex64 as C;
use powerio_matrix::McOpfDeviceKind;
pub(super) struct Checked {
    pub voltage: Vec<C>,
    pub shunts: Vec<McOpfShuntResult>,
    pub residuals: McOpfResiduals,
    pub power_residuals: powerio_prob::Residuals,
    pub branches: Vec<McOpfBranchResult>,
    pub devices: Vec<McOpfDeviceResult>,
    pub transformers: Vec<super::McOpfTransformerResult>,
    pub objective: f64,
}
fn value(p: &Pair, x: &[f64]) -> C {
    C::new(p[0].value(x), p[1].value(x))
}
fn array(v: C, base: f64) -> [f64; 2] {
    [v.re * base, v.im * base]
}
/// The physical scale the equality residuals are measured against, in the
/// working per-unit system: the largest source voltage, the apparent power
/// the devices exchange, and their ratio. It comes from the network and the
/// point, so the verdict does not move with the bases the solve ran in.
#[derive(Clone, Copy)]
struct Reference {
    voltage: f64,
    current: f64,
    power: f64,
}
impl Reference {
    /// One working unit: the residuals of a point that has no reference yet.
    const UNIT: Self = Self {
        voltage: 1.0,
        current: 1.0,
        power: 1.0,
    };
    fn calc(model: &Model, x: &[f64], voltage: &[C]) -> Self {
        let prep = &model.prep;
        let across = |positive: usize, negative: Option<usize>| {
            voltage[positive] - negative.map_or(C::new(0.0, 0.0), |n| voltage[n])
        };
        let mut source = 0.0_f64;
        let mut exchanged = 0.0;
        for (dev, cols) in prep.devices.iter().zip(&model.devices) {
            for (k, coil) in dev.coils.iter().enumerate() {
                let u = across(coil.positive, coil.negative);
                if dev.kind == McOpfDeviceKind::Source {
                    source = source.max(u.norm());
                }
                exchanged += (u * value(&cols.current[k], x).conj()).norm();
            }
        }
        if source == 0.0 {
            source = voltage.iter().map(|v| v.norm()).fold(0.0, f64::max);
        }
        let voltage = if source > 0.0 { source } else { 1.0 };
        // Generation and consumption each count the exchanged power once.
        // One volt-ampere keeps a network at rest on a finite scale.
        let power = (exchanged / 2.0).max(1.0 / prep.bases.power_base_va);
        Self {
            voltage,
            current: power / voltage,
            power,
        }
    }
    /// Each scale on its own: the current is not the ratio of the other two,
    /// which can be smaller than one working unit.
    fn at_least_working_units(self) -> Self {
        Self {
            voltage: self.voltage.max(1.0),
            current: self.current.max(1.0),
            power: self.power.max(1.0),
        }
    }
}
/// The rule a point is judged by.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Rule {
    /// Every residual against the network's own scale, or its own bound.
    Physical,
    /// For a report saved before the references were recorded. It was accepted
    /// against its working bases, so no residual is measured against less than
    /// one working unit. That never refuses a point the older rule accepted.
    AtLeastWorkingUnits,
}
/// The reference power of a device ledger, volt-amperes: `Reference::calc` in
/// SI units, for a saved report as well as for a point just solved.
pub(super) fn calc_reference_power_va(devices: &[McOpfDeviceResult]) -> f64 {
    let exchanged: f64 = devices
        .iter()
        .flat_map(|d| &d.coil_power_va)
        .map(|[p, q]| p.hypot(*q))
        .sum();
    (exchanged / 2.0).max(1.0)
}
struct Checks {
    residuals: McOpfResiduals,
    reference: Reference,
    rule: Rule,
    tolerance: f64,
    component: String,
    axis: Option<String>,
    violations: std::collections::BTreeMap<&'static str, McOpfViolation>,
}
impl Checks {
    fn new(rule: Rule, tolerance: f64) -> Self {
        Self {
            rule,
            residuals: McOpfResiduals::default(),
            reference: Reference::UNIT,
            tolerance,
            component: "instance".into(),
            axis: None,
            violations: Default::default(),
        }
    }
    fn at(&mut self, component: impl Into<String>, axis: Option<String>) {
        self.component = component.into();
        self.axis = axis;
    }
    fn failure(&self, message: impl Into<String>) -> McOpfError {
        let mut error = McOpfError::new(
            McOpfErrorKind::PhysicalValidationFailure,
            McOpfStage::Validation,
            message,
        );
        error.residuals = Some(Box::new(self.residuals.clone()));
        error.violations = self.violations.values().cloned().collect();
        error
    }
    fn mismatch(&mut self, quantity: &'static str, value: f64) -> Result<(), McOpfError> {
        let value = value.abs();
        if !value.is_finite() || value > self.tolerance {
            let witness = McOpfViolation {
                quantity: quantity.into(),
                component: self.component.clone(),
                axis: self.axis.clone(),
                residual: value.is_finite().then_some(value),
            };
            if !value.is_finite()
                || self
                    .violations
                    .get(quantity)
                    .is_none_or(|v| value > v.residual.unwrap_or(f64::INFINITY))
            {
                self.violations.insert(quantity, witness);
            }
        }
        if !value.is_finite() {
            return Err(self.failure(format!(
                "nonfinite independently recomputed {quantity} at {}",
                self.component
            )));
        }
        let target = match quantity {
            "kcl_pu" => &mut self.residuals.kcl_pu,
            "kvl_pu" => &mut self.residuals.kvl_pu,
            "power_link_pu" => &mut self.residuals.power_link_pu,
            "prescribed_power_pu" => &mut self.residuals.prescribed_power_pu,
            "relative_limit_violation" => &mut self.residuals.relative_limit_violation,
            "objective_relative_error" => &mut self.residuals.objective_relative_error,
            _ => return Err(self.failure("unknown physical residual family")),
        };
        *target = target.max(value);
        Ok(())
    }
    /// A current balance residual, against the reference current.
    fn kcl(&mut self, working: f64) -> Result<(), McOpfError> {
        self.mismatch("kcl_pu", working / self.reference.current)
    }
    /// A voltage equation residual, against the reference voltage.
    fn kvl(&mut self, working: f64) -> Result<(), McOpfError> {
        self.mismatch("kvl_pu", working / self.reference.voltage)
    }
    /// A power definition residual, against the reference power.
    fn power_link(&mut self, working: f64) -> Result<(), McOpfError> {
        self.mismatch("power_link_pu", working / self.reference.power)
    }
    /// A prescribed power residual, against the reference power.
    fn prescribed(&mut self, working: f64) -> Result<(), McOpfError> {
        self.mismatch("prescribed_power_pu", working / self.reference.power)
    }
    /// An upper limit. A zero limit has no relative measure, so its excess
    /// is measured against `scale`, the reference of its unit.
    fn cap(&mut self, value: f64, limit: Option<f64>, scale: f64) -> Result<(), McOpfError> {
        let quantity = "relative_limit_violation";
        if !value.is_finite() {
            return self.mismatch(quantity, value);
        }
        if let Some(limit) = limit {
            self.mismatch(
                quantity,
                if limit == 0.0 {
                    value.max(0.0) / scale
                } else {
                    (value / limit - 1.0).max(0.0)
                },
            )?;
        }
        Ok(())
    }
    /// A two sided limit, each side relative to its own bound. A zero bound
    /// has no relative measure, so its excess is measured against `scale`: the
    /// reference of its unit, or one for a ratio or an angle.
    fn interval(
        &mut self,
        value: f64,
        lo: Option<f64>,
        hi: Option<f64>,
        scale: f64,
    ) -> Result<(), McOpfError> {
        let quantity = "relative_limit_violation";
        if !value.is_finite() {
            return self.mismatch(quantity, value);
        }
        let measure = |bound: f64| {
            let own = if bound == 0.0 { scale } else { bound.abs() };
            match self.rule {
                Rule::Physical => own,
                Rule::AtLeastWorkingUnits => own.max(1.0),
            }
        };
        let (below, above) = (
            lo.map(|lo| (lo - value).max(0.0) / measure(lo)),
            hi.map(|hi| (value - hi).max(0.0) / measure(hi)),
        );
        for excess in below.into_iter().chain(above) {
            self.mismatch(quantity, excess)?;
        }
        Ok(())
    }
    /// Record the reference and the largest equation residuals in SI units.
    fn record(&mut self, voltage_base_v: f64, power_base_va: f64) {
        let r = self.reference;
        let residuals = &mut self.residuals;
        residuals.reference_voltage_v = r.voltage * voltage_base_v;
        residuals.reference_power_va = r.power * power_base_va;
        residuals.kcl_a = residuals.kcl_pu * r.current * power_base_va / voltage_base_v;
        residuals.kvl_v = residuals.kvl_pu * r.voltage * voltage_base_v;
        residuals.power_link_va = residuals.power_link_pu * r.power * power_base_va;
    }
    fn finish(self) -> Result<McOpfResiduals, McOpfError> {
        if !self.violations.is_empty() {
            return Err(self.failure(format!(
                "independent multiconductor OPF validation failed: {:?}",
                self.residuals
            )));
        }
        Ok(self.residuals)
    }
}
pub(super) fn check(
    model: &Model,
    x: &[f64],
    solver_objective: f64,
    tolerance: f64,
) -> Result<Checked, McOpfError> {
    check_saved(model, x, solver_objective, Rule::Physical, tolerance)
}

/// `check` for a saved point, under the rule its report version calls for.
pub(super) fn check_saved(
    model: &Model,
    x: &[f64],
    objective: f64,
    rule: Rule,
    tolerance: f64,
) -> Result<Checked, McOpfError> {
    check_with(model, x, Some(objective), rule, tolerance)
}

/// The residuals of a stopped solve's last point, without a verdict: no
/// tolerance, and no objective to compare (POUNCE reports none for a solve
/// stopped from its callback). A nonfinite point or one outside a load
/// law's domain is still refused.
pub(super) fn check_stopped(model: &Model, x: &[f64]) -> Result<Checked, McOpfError> {
    check_with(model, x, None, Rule::Physical, f64::INFINITY)
}

fn check_with(
    model: &Model,
    x: &[f64],
    solver_objective: Option<f64>,
    rule: Rule,
    tolerance: f64,
) -> Result<Checked, McOpfError> {
    let mut checks = Checks::new(rule, tolerance);
    if x.len() != model.problem.n
        || x.iter().any(|x| !x.is_finite())
        || solver_objective.is_some_and(|o| !o.is_finite())
    {
        checks.at(
            "solver point",
            x.iter()
                .position(|v| !v.is_finite())
                .and_then(|i| model.problem.var_names.get(i).cloned()),
        );
        checks.violations.insert(
            "solver_point",
            McOpfViolation {
                quantity: "solver_point".into(),
                component: checks.component.clone(),
                axis: checks.axis.clone(),
                residual: None,
            },
        );
        return Err(checks.failure("invalid or nonfinite solver point/objective"));
    }
    let prep = &model.prep;
    let sb = prep.bases.power_base_va;
    let ib = sb / prep.bases.voltage_base_v;
    let voltage: Vec<_> = model.voltage.iter().map(|v| value(v, x)).collect();
    checks.reference = Reference::calc(model, x, &voltage);
    if rule == Rule::AtLeastWorkingUnits {
        checks.reference = checks.reference.at_least_working_units();
    }
    let reference = checks.reference;
    let mut kcl = vec![C::new(0.0, 0.0); voltage.len()];
    let mut branches = Vec::new();
    for ((br, cols), power_columns) in prep
        .branches
        .iter()
        .zip(&model.branch_current)
        .zip(&model.branch_power)
    {
        let currents: Vec<_> = cols.iter().map(|i| value(i, x)).collect();
        let mut ends: [Vec<C>; 2] = [Vec::new(), Vec::new()];
        let mut powers: [Vec<C>; 2] = [Vec::new(), Vec::new()];
        for k in 0..br.from.len() {
            checks.at(br.identity.clone(), Some(format!("conductor:{k}")));
            if !br.open {
                let drop: C = currents
                    .iter()
                    .enumerate()
                    .map(|(j, i)| C::new(br.r[k][j], br.x[k][j]) * i)
                    .sum();
                checks.kvl((voltage[br.from[k]] - voltage[br.to[k]] - drop).norm())?;
            }
            for (end, nodes, g, b, sign) in [
                (0, &br.from, &br.g_from, &br.b_from, 1.0),
                (1, &br.to, &br.g_to, &br.b_to, -1.0),
            ] {
                checks.at(
                    br.identity.clone(),
                    Some(format!("end:{end}:conductor:{k}")),
                );
                let shunt: C = nodes
                    .iter()
                    .enumerate()
                    .map(|(j, &node)| C::new(g[k][j], b[k][j]) * voltage[node])
                    .sum();
                let current = if br.open {
                    C::new(0.0, 0.0)
                } else {
                    sign * currents[k] + shunt
                };
                let p = voltage[nodes[k]] * current.conj();
                kcl[nodes[k]] -= current;
                checks.cap(current.norm(), br.current_max[k], reference.current)?;
                checks.cap(p.norm(), br.apparent_max[k], reference.power)?;
                if let Some(indices) = power_columns[k][end] {
                    for (index, physical) in indices.into_iter().zip([p.re, p.im]) {
                        checks.power_link(x[index] - physical)?;
                    }
                }
                ends[end].push(current);
                powers[end].push(p);
            }
        }
        branches.push(McOpfBranchResult {
            identity: br.identity.clone(),
            from_terminals: br
                .from
                .iter()
                .map(|&n| McOpfTerminalId::at(prep, n))
                .collect(),
            to_terminals: br
                .to
                .iter()
                .map(|&n| McOpfTerminalId::at(prep, n))
                .collect(),
            open: br.open,
            current_from_a: ends[0].iter().map(|v| array(*v, ib)).collect(),
            current_to_a: ends[1].iter().map(|v| array(*v, ib)).collect(),
            power_from_va: powers[0].iter().map(|v| array(*v, sb)).collect(),
            power_to_va: powers[1].iter().map(|v| array(*v, sb)).collect(),
        });
    }
    let mut transformers = Vec::new();
    for (index, ((tx, cols), power_columns)) in prep
        .transformers
        .iter()
        .zip(&model.transformer_current)
        .zip(&model.transformer_power)
        .enumerate()
    {
        checks.at(tx.identity.clone(), Some("tap".into()));
        let currents: Vec<_> = cols.iter().map(|i| value(i, x)).collect();
        let evaluate = |row: &powerio_matrix::McOpfComplexRow| -> C {
            row.voltage
                .iter()
                .map(|&(k, [r, i])| C::new(r, i) * voltage[k])
                .sum::<C>()
                + row
                    .current
                    .iter()
                    .map(|&(k, [r, i])| C::new(r, i) * currents[k])
                    .sum::<C>()
        };
        let alpha = model.transformer_tap[index].map_or(1.0, |id| x[id]);
        if let Some([lo, hi]) = tx.tap_bounds {
            checks.interval(alpha, Some(lo), Some(hi), 1.0)?;
        }
        for (j, row) in tx.equations.iter().enumerate() {
            checks.at(tx.identity.clone(), Some(format!("equation:{j}")));
            let dynamic = tx.tap_equations.get(j).map_or(C::new(0.0, 0.0), &evaluate);
            // A row with no voltage term balances winding currents.
            let balance = row.voltage.is_empty()
                && tx.tap_equations.get(j).is_none_or(|d| d.voltage.is_empty());
            let residual = (evaluate(row) + alpha * dynamic).norm();
            if balance {
                checks.kcl(residual)?;
            } else {
                checks.kvl(residual)?;
            }
        }
        let mut powers = Vec::new();
        for (coil, &current) in tx.coils.iter().zip(&currents) {
            let u = voltage[coil.positive] - coil.negative.map_or(C::new(0.0, 0.0), |n| voltage[n]);
            powers.push(array(u * current.conj(), sb));
            kcl[coil.positive] -= current;
            if let Some(n) = coil.negative {
                kcl[n] += current;
            }
        }
        let mut ports = Vec::new();
        for (port, ids) in tx.ports.iter().zip(power_columns) {
            checks.at(tx.identity.clone(), Some(port.name.clone()));
            let i = evaluate(&port.current);
            let u = voltage[port.positive] - port.negative.map_or(C::new(0.0, 0.0), |n| voltage[n]);
            let p = u * i.conj();
            ports.push(McOpfPortResult {
                name: port.name.clone(),
                positive: McOpfTerminalId::at(prep, port.positive),
                negative: port.negative.map(|n| McOpfTerminalId::at(prep, n)),
                current_a: array(i, ib),
                power_va: array(p, sb),
                current_limit_a: port.current_max.map(|i| i * ib),
                apparent_limit_va: port.apparent_max.map(|s| s * sb),
            });
            checks.cap(i.norm(), port.current_max, reference.current)?;
            checks.cap(p.norm(), port.apparent_max, reference.power)?;
            if let Some(ids) = ids {
                checks.power_link((p - C::new(x[ids[0]], x[ids[1]])).norm())?;
            }
        }
        transformers.push(super::McOpfTransformerResult {
            identity: tx.identity.clone(),
            coils: tx
                .coils
                .iter()
                .enumerate()
                .map(|(k, c)| McOpfCoilAxis::new(prep, k, c.positive, c.negative))
                .collect(),
            ports,
            tap: tx.tap_bounds.map(|_| tx.calc_physical_tap(alpha)),
            coil_current_a: currents.iter().map(|i| array(*i, ib)).collect(),
            coil_power_va: powers,
        });
    }
    let mut shunts = Vec::new();
    for sh in &prep.shunts {
        let mut currents = Vec::new();
        let mut powers = Vec::new();
        for (k, &node) in sh.terminals.iter().enumerate() {
            let current = sh
                .terminals
                .iter()
                .enumerate()
                .map(|(j, &n)| C::new(sh.g[k][j], sh.b[k][j]) * voltage[n])
                .sum::<C>();
            kcl[node] -= current;
            currents.push(array(current, ib));
            powers.push(array(voltage[node] * current.conj(), sb));
        }
        shunts.push(McOpfShuntResult {
            identity: sh.identity.clone(),
            terminals: sh
                .terminals
                .iter()
                .map(|&n| McOpfTerminalId::at(prep, n))
                .collect(),
            current_a: currents,
            power_va: powers,
        });
    }
    let mut devices = Vec::new();
    let mut objective = 0.0;
    for (dev, cols) in prep.devices.iter().zip(&model.devices) {
        let service_fraction = if let Some((column, nominal_mw)) = cols.shed {
            checks.at(dev.identity.clone(), None);
            checks.interval(x[column], Some(0.0), Some(1.0), 1.0)?;
            objective +=
                model.service.expect("service model").coefficient() * nominal_mw * x[column];
            1.0 - x[column]
        } else {
            1.0
        };
        let mut coil_power = Vec::new();
        let mut coil_current = Vec::new();
        let mut terminal_current = vec![C::new(0.0, 0.0); dev.terminals.len()];
        let mut total = C::new(0.0, 0.0);
        let sign = if dev.kind == McOpfDeviceKind::Load {
            -1.0
        } else {
            1.0
        };
        for (k, coil) in dev.coils.iter().enumerate() {
            checks.at(dev.identity.clone(), Some(format!("coil:{k}")));
            let current = value(&cols.current[k], x);
            let u = voltage[coil.positive] - coil.negative.map_or(C::new(0.0, 0.0), |n| voltage[n]);
            let p = u * current.conj();
            checks.power_link((p - C::new(x[cols.power[k][0]], x[cols.power[k][1]])).norm())?;
            if let Some(law) = &coil.load_law {
                let ratio = u.norm() / law.nominal;
                if let Some(admittance) = law.calc_impedance_admittance() {
                    // A constant impedance law prescribes the coil current.
                    checks.mismatch(
                        "prescribed_power_pu",
                        (current - service_fraction * admittance * u).norm() / reference.current,
                    )?;
                } else {
                    if ratio <= 0.0 && law.terms.iter().flatten().any(|t| t[1] != 0.0) {
                        return Err(checks.failure(format!(
                            "{} coil {k}: load voltage outside positive domain",
                            dev.identity
                        )));
                    }
                    // PowerIO's one load law evaluation.
                    let target = law.calc_power(u.norm()).map(|(power, _)| power);
                    checks
                        .prescribed((p - service_fraction * C::new(target[0], target[1])).norm())?;
                }
            } else if let Some(target) = coil.prescribed {
                checks.prescribed((p - service_fraction * C::new(target[0], target[1])).norm())?;
            }
            checks.interval(p.re, coil.p_min, coil.p_max, reference.power)?;
            checks.interval(p.im, coil.q_min, coil.q_max, reference.power)?;
            checks.cap(current.norm(), coil.current_max, reference.current)?;
            checks.cap(p.norm(), coil.apparent_max, reference.power)?;
            if let Some([a, b]) = coil.power_factor_coefficients {
                checks.prescribed((a * p.re + b * p.im).abs())?;
            }
            for (curve, actual, upper) in [
                (coil.volt_var.as_ref(), p.im, false),
                (coil.volt_watt.as_ref(), p.re, true),
            ] {
                if let Some(curve) = curve {
                    // PowerIO's one droop evaluation.
                    let target = curve
                        .calc_control(curve.calc_monitored_voltage(&voltage))
                        .value;
                    checks.prescribed(if upper {
                        (actual - target).max(0.0)
                    } else {
                        (actual - target).abs()
                    })?;
                }
            }
            if !model.service.is_some_and(|p| p.minimum()) {
                objective += coil.cost * p.re;
            }
            kcl[coil.positive] += sign * current;
            let pos = dev
                .terminals
                .iter()
                .position(|i| *i == coil.positive)
                .ok_or_else(|| {
                    checks.failure(format!(
                        "{}: missing device positive terminal",
                        dev.identity
                    ))
                })?;
            terminal_current[pos] += current;
            if let Some(n) = coil.negative {
                kcl[n] -= sign * current;
                let neg = dev.terminals.iter().position(|i| *i == n).ok_or_else(|| {
                    checks.failure(format!(
                        "{}: missing device negative terminal",
                        dev.identity
                    ))
                })?;
                terminal_current[neg] -= current;
            }
            total += current;
            coil_power.push(array(p, sb));
            coil_current.push(array(current, ib));
        }
        checks.at(dev.identity.clone(), Some("neutral return".into()));
        checks.cap(total.norm(), dev.neutral_current_max, reference.current)?;
        if let Some([lo, hi]) = dev.net_active_bounds {
            checks.at(dev.identity.clone(), Some("net active power".into()));
            checks.interval(
                coil_power.iter().map(|p| p[0] / sb).sum(),
                Some(lo),
                Some(hi),
                reference.power,
            )?;
        }
        devices.push(McOpfDeviceResult {
            identity: dev.identity.clone(),
            terminals: dev
                .terminals
                .iter()
                .map(|&n| McOpfTerminalId::at(prep, n))
                .collect(),
            coils: dev
                .coils
                .iter()
                .enumerate()
                .map(|(k, c)| McOpfCoilAxis::new(prep, k, c.positive, c.negative))
                .collect(),
            terminal_current_a: terminal_current.iter().map(|&i| array(i, ib)).collect(),
            kind: dev.kind,
            coil_power_va: coil_power,
            coil_current_a: coil_current,
            terminal_power_va: dev
                .terminals
                .iter()
                .zip(terminal_current)
                .map(|(&n, i)| array(voltage[n] * i.conj(), sb))
                .collect(),
        });
    }
    for limit in &prep.voltage_limits {
        checks.at(limit.identity.clone(), None);
        let v = if limit.combination.is_empty() {
            (voltage[limit.positive] - limit.negative.map_or(C::new(0.0, 0.0), |n| voltage[n]))
                .norm()
        } else {
            limit
                .combination
                .iter()
                .map(|&(n, [r, i])| C::new(r, i) * voltage[n])
                .sum::<C>()
                .norm()
        };
        checks.cap(v, limit.upper, reference.voltage)?;
        if let Some(floor) = limit.lower.filter(|x| *x > 0.0) {
            checks.mismatch("relative_limit_violation", (1.0 - v / floor).max(0.0))?;
        }
    }
    for limit in &model.unbalance_limits {
        checks.at(limit.identity.clone(), None);
        let magnitude = |combination: &[(usize, [f64; 2])]| {
            combination
                .iter()
                .map(|&(n, [r, i])| C::new(r, i) * voltage[n])
                .sum::<C>()
                .norm()
        };
        checks.cap(
            magnitude(&limit.negative),
            Some(limit.upper * magnitude(&limit.positive)),
            reference.voltage,
        )?;
    }
    for angle in &prep.angle_limits {
        checks.at(angle.identity.clone(), None);
        let z =
            voltage[angle.first] * voltage[angle.second].conj() * C::from_polar(1.0, -angle.offset);
        if z.norm() > 1e-12 {
            checks.interval(z.arg(), Some(angle.lower), Some(angle.upper), 1.0)?;
        }
    }
    let mut power_residuals = powerio_prob::Residuals::default();
    power_residuals.max_active_power_mismatch = Some(0.0);
    power_residuals.max_reactive_power_mismatch = Some(0.0);
    for (i, t) in prep.terminals.iter().enumerate() {
        if !t.grounded {
            // The canonical residual fields use MW/MVAr, including for MC results.
            let mismatch = voltage[i] * kcl[i].conj() * sb / 1e6;
            power_residuals.max_active_power_mismatch = Some(
                power_residuals
                    .max_active_power_mismatch
                    .unwrap()
                    .max(mismatch.re.abs()),
            );
            power_residuals.max_reactive_power_mismatch = Some(
                power_residuals
                    .max_reactive_power_mismatch
                    .unwrap()
                    .max(mismatch.im.abs()),
            );
            checks.at(t.bus.clone(), Some(t.terminal.clone()));
            checks.kcl(kcl[i].norm())?;
        }
    }
    if let Some(solver_objective) = solver_objective {
        checks.at("objective", None);
        checks.mismatch(
            "objective_relative_error",
            (objective - solver_objective) / objective.abs().max(1.0),
        )?;
    }
    checks.record(prep.bases.voltage_base_v, sb);
    let residuals = checks.finish()?;
    Ok(Checked {
        voltage,
        shunts,
        residuals,
        power_residuals,
        branches,
        transformers,
        devices,
        objective,
    })
}

/// Recheck the declared PF using physical ledgers and original input profiles,
/// independently of prepared coefficients and the expression graph. The scale
/// comes from the same ledgers, so a solve, a load service run, a dual check
/// and an import reach one verdict at every working base.
pub(super) fn check_power_factors(
    network: &powerio::MulticonductorNetwork,
    devices: &[McOpfDeviceResult],
    tolerance: f64,
) -> Result<Vec<super::McOpfDiagnostic>, McOpfError> {
    check_power_factors_against(
        network,
        devices,
        calc_reference_power_va(devices),
        tolerance,
    )
}

/// `check_power_factors` for a saved report solved at `power_base_va`.
pub(super) fn check_saved_power_factors(
    network: &powerio::MulticonductorNetwork,
    devices: &[McOpfDeviceResult],
    rule: Rule,
    power_base_va: f64,
    tolerance: f64,
) -> Result<Vec<super::McOpfDiagnostic>, McOpfError> {
    let own = calc_reference_power_va(devices);
    let reference_power_va = match rule {
        Rule::Physical => own,
        Rule::AtLeastWorkingUnits => own.max(power_base_va),
    };
    check_power_factors_against(network, devices, reference_power_va, tolerance)
}

fn check_power_factors_against(
    network: &powerio::MulticonductorNetwork,
    devices: &[McOpfDeviceResult],
    reference_power_va: f64,
    tolerance: f64,
) -> Result<Vec<super::McOpfDiagnostic>, McOpfError> {
    let mut checks = Checks::new(Rule::Physical, tolerance);
    let mut diagnostics = Vec::new();
    for inv in network.ibrs() {
        let Some(pf) = inv
            .control_profile
            .as_ref()
            .and_then(|name| network.control_profiles().iter().find(|c| &c.name == name))
            .and_then(|c| c.power_factor.as_ref())
            .map(|c| c.pf)
        else {
            continue;
        };
        let device = devices
            .iter()
            .find(|d| d.identity == inv.name && d.kind == McOpfDeviceKind::Ibr)
            .ok_or_else(|| checks.failure("missing inverter PF ledger"))?;
        // PowerIO's fixed power factor row `a P + b Q = 0`, `b = -pf`.
        let [a, b] = powerio::electrical::calc_power_factor_coefficients(pf);
        for (k, &[p, q]) in device.coil_power_va.iter().enumerate() {
            checks.at(inv.name.clone(), Some(format!("coil:{k}")));
            // OpenDSS and BMOPF sign: pf > 0 puts Q on the same side as P,
            // so the declared relation is `a * P - pf * Q = 0`.
            checks.mismatch(
                "prescribed_power_pu",
                a * (p / reference_power_va) + b * (q / reference_power_va),
            )?;
            let apparent = p.hypot(q);
            let achieved = (apparent > 0.).then(|| p.abs() / apparent);
            let relative_error = achieved.map(|v| (v - pf.abs()).abs() / pf.abs());
            let wrong_sign = a > 0. && p != 0. && q != 0. && p.signum() * q.signum() != pf.signum();
            if pf.abs() <= tolerance
                || apparent == 0.
                || wrong_sign
                || relative_error.is_some_and(|v| v > tolerance)
            {
                let achieved_text =
                    achieved.map_or_else(|| "undefined".into(), |v| format!("{v:e}"));
                diagnostics.push(super::McOpfDiagnostic {
                    code: "MC_OPF.POWER_FACTOR_ACCURACY_UNQUALIFIED".into(),
                    severity: powerio::DiagnosticSeverity::Warning,
                    message: format!("coil {k}: requested signed PF {pf:e}, achieved |P|/|S| {achieved_text}; the absolute power-equation tolerance does not qualify relative PF accuracy or its P/Q sign relation (undefined at zero dispatch)"),
                    target: Some(inv.name.clone()),
                });
            }
        }
    }
    checks.finish()?;
    Ok(diagnostics)
}
