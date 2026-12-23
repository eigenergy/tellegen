use super::*;
use sha2::{Digest, Sha256};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Binding {
    Open(ComponentId),
    AlreadyOpen(ComponentId),
    Unresolved(String),
    Unsupported(String),
}

// Keep the PowerIO IR as bytes of text. A round-trip through a generic JSON
// number representation can change the last bit of a setpoint.
#[derive(Serialize, Deserialize)]
pub(super) struct Input {
    pub base_ir: String,
    pub selections: ContingencySet,
    pub subsystems: SubsystemSet,
    pub monitors: MonitoredSet,
    pub expanded: ContingencySet,
    pub bindings: Vec<Binding>,
    pub monitor: ComponentId,
    pub diagnostics: serde_json::Value,
    pub limit_mw: f64,
    pub islands: IslandPolicy,
    pub rating: Rating,
    pub producer: String,
    pub basis: Basis,
    pub base_flows: tellegen::contingency::BaseFlows,
    pub flow_table: bool,
    pub block: usize,
    pub threshold: f64,
}

impl Input {
    pub fn key(&self) -> [u8; 32] {
        Sha256::digest(serde_json::to_vec(self).unwrap()).into()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Outcome {
    Measured(f64),
    Split,
    Unresolved(String),
    AlreadyOpen,
    Unsupported(String),
    MonitorOutaged,
    Missing,
    Failed(OutageStatus),
    Skipped,
    InvocationError(String),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct Row {
    pub input: [u8; 32],
    pub position: usize,
    pub outcome: Outcome,
}

pub(super) struct Batch {
    pub base: DcPfInstance,
    pub input: Input,
    pub screen: Screener,
    pub options: ScreenOptions,
    pub list: ContingencyList,
    pub sign: f64,
    pub watched: usize,
    key: [u8; 32],
    by_number: std::collections::HashMap<usize, usize>,
}

// Never infer an original branch from a lowered row number. A switch or
// star winding may have no such branch, even when the numbers happen to fit.
pub(super) fn branch_id(model: &DcModel, dense: usize) -> Option<ComponentId> {
    let source = model.branch_source_rows[dense]?;
    let line = &model.parsed().branches()[source];
    let identity = model.branch_identity(dense);
    assert_eq!(
        (identity.from_bus, identity.to_bus),
        (line.from.0, line.to.0)
    );
    assert_eq!(model.branch_uids[dense], line.uid);
    ComponentId::new("branch", line.uid.as_deref()?).ok()
}

fn bind_opening(
    model: &DcModel,
    dense: &[Option<usize>],
    case: &powerio::ContingencyCase,
    resolved: &powerio::ResolvedCase,
) -> Result<Binding, String> {
    if !matches!(
        case.actions.as_slice(),
        [ContingencyAction::OpenBranch { .. }]
    ) {
        return Ok(Binding::Unsupported("requires one branch opening".into()));
    }
    if let Some(error) = resolved.unresolved.first() {
        return Ok(Binding::Unresolved(error.reason.name().into()));
    }
    let [c] = resolved.components.as_slice() else {
        return Ok(Binding::Unsupported("requires one bound branch".into()));
    };
    if c.component_type != "branch" {
        return Ok(Binding::Unsupported(c.component_type.into()));
    }
    let id = c.id.clone().ok_or("missing branch id")?;
    let line = &model.parsed().branches()[c.row];
    assert_eq!(
        id,
        ComponentId::new("branch", line.uid.as_deref().unwrap()).unwrap()
    );
    assert_eq!(line.in_service, c.in_service);
    if !c.in_service {
        return Ok(Binding::AlreadyOpen(id));
    }
    let Some(e) = dense[c.row] else {
        return Ok(Binding::Unsupported("no live source mapping".into()));
    };
    assert_eq!(branch_id(model, e).as_ref(), Some(&id));
    Ok(Binding::Open(id))
}

impl Batch {
    pub fn bind(
        base: DcPfInstance,
        findings: &[Diagnostic],
        con: &str,
        sub: &str,
        mon: &str,
        rating: Rating,
    ) -> Result<Self, String> {
        if let Some(d) = findings
            .iter()
            .find(|d| d.severity() >= powerio::DiagnosticSeverity::Error)
        {
            return Err(format!("{} {}", d.code(), d.message()));
        }
        let model = DcModel::from_instance(&base).map_err(|e| e.to_string())?;
        let index = model.equipment_index();
        let con = ContingencySet::parse(con).map_err(|e| e.to_string())?;
        let sub = SubsystemSet::parse(sub).map_err(|e| e.to_string())?;
        let mon = MonitoredSet::parse(mon).map_err(|e| e.to_string())?;
        let expansion = con.set.expand_with(&index, &sub.set);
        if !expansion.set.automatic.is_empty() {
            return Err(format!("unexpanded selection: {:?}", expansion.diagnostics));
        }
        let actions = expansion.set.resolve_with(&index);
        let monitors = mon.set.resolve_with(&index, &sub.set);
        if !monitors.unresolved.is_empty() {
            return Err(format!("{:?}", monitors.unresolved));
        }
        let [MonitorStatement::Branches { branches, .. }] = mon.set.statements.as_slice() else {
            return Err("expected an explicit branch monitor".into());
        };
        let [target] = branches.as_slice() else {
            return Err("expected one terminal pair".into());
        };
        let mut dense = vec![None; base.network().branches().len()];
        for (e, row) in model.branch_source_rows.iter().enumerate() {
            if let Some(row) = row {
                assert!(dense[*row].replace(e).is_none());
            }
        }
        let raw = monitors
            .branch_rows
            .first()
            .copied()
            .ok_or("missing monitor")?;
        let watched = dense[raw].ok_or("monitor has no live source mapping")?;
        let monitor = branch_id(&model, watched).ok_or("missing monitor identity")?;
        let br = &base.network().branches()[raw];
        let sign = if (br.from, br.to) == (target.from, target.to) {
            1.
        } else {
            assert_eq!((br.from, br.to), (target.to, target.from));
            -1.
        };
        assert_eq!(actions.cases.len(), expansion.set.cases.len());
        let mut bindings = Vec::new();
        for (case, resolved) in expansion.set.cases.iter().zip(&actions.cases) {
            assert_eq!(case.name, resolved.name);
            let binding = bind_opening(&model, &dense, case, resolved)?;
            bindings.push(binding);
        }
        let mut diagnostics = findings.to_vec();
        for group in [
            con.diagnostics,
            sub.diagnostics,
            mon.diagnostics,
            expansion.diagnostics,
            actions.diagnostics(),
            monitors.diagnostics(),
            model.diagnostics().to_vec(),
        ] {
            diagnostics.extend(group);
        }
        let mut options = ScreenOptions::default();
        options.islands = IslandPolicy::Report;
        options.flow_table = Some(true);
        options.rating = rating;
        let screen = Screener::new(model, Basis::Setpoints).map_err(|e| e.to_string())?;
        options.monitored = Some(
            screen
                .monitored(&mon.set, &sub.set)
                .map_err(|e| e.to_string())?,
        );
        assert_eq!(options.watched(screen.model()), [watched as u32]);
        let input = Input {
            base_ir: ir(&base),
            selections: con.set,
            subsystems: sub.set,
            monitors: mon.set,
            expanded: expansion.set,
            bindings,
            monitor,
            diagnostics: serde_json::from_str(
                &powerio::serialize_diagnostics(&diagnostics).unwrap(),
            )
            .unwrap(),
            limit_mw: 100.,
            islands: options.islands,
            rating,
            producer: format!(
                "tellegen {} / powerio {}",
                env!("CARGO_PKG_VERSION"),
                powerio::VERSION
            ),
            basis: screen.basis().clone(),
            base_flows: screen.base(),
            flow_table: options.keeps_flow_table(),
            block: options.block,
            threshold: options.threshold,
        };
        let key = input.key();
        let list = ContingencyList::from_set(input.expanded.clone());
        let by_number = screen
            .model()
            .branch_ids
            .iter()
            .copied()
            .enumerate()
            .map(|(dense, number)| (number, dense))
            .collect();
        Ok(Self {
            by_number,
            base,
            input,
            screen,
            options,
            list,
            sign,
            watched,
            key,
        })
    }

    fn observe(&self, report: &ContingencyListReport) -> Vec<Row> {
        let model = self.screen.model();
        assert_eq!(report.total, self.input.bindings.len());
        assert_eq!(report.len, report.cases.len());
        let column = report.monitored.first();
        if let Some(m) = column {
            assert_eq!(report.monitored.len(), 1);
            assert_eq!(m.branch, model.branch_ids[self.watched]);
            assert_eq!(m.uid.as_deref(), Some(self.input.monitor.local_id()));
            let identity = model.branch_identity(self.watched);
            assert_eq!(m.identity.circuit, identity.circuit);
            assert_eq!(
                (m.identity.from_bus, m.identity.to_bus),
                (identity.from_bus, identity.to_bus)
            );
            assert_eq!(m.post_mw.len(), report.len);
        }
        report
            .cases
            .iter()
            .enumerate()
            .map(|(local, case)| {
                let position = report.start + local;
                assert_eq!(case.name, self.input.expanded.cases[position].name);
                let outcome = match &self.input.bindings[position] {
                    Binding::Unresolved(reason) => {
                        let message = case.unresolved.as_ref().unwrap();
                        assert!(message.contains(reason), "{message}");
                        Outcome::Unresolved(message.clone())
                    }
                    Binding::AlreadyOpen(_) => {
                        assert!(case.branches.is_empty());
                        Outcome::AlreadyOpen
                    }
                    Binding::Unsupported(reason) => Outcome::Unsupported(reason.clone()),
                    Binding::Open(id) => {
                        assert_eq!(case.branches.len(), 1, "{case:?}");
                        let e = self.by_number[&case.branches[0]];
                        assert_eq!(branch_id(model, e).as_ref(), Some(id));
                        match case.status.unwrap() {
                            OutageStatus::SplitsNetwork => Outcome::Split,
                            OutageStatus::Screened if id == &self.input.monitor => {
                                Outcome::MonitorOutaged
                            }
                            OutageStatus::Screened => column
                                .and_then(|m| m.post_mw[local])
                                .map_or(Outcome::Missing, |mw| Outcome::Measured(self.sign * mw)),
                            status => Outcome::Failed(status),
                        }
                    }
                };
                Row {
                    input: self.key,
                    position,
                    outcome,
                }
            })
            .collect()
    }

    pub fn all(&self) -> (ContingencyListReport, Vec<Row>) {
        let report = self.screen.screen_list(&self.list, &self.options).unwrap();
        let rows = self.observe(&report);
        (report, rows)
    }

    pub fn range(
        &self,
        start: usize,
        len: usize,
    ) -> Result<(ContingencyListReport, Vec<Row>), String> {
        let report = self
            .screen
            .screen_list_range(&self.list, &self.options, start, len)
            .map_err(|e| e.to_string())?;
        let rows = self.observe(&report);
        Ok((report, rows))
    }

    pub fn interrupted(&self, positions: std::ops::Range<usize>, reason: Option<&str>) -> Vec<Row> {
        positions
            .map(|position| Row {
                position,
                input: self.key,
                outcome: reason.map_or(Outcome::Skipped, |s| Outcome::InvocationError(s.into())),
            })
            .collect()
    }
}

// Accept pages in any order. Holes stay visible until the caller explicitly
// accounts for them or retries. Never turn a missing measurement into zero.
impl Input {
    pub fn collect(&self, rows: &[Row]) -> Result<Vec<Option<Outcome>>, &'static str> {
        let key = self.key();
        let mut slots = vec![None; self.bindings.len()];
        for row in rows {
            if row.input != key {
                return Err("foreign input");
            }
            let i = row.position;
            let slot = slots.get_mut(i).ok_or("position out of bounds")?;
            if slot.is_some() {
                return Err("overlapping positions");
            }
            let valid = match (&self.bindings[i], &row.outcome) {
                (_, Outcome::Skipped | Outcome::InvocationError(_)) => true,
                (Binding::AlreadyOpen(_), Outcome::AlreadyOpen) => true,
                (Binding::Unresolved(reason), Outcome::Unresolved(s)) => s.starts_with(reason),
                (Binding::Unsupported(reason), Outcome::Unsupported(s)) => s == reason,
                (Binding::Open(id), Outcome::Measured(mw)) => id != &self.monitor && mw.is_finite(),
                (Binding::Open(id), Outcome::MonitorOutaged) => id == &self.monitor,
                (
                    Binding::Open(_),
                    Outcome::Split
                    | Outcome::Missing
                    | Outcome::Failed(OutageStatus::NotConverged | OutageStatus::NearSingular),
                ) => true,
                _ => false,
            };
            if !valid {
                return Err("inconsistent outcome");
            }
            *slot = Some(row.outcome.clone());
        }
        Ok(slots)
    }
}
