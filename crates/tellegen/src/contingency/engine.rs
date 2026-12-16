use powerio::{BalancedNetwork, MonitoredSet, SubsystemSet};
use serde::{Deserialize, Serialize};

use crate::contingency::basis::{
    operating_point_using, BaseFlows, Basis, FlowBase, OperatingPoint,
};
use crate::contingency::error::{invalid, Result};
use crate::contingency::list::{
    contingency_kind, expand_list, resolve_list, ContingencyCase, ContingencyCaseDetail,
    ContingencyList, ContingencyListReport, ResolvedCase,
};
use crate::contingency::model::DcModel;
use crate::contingency::monitor::Monitored;
use crate::contingency::prepare::Prepare;
use crate::contingency::report::ScreenPoint;
use crate::contingency::report::{
    BranchFilter, ContingencyDetail, ContingencyFlow, FactorKind, OutageStatus, ScreenChunk,
    ScreenOptions, ScreenReport, MAX_FLOW_TABLE,
};
use crate::contingency::screener::FactorStats;
use crate::contingency::screener::{brute_force_case_flows, FactorCache};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum BranchKey {
    Row(usize),
    Uid(String),
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[non_exhaustive]
pub struct OperatingBranch {
    pub branch: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uid: Option<String>,
    pub pre_mw: f64,
    pub rate_mw: f64,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[non_exhaustive]
pub struct GenDispatch {
    pub gen: usize,
    pub bus: usize,
    pub pg: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[non_exhaustive]
pub struct DcOperatingPoint {
    #[serde(default = "crate::contingency::BusNumbering::missing")]
    pub bus_numbering: crate::contingency::BusNumbering,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rating: Option<crate::contingency::monitor::Rating>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_flows: Option<BaseFlows>,
    pub base_mva: f64,
    pub ref_bus: usize,
    pub generators: Vec<GenDispatch>,
    pub branches: Vec<OperatingBranch>,
}

pub(crate) fn dense_branch(model: &DcModel, key: &BranchKey) -> Result<usize> {
    let found = match key {
        BranchKey::Row(row) => model.branch_ids.iter().position(|&b| b == *row),
        BranchKey::Uid(uid) => {
            let mut rows = model
                .branch_uids
                .iter()
                .enumerate()
                .filter(|(_, u)| u.as_deref() == Some(uid))
                .map(|(e, _)| e);
            let first = rows.next();
            if rows.next().is_some() {
                return Err(invalid(format!(
                    "branch uid {uid:?} is ambiguous; use a row number"
                )));
            }
            first
        }
    };
    found.filter(|&e| model.sw[e] > 0.).ok_or_else(|| {
        invalid(format!(
            "{key:?} is not an in-service branch of the network"
        ))
    })
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Susceptance {
    #[default]
    Nominal,

    Stated,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct DcSetup {
    pub prepare: Prepare,
    pub susceptance: Susceptance,
    #[serde(flatten)]
    pub base: BaseFlows,
}

pub struct Screener {
    model: DcModel,
    cache: FactorCache,

    all_outages: Vec<u32>,
    basis: Basis,
    base: BaseFlows,
    point: OperatingPoint,
}

impl std::fmt::Debug for Screener {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Screener")
            .field("buses", &self.model.n)
            .field("branches", &self.model.m)
            .field("factor", &self.cache.kind())
            .field("basis", &self.basis)
            .field("base", &self.base)
            .finish()
    }
}

impl Screener {
    pub fn new(model: DcModel, basis: Basis) -> Result<Self> {
        Self::with_base(model, basis, BaseFlows::default())
    }

    pub fn with_base(model: DcModel, basis: Basis, base: BaseFlows) -> Result<Self> {
        model.validate_ratings(&model.rate)?;
        model.validate_dc_links()?;
        let cache = FactorCache::new(&model)?;
        let point = operating_point_using(&model, &basis, base, |injection| {
            cache.dc_flows(&model, injection)
        })?;
        Ok(Screener {
            model,
            all_outages: cache.set.list.clone(),
            cache,
            basis,
            base,
            point,
        })
    }

    pub fn from_network(network: &BalancedNetwork, basis: Basis) -> Result<Self> {
        Self::prepared(network, basis, &DcSetup::default())
    }

    pub fn prepared(network: &BalancedNetwork, basis: Basis, setup: &DcSetup) -> Result<Self> {
        let mut model = DcModel::prepared(network, &setup.prepare)?;
        if setup.susceptance == Susceptance::Stated {
            model.scale_to_stated_voltages()?;
        }
        Self::with_base(model, basis, setup.base)
    }

    pub fn model(&self) -> &DcModel {
        &self.model
    }

    pub fn basis(&self) -> &Basis {
        &self.basis
    }

    pub fn base(&self) -> BaseFlows {
        self.base
    }

    pub fn base_flows(&self) -> &[f64] {
        &self.point.flow
    }

    pub fn stated_check(&self) -> Option<&crate::contingency::stated::StatedCheck> {
        self.point.stated.as_ref()
    }

    pub fn factor(&self) -> FactorKind {
        self.cache.kind()
    }

    pub fn factor_stats(&self) -> FactorStats {
        self.cache.stats()
    }

    pub fn contingencies(&self) -> usize {
        self.cache.total()
    }

    pub fn set_basis(&mut self, basis: Basis) -> Result<()> {
        self.point = operating_point_using(&self.model, &basis, self.base, |injection| {
            self.cache.dc_flows(&self.model, injection)
        })?;
        self.basis = basis;
        Ok(())
    }

    pub fn set_base(&mut self, base: BaseFlows) -> Result<()> {
        self.point = operating_point_using(&self.model, &self.basis, base, |injection| {
            self.cache.dc_flows(&self.model, injection)
        })?;
        self.base = base;
        Ok(())
    }

    pub fn monitored(&self, mon: &MonitoredSet, sub: &SubsystemSet) -> Result<Monitored> {
        Monitored::resolve_dc(&self.model, mon, sub).map_err(invalid)
    }

    pub fn tara_monitored(
        &self,
        mon: &str,
        sub: &SubsystemSet,
        exclusions: Option<&crate::contingency::tara::Exclusions>,
    ) -> Result<Monitored> {
        crate::contingency::tara::monitored(&self.model, mon, sub, exclusions).map_err(invalid)
    }

    pub fn restrict_outages(&mut self, filter: &BranchFilter) -> Result<usize> {
        filter.validate().map_err(invalid)?;
        let model = &self.model;
        self.cache.set.list.clone_from(&self.all_outages);
        self.cache
            .set
            .list
            .retain(|&e| filter.keeps(model, e as usize));
        Ok(self.cache.total())
    }

    fn screen_point<'a>(&'a self, options: &'a ScreenOptions) -> Result<ScreenPoint<'a>> {
        self.validate(options)?;
        Ok(ScreenPoint::with_options(
            &self.model,
            &self.point.flow,
            options,
        ))
    }

    fn validate(&self, options: &ScreenOptions) -> Result<()> {
        if !options.threshold.is_finite() || options.threshold < 0. || options.block == 0 {
            return Err(invalid(
                "expected a finite nonnegative loading threshold and a positive block size",
            ));
        }
        options.monitor.validate().map_err(invalid)?;
        if let Some(mon) = &options.monitored {
            mon.validate(&self.model).map_err(invalid)?;
        }
        Ok(())
    }

    fn n1_report(
        &self,
        chunk: &ScreenChunk,
        point: &ScreenPoint<'_>,
        options: &ScreenOptions,
    ) -> ScreenReport {
        ScreenReport::from_chunk(
            chunk,
            &self.model,
            point,
            options,
            self.base,
            self.cache.kind(),
        )
    }

    /// Screen the requested slice, clipping both endpoints to the available outages.
    pub fn screen_range(
        &self,
        options: &ScreenOptions,
        start: usize,
        len: usize,
    ) -> Result<ScreenReport> {
        let point = self.screen_point(options)?;
        check_table(
            point.table.len(),
            len.min(self.contingencies().saturating_sub(start)),
        )?;
        let mut work = self.cache.workspace(options.block);
        let mut out = ScreenChunk::empty(self.model.m, self.cache.total());
        self.cache
            .screen_range(&point, options, start, len, &mut work, &mut out);
        Ok(self.n1_report(&out, &point, options))
    }

    pub fn screen_all(&self, options: &ScreenOptions) -> Result<ScreenReport> {
        let point = self.screen_point(options)?;
        check_table(point.table.len(), self.contingencies())?;
        let out = self.cache.screen_all(&point, options);
        Ok(self.n1_report(&out, &point, options))
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn screen_all_parallel(
        &self,
        options: &ScreenOptions,
        chunk: usize,
    ) -> Result<ScreenReport> {
        check_chunk(chunk)?;
        let point = self.screen_point(options)?;
        check_table(point.table.len(), self.contingencies())?;
        let out = self.cache.screen_all_parallel(&point, options, chunk);
        Ok(self.n1_report(&out, &point, options))
    }

    /// Visit (completed, total) before work and after each batch. Return false to cancel.
    pub fn screen_all_with(
        &self,
        options: &ScreenOptions,
        chunk: usize,
        progress: impl FnMut(usize, usize) -> bool,
    ) -> Result<ScreenReport> {
        let point = self.screen_point(options)?;
        let out = self.batches(&point, options, None, chunk, progress)?;
        Ok(self.n1_report(&out, &point, options))
    }

    fn batches(
        &self,
        point: &ScreenPoint<'_>,
        options: &ScreenOptions,
        cases: Option<&[ResolvedCase]>,
        chunk: usize,
        progress: impl FnMut(usize, usize) -> bool,
    ) -> Result<ScreenChunk> {
        let total = cases.map_or_else(|| self.contingencies(), <[ResolvedCase]>::len);
        check_table(point.table.len(), total)?;
        let mut work = self.cache.workspace(options.block);
        let mut out = ScreenChunk::empty(self.model.m, total);
        batches(total, chunk, progress, |start, len| {
            if start == 0 {
                out.table.reserve_exact(point.table.len() * total);
            }
            let mut block = ScreenChunk::empty(self.model.m, total);
            self.cache.batch(
                point,
                options,
                cases,
                start..start + len,
                &mut work,
                &mut block,
            );
            out.merge(block);
        })?;
        Ok(out)
    }

    pub fn expand(&self, list: &ContingencyList) -> ContingencyList {
        expand_list(list, &self.model)
    }

    pub fn check_flow_table(
        &self,
        options: &ScreenOptions,
        list: Option<&ContingencyList>,
    ) -> Result<()> {
        self.validate(options)?;
        if !options.keeps_flow_table() {
            return Ok(());
        }
        let width = options.watched(&self.model).len();
        let records = match list {
            Some(list) if list.set.automatic.is_empty() => list.cases().len(),
            Some(list) => {
                let expanded = self.expand(list);
                expanded.cases().len() + expanded.set.automatic.len()
            }
            None => self.contingencies(),
        };
        check_table(width, records)
    }

    /// As for an automatic sweep, progress counts the original positions, including unresolved cases.
    pub fn screen_list_with(
        &self,
        list: &ContingencyList,
        options: &ScreenOptions,
        chunk: usize,
        progress: impl FnMut(usize, usize) -> bool,
    ) -> Result<ContingencyListReport> {
        let point = self.screen_point(options)?;
        let resolved = resolve_list(list, &self.model, &self.point.pg);
        let out = self.batches(&point, options, Some(&resolved.cases), chunk, progress)?;
        Ok(ContingencyListReport::from_chunk(
            &out,
            &resolved,
            &self.model,
            &point,
            options,
            self.base,
            self.cache.kind(),
        ))
    }

    /// Return a slice of the expanded list. Case references remain absolute, while
    /// each flow table column corresponds to a position in this slice.
    pub fn screen_list_range(
        &self,
        list: &ContingencyList,
        options: &ScreenOptions,
        start: usize,
        len: usize,
    ) -> Result<ContingencyListReport> {
        let point = self.screen_point(options)?;
        let resolved = resolve_list(list, &self.model, &self.point.pg);
        let total = resolved.cases.len();
        let start = start.min(total);
        let count = len.min(total - start);
        check_table(point.table.len(), count)?;
        let mut work = self.cache.workspace(options.block);
        let mut out = ScreenChunk::empty(self.model.m, total);
        self.cache.batch(
            &point,
            options,
            Some(&resolved.cases),
            start..start + count,
            &mut work,
            &mut out,
        );
        Ok(ContingencyListReport::from_chunk(
            &out,
            &resolved,
            &self.model,
            &point,
            options,
            self.base,
            self.cache.kind(),
        ))
    }

    pub fn screen_list(
        &self,
        list: &ContingencyList,
        options: &ScreenOptions,
    ) -> Result<ContingencyListReport> {
        let resolved = resolve_list(list, &self.model, &self.point.pg);
        let point = self.screen_point(options)?;
        check_table(point.table.len(), resolved.cases.len())?;
        let out = self
            .cache
            .screen_cases_all(&point, options, &resolved.cases);
        Ok(ContingencyListReport::from_chunk(
            &out,
            &resolved,
            &self.model,
            &point,
            options,
            self.base,
            self.cache.kind(),
        ))
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn screen_list_parallel(
        &self,
        list: &ContingencyList,
        options: &ScreenOptions,
        chunk: usize,
    ) -> Result<ContingencyListReport> {
        check_chunk(chunk)?;
        let resolved = resolve_list(list, &self.model, &self.point.pg);
        let point = self.screen_point(options)?;
        check_table(point.table.len(), resolved.cases.len())?;
        let out = self
            .cache
            .screen_cases_parallel(&point, options, &resolved.cases, chunk);
        Ok(ContingencyListReport::from_chunk(
            &out,
            &resolved,
            &self.model,
            &point,
            options,
            self.base,
            self.cache.kind(),
        ))
    }

    fn dense_branch(&self, key: &BranchKey) -> Result<usize> {
        dense_branch(&self.model, key)
    }

    fn resolve_one(&self, case: &ContingencyCase) -> ResolvedCase {
        let list = ContingencyList::new(vec![case.clone()]);
        resolve_list(&list, &self.model, &self.point.pg)
            .cases
            .remove(0)
    }

    fn contingency_flows(
        &self,
        point: &ScreenPoint<'_>,
        opened: &[u32],
        post: &[f64],
    ) -> Vec<ContingencyFlow> {
        let net = &self.model;
        point
            .monitored
            .iter()
            .map(|&l| l as usize)
            .filter(|&l| !opened.contains(&(l as u32)) && post[l].is_finite())
            .map(|l| ContingencyFlow {
                branch: net.branch_ids[l],
                uid: net.branch_uids[l].clone(),
                pre_mw: point.flow[l] * net.base_mva,
                post_mw: post[l] * net.base_mva,
                post_loading: super::report::loading(post[l], point.limit[l]),
            })
            .collect()
    }

    pub fn outage_detail(
        &self,
        key: &BranchKey,
        options: &ScreenOptions,
    ) -> Result<ContingencyDetail> {
        let k = self.dense_branch(key)?;
        let point = self.screen_point(options)?;
        let (status, flows) = match self.cache.outage_flows(&point, k, options.islands) {
            Ok(post) => (
                if self.cache.islands(k) {
                    OutageStatus::IslandDropped
                } else {
                    OutageStatus::Screened
                },
                self.contingency_flows(&point, &self.cache.set.opened(k as u32), &post),
            ),
            Err(status) => (status, Vec::new()),
        };
        Ok(ContingencyDetail {
            branch: self.model.branch_ids[k],
            uid: self.model.branch_uids[k].clone(),
            status,
            flows,
        })
    }

    pub fn outage_brute_force(
        &self,
        key: &BranchKey,
        options: &ScreenOptions,
    ) -> Result<Vec<ContingencyFlow>> {
        let k = self.dense_branch(key)?;
        let point = self.screen_point(options)?;
        if let Some(status) = self.cache.outage_island_status(&point, k, options.islands) {
            return Err(unsolved_island("outage", status));
        }
        let opened = self.cache.set.opened(k as u32);
        let (model, injection) = self.oracle_model();
        let post = brute_force_case_flows(&model, &injection, &opened, &[])?;
        Ok(self.contingency_flows(&point, &opened, &post))
    }

    fn oracle_model(&self) -> (std::borrow::Cow<'_, DcModel>, Vec<f64>) {
        match self.base.flows {
            FlowBase::StatedAc => {
                let (model, injection) = anchored(&self.model, &self.point.flow);
                (std::borrow::Cow::Owned(model), injection)
            }
            _ => (
                std::borrow::Cow::Borrowed(&self.model),
                self.point.injection.clone(),
            ),
        }
    }

    pub fn case_detail(
        &self,
        case: &ContingencyCase,
        options: &ScreenOptions,
    ) -> Result<ContingencyCaseDetail> {
        let resolved = self.resolve_one(case);
        if let Some(reason) = resolved.unresolved {
            return Ok(ContingencyCaseDetail {
                name: case.name.clone(),
                kind: contingency_kind(case),
                status: None,
                unresolved: Some(reason),
                flows: Vec::new(),
            });
        }
        let point = self.screen_point(options)?;
        let (status, flows) = match self.cache.case_flows(&point, &resolved, options.islands) {
            Ok(post) => (
                if self.cache.case_islands(&point, &resolved) {
                    OutageStatus::IslandDropped
                } else {
                    OutageStatus::Screened
                },
                self.contingency_flows(&point, &resolved.branches, &post),
            ),
            Err(status) => (status, Vec::new()),
        };
        Ok(ContingencyCaseDetail {
            name: case.name.clone(),
            kind: contingency_kind(case),
            status: Some(status),
            unresolved: None,
            flows,
        })
    }

    pub fn case_brute_force(
        &self,
        case: &ContingencyCase,
        options: &ScreenOptions,
    ) -> Result<Vec<ContingencyFlow>> {
        let resolved = self.resolve_one(case);
        if let Some(reason) = resolved.unresolved {
            return Err(invalid(format!(
                "case '{}' is unresolved: {reason}",
                case.name
            )));
        }
        let point = self.screen_point(options)?;
        if let Some(status) = self
            .cache
            .case_island_status(&point, &resolved, options.islands)
        {
            return Err(unsolved_island("case", status));
        }
        let (model, injection) = self.oracle_model();
        let post = crate::contingency::screener::brute_force_after_trips(
            &model,
            &injection,
            &resolved.branches,
            &resolved.injections,
            &resolved.generators,
        )?;
        Ok(self.contingency_flows(&point, &resolved.branches, &post))
    }

    pub fn operating_point(&self, options: &ScreenOptions) -> Result<DcOperatingPoint> {
        let net = &self.model;
        let point = self.screen_point(options)?;
        let limit = options.limit(net);
        let branches = point
            .monitored
            .iter()
            .map(|&e| e as usize)
            .map(|e| OperatingBranch {
                branch: net.branch_ids[e],
                uid: net.branch_uids[e].clone(),
                pre_mw: self.point.flow[e] * net.base_mva,
                rate_mw: limit[e] * net.base_mva,
            })
            .collect();
        let generators = (0..net.k)
            .filter(|&j| !net.gen_synthetic[j])
            .map(|j| GenDispatch {
                gen: net.gen_ids[j],
                bus: net.report_bus(net.gen_bus[j]),
                pg: self.point.pg[j] * net.base_mva,
            })
            .collect();
        Ok(DcOperatingPoint {
            bus_numbering: net.bus_numbering(),
            rating: Some(options.rating),
            base_flows: Some(self.base),
            base_mva: net.base_mva,
            ref_bus: net.report_bus(net.ref_bus),
            generators,
            branches,
        })
    }
}

fn unsolved_island(what: &str, status: OutageStatus) -> crate::EngineError {
    invalid(match status {
        OutageStatus::SystemLoss => {
            format!("the {what} cuts the reference bus off from most of the network (system_loss)")
        }
        _ => format!("the {what} splits the network under islands=report"),
    })
}

pub(crate) fn anchored(model: &DcModel, flow: &[f64]) -> (DcModel, Vec<f64>) {
    let mut out = model.clone();
    out.shunt_conductance = vec![0.0; model.n];
    out.flow_offset = vec![0.0; model.m];
    let mut injection = vec![0.0; model.n];
    for e in (0..model.m).filter(|&e| model.sw[e] > 0.0) {
        injection[model.br_from[e]] += flow[e];
        injection[model.br_to[e]] -= flow[e];
        out.flow_offset[e] = flow[e] / model.sw[e];
    }
    (out, injection)
}

fn check_table(width: usize, records: usize) -> Result<()> {
    if width.saturating_mul(records) > MAX_FLOW_TABLE {
        return Err(invalid(format!("the flow table would hold {width} branches x {records} contingencies, past {MAX_FLOW_TABLE} entries; narrow the monitored set or the contingencies")));
    }
    Ok(())
}

pub(crate) fn check_chunk(chunk: usize) -> Result<()> {
    if chunk == 0 {
        return Err(invalid("the batch size must be positive"));
    }
    Ok(())
}

pub(crate) fn batches(
    total: usize,
    chunk: usize,
    mut progress: impl FnMut(usize, usize) -> bool,
    mut solve: impl FnMut(usize, usize),
) -> Result<()> {
    check_chunk(chunk)?;
    let mut start = 0;
    loop {
        if !progress(start, total) {
            return Err(crate::EngineError::new(
                crate::ErrorCode::Cancelled,
                "screening cancelled",
            ));
        }
        if start == total {
            if total == 0 {
                solve(0, 0);
            }
            return Ok(());
        }
        let len = chunk.min(total - start);
        solve(start, len);
        start += len;
    }
}
