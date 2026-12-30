use super::*;

#[derive(Debug, Clone, PartialEq)]
pub(super) enum Binding {
    /// The branch to open and the loads the case removes with it.
    Open(ComponentId, Vec<ComponentId>),
    AlreadyOpen(ComponentId),
    Unresolved(String),
    Unsupported(String),
}

pub(super) struct Input {
    pub selections: ContingencySet,
    pub subsystems: SubsystemSet,
    pub expanded: ContingencySet,
    pub bindings: Vec<Binding>,
    pub monitor: ComponentId,
    pub diagnostics: serde_json::Value,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Outcome {
    Measured(f64),
    Split,
    Unresolved(String),
    AlreadyOpen,
    Unsupported(String),
    MonitorOutaged,
    Missing,
    Failed(OutageStatus),
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Row {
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

// A report states a removed load by its one-based source row.
fn load_id(model: &DcModel, row: usize) -> ComponentId {
    let load = &model.parsed().loads()[row - 1];
    ComponentId::new("load", load.uid.as_deref().unwrap()).unwrap()
}

fn bind_opening(
    model: &DcModel,
    dense: &[Option<usize>],
    case: &powerio::ContingencyCase,
    resolved: &powerio::ResolvedCase,
) -> Result<Binding, String> {
    let [ContingencyAction::OpenBranch { .. }, rest @ ..] = case.actions.as_slice() else {
        return Ok(Binding::Unsupported("requires one branch opening".into()));
    };
    if !rest
        .iter()
        .all(|a| matches!(a, ContingencyAction::RemoveLoad { .. }))
    {
        return Ok(Binding::Unsupported(
            "requires load removals after the opening".into(),
        ));
    }
    if let Some(error) = resolved.unresolved.first() {
        return Ok(Binding::Unresolved(error.reason.name().into()));
    }
    let [c, removed @ ..] = resolved.components.as_slice() else {
        return Ok(Binding::Unsupported("requires one bound branch".into()));
    };
    if c.component_type != "branch" {
        return Ok(Binding::Unsupported(c.component_type.into()));
    }
    let mut loads = Vec::new();
    for load in removed {
        if load.component_type != "load" || !load.in_service {
            return Ok(Binding::Unsupported(
                "requires one bound branch and loads in service".into(),
            ));
        }
        loads.push(load.id.clone().ok_or("missing load id")?);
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
    Ok(Binding::Open(id, loads))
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
            selections: con.set,
            subsystems: sub.set,
            expanded: expansion.set,
            bindings,
            monitor,
            diagnostics: serde_json::from_str(
                &powerio::serialize_diagnostics(&diagnostics).unwrap(),
            )
            .unwrap(),
        };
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
                    Binding::Open(id, loads) => {
                        assert_eq!(case.branches.len(), 1, "{case:?}");
                        let e = self.by_number[&case.branches[0]];
                        assert_eq!(branch_id(model, e).as_ref(), Some(id));
                        let removed: Vec<_> =
                            case.loads.iter().map(|&row| load_id(model, row)).collect();
                        assert_eq!(&removed, loads, "{case:?}");
                        match case.status.unwrap() {
                            OutageStatus::SplitsNetwork => Outcome::Split,
                            OutageStatus::Screened if id == &self.input.monitor => {
                                // An opened monitor has no post-outage flow.
                                assert_eq!(column.map(|m| m.post_mw[local]), Some(None));
                                Outcome::MonitorOutaged
                            }
                            OutageStatus::Screened => column
                                .and_then(|m| m.post_mw[local])
                                .map_or(Outcome::Missing, |mw| Outcome::Measured(self.sign * mw)),
                            status => Outcome::Failed(status),
                        }
                    }
                };
                Row { position, outcome }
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
}
