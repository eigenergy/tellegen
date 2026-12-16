//! Schedule transfer columns in blocks, preserving the order of the
//! requested contingencies and of every monitored table.

use std::ops::Range;

use super::island::IslandPlan;
use super::outage::Workspace;
use super::FactorCache;
use crate::contingency::list::ResolvedCase;
use crate::contingency::report::{
    InterfaceViolation, IslandPolicy, OutageStatus, ScreenChunk, ScreenOptions, ScreenPoint,
    Violation,
};

enum Request<'a> {
    Single([u32; 1]),
    Pair([u32; 2]),
    Named(&'a ResolvedCase),
}

impl Request<'_> {
    fn opened(&self) -> &[u32] {
        match self {
            Self::Single(v) => v,
            Self::Pair(v) => v,
            Self::Named(case) => &case.branches,
        }
    }

    fn injections(&self) -> &[(u32, f64)] {
        match self {
            Self::Named(case) => &case.injections,
            _ => &[],
        }
    }
}

struct Job<'a> {
    request: Request<'a>,
    removed: Option<Vec<bool>>,
    id: u32,
    plan: Option<Box<IslandPlan>>,
    unsolved: Option<OutageStatus>,
    col: usize,
}

impl Job<'_> {
    fn edits(&self) -> (&[u32], &[(u32, f64)]) {
        match &self.plan {
            Some(plan) => (&plan.case.branches, &plan.case.injections),
            None => (self.request.opened(), self.request.injections()),
        }
    }

    fn columns(&self) -> usize {
        if self.unsolved.is_some() {
            return 0;
        }
        if let Some(plan) = &self.plan {
            return plan.case.columns();
        }
        match self.request {
            Request::Named(case) => case.columns(),
            _ => self.request.opened().len(),
        }
    }

    fn complete(&self, out: &mut ScreenChunk, status: OutageStatus, worst: (u32, f64)) {
        let (count, pu) = self.plan.as_ref().map_or((0, 0.), |p| (p.buses, p.pu));
        out.outage.push(self.id);
        out.status.push(status);
        out.worst_line.push(worst.0);
        out.worst_loading.push(worst.1);
        out.island_buses.push(count);
        out.island_pu.push(pu);
    }

    fn skip(&self, out: &mut ScreenChunk, status: OutageStatus) {
        out.table
            .extend(std::iter::repeat_n(f64::NAN, out.table_width));
        self.complete(out, status, (u32::MAX, 0.));
    }
}

impl FactorCache {
    pub(crate) fn total(&self) -> usize {
        self.set.list.len()
    }

    fn request(&self, k: u32) -> Request<'static> {
        match self.set.partner(k as usize) {
            None => Request::Single([k]),
            Some(other) => Request::Pair([k, other]),
        }
    }

    fn job<'a>(
        &self,
        point: &ScreenPoint<'_>,
        policy: IslandPolicy,
        id: u32,
        request: Request<'a>,
    ) -> Job<'a> {
        let mut plan = self
            .island_plan(point, request.opened(), request.injections())
            .map(Box::new);
        let unsolved = plan
            .as_ref()
            .and_then(|p| self.island_status(p.buses, policy));
        if let (Some(plan), None) = (&mut plan, unsolved) {
            // Named edits can already have tripped a converter. For every
            // remaining terminal in the reference island, undo its fixed
            // setpoint once. Keep pre-outage imports in the island report.
            let tripped: &[u32] = match &request {
                Request::Named(case) => &case.generators,
                _ => &[],
            };
            let net = point.model;
            let cut = |b| self.cut_off(&plan.mask, b);
            for j in net.cut_terminals(cut) {
                let bus = net.gen_bus[j as usize];
                if !cut(bus) && !tripped.contains(&j) {
                    plan.case
                        .injections
                        .push((bus as u32, -net.gen_pg[j as usize]));
                }
            }
        }
        // Avoid searching a long list for every monitored branch.
        let removed = (request.opened().len() > 8).then(|| {
            let mut mask = vec![false; self.m];
            for &k in request.opened() {
                mask[k as usize] = true;
            }
            mask
        });
        Job {
            removed,
            request,
            id,
            plan,
            unsolved,
            col: 0,
        }
    }

    fn surviving(&self, job: &Job<'_>, e: usize) -> bool {
        e < self.m
            && !job.removed.as_ref().map_or_else(
                || job.request.opened().contains(&(e as u32)),
                |mask| mask[e],
            )
            && !job
                .plan
                .as_ref()
                .is_some_and(|p| self.de_energized(&p.mask, e))
    }

    // Solve the change equations directly for a wide simultaneous
    // outage. Apply the missing base powers as injections at the
    // surviving terminals. This also works for a stated AC starting point.
    fn fresh_direction(&self, job: &Job<'_>, base: &[f64]) -> Option<Vec<f64>> {
        let mut rhs = vec![0.; self.n];
        let mut edges = Vec::with_capacity(self.m);
        for (e, &flow) in base.iter().enumerate() {
            let (f, t) = (self.from[e], self.to[e]);
            if !self.surviving(job, e) {
                rhs[f] += flow;
                rhs[t] -= flow;
            } else if self.closed[e] && f != t {
                edges.push((f, t, self.w[e]));
            }
        }
        for &(bus, p) in job.request.injections() {
            rhs[bus as usize] += p;
        }
        if let Some(plan) = &job.plan {
            for (i, p) in rhs.iter_mut().enumerate() {
                if self.cut_off(&plan.mask, i) {
                    *p = 0.;
                }
            }
        }
        rhs[self.ref_bus] = 0.;
        if rhs.iter().any(|p| !p.is_finite()) {
            return None;
        }
        let factor =
            powerio_matrix::GroundedLaplacianFactor::from_edges(self.n, &edges, &[self.ref_bus])
                .ok()?;
        let x = factor.solve(&rhs);
        super::check_solution(&edges, self.ref_bus, &rhs, &x).ok()?;
        let mut result = vec![0.; self.n];
        for (i, &row) in self.pbus.iter().enumerate() {
            result[row as usize] = x[i];
        }
        Some(result)
    }

    fn single_direction(&self, point: &ScreenPoint<'_>, job: &Job<'_>) -> Option<Vec<f64>> {
        let cols = job.columns();
        if !self.fits_update(cols) {
            return self.fresh_direction(job, point.flow);
        }
        let mut work = self.workspace(cols);
        let (opened, changes) = job.edits();
        self.set_case_rhs(&mut work.rhs, 0, opened, changes);
        self.solve_block(&mut work, cols);
        let (x, s) = self.direction(point.flow, opened, !changes.is_empty(), &mut work, 0)?;
        Some(x.iter().map(|v| v * s).collect())
    }

    fn detail(&self, point: &ScreenPoint<'_>, job: Job<'_>) -> Result<Vec<f64>, OutageStatus> {
        if let Some(status) = job.unsolved {
            return Err(status);
        }
        let x = self
            .single_direction(point, &job)
            .ok_or(OutageStatus::NearSingular)?;
        (0..self.m)
            .map(|e| {
                if !self.surviving(&job, e) {
                    return Ok(f64::NAN);
                }
                let p = point.flow[e] + self.change(&x, e);
                p.is_finite().then_some(p).ok_or(OutageStatus::NotConverged)
            })
            .collect()
    }

    pub(crate) fn case_flows(
        &self,
        point: &ScreenPoint<'_>,
        case: &ResolvedCase,
        policy: IslandPolicy,
    ) -> Result<Vec<f64>, OutageStatus> {
        self.detail(point, self.job(point, policy, 0, Request::Named(case)))
    }

    pub(crate) fn outage_flows(
        &self,
        point: &ScreenPoint<'_>,
        k: usize,
        policy: IslandPolicy,
    ) -> Result<Vec<f64>, OutageStatus> {
        self.detail(
            point,
            self.job(point, policy, k as u32, self.request(k as u32)),
        )
    }

    fn scan(
        &self,
        point: &ScreenPoint<'_>,
        options: &ScreenOptions,
        job: &Job<'_>,
        x: &[f64],
        scale: f64,
        out: &mut ScreenChunk,
    ) {
        let post = |e: usize| point.flow[e] + self.change(x, e) * scale;
        let mut worst = (u32::MAX, 0.);
        for &line in &point.monitored {
            let e = line as usize;
            if !self.surviving(job, e) {
                continue;
            }
            let p = post(e);
            let inverse = point.inv_fmax[e];
            let value = if inverse.is_finite() {
                p.abs() * inverse
            } else {
                // A finite ratio can survive overflow of the reciprocal.
                p.abs() / point.limit[e]
            };
            let multiple = (inverse > 0. && value.is_finite()).then_some(value);
            if let Some(v) = multiple {
                if worst.0 == u32::MAX || v > worst.1 {
                    worst = (line, v);
                }
                if v > out.line_worst_loading[e] {
                    out.line_worst_loading[e] = v;
                    out.line_worst_outage[e] = job.id;
                }
            }
            if exceeds(
                p * point.base_mva,
                value,
                point.limit[e] == 0.,
                options.threshold,
            ) {
                out.violations.push(Violation {
                    outage: job.id,
                    line,
                    post_loading: multiple,
                    post_pu: p,
                });
            }
        }
        out.table.extend(point.table.iter().map(|&k| {
            let e = k as usize;
            if self.surviving(job, e) {
                post(e)
            } else {
                f64::NAN
            }
        }));
        for (i, interface) in point.interfaces.iter().enumerate() {
            let p: f64 = interface
                .members
                .iter()
                .filter(|&&(e, _)| self.surviving(job, e as usize))
                .map(|&(e, sign)| sign * post(e as usize))
                .sum();
            if out.interface_worst_outage[i] == u32::MAX
                || p.abs() > out.interface_worst_pu[i].abs()
            {
                out.interface_worst_pu[i] = p;
                out.interface_worst_outage[i] = job.id;
            }
            let Some(rate) = interface.rating_mw else {
                continue;
            };
            let mw = p * point.base_mva;
            let value = if rate > 0. { mw.abs() / rate } else { 0. };
            let multiple = (rate > 0. && value.is_finite()).then_some(value);
            if exceeds(mw, value, rate == 0., options.threshold) {
                out.interface_violations.push(InterfaceViolation {
                    outage: job.id,
                    interface: i as u32,
                    post_loading: multiple,
                    post_pu: p,
                });
            }
        }
        let status = if job.plan.as_ref().is_some_and(|p| p.buses > 0) {
            OutageStatus::IslandDropped
        } else {
            OutageStatus::Screened
        };
        job.complete(out, status, worst);
    }

    fn flush(
        &self,
        point: &ScreenPoint<'_>,
        options: &ScreenOptions,
        work: &mut Workspace,
        pending: &mut Vec<Job<'_>>,
        cols: usize,
        out: &mut ScreenChunk,
    ) {
        if pending.is_empty() {
            return;
        }
        self.solve_block(work, cols);
        for job in pending.drain(..) {
            if let Some(status) = job.unsolved {
                job.skip(out, status);
                continue;
            }
            let (opened, changes) = job.edits();
            match self.direction(point.flow, opened, !changes.is_empty(), work, job.col) {
                Some((x, s)) => self.scan(point, options, &job, x, s, out),
                None => job.skip(out, OutageStatus::NearSingular),
            }
        }
    }

    pub(crate) fn batch(
        &self,
        point: &ScreenPoint<'_>,
        opts: &ScreenOptions,
        cases: Option<&[ResolvedCase]>,
        range: Range<usize>,
        work: &mut Workspace,
        out: &mut ScreenChunk,
    ) {
        let total = cases.map_or_else(|| self.total(), <[ResolvedCase]>::len);
        let start = range.start.min(total);
        let end = range.end.min(total).max(start);
        out.start = start;
        out.len = end - start;
        out.total = total;
        out.table_width = point.table.len();
        out.table.reserve_exact(out.table_width * out.len);
        out.interface_worst_pu.resize(point.interfaces.len(), 0.);
        out.interface_worst_outage
            .resize(point.interfaces.len(), u32::MAX);
        let block = work.block().min(opts.block.max(1));
        let mut pending = Vec::new();
        let mut cols = 0;
        for i in start..end {
            let (id, request) = if let Some(cases) = cases {
                let case = &cases[i];
                if case.unresolved.is_some() {
                    continue;
                }
                (i as u32, Request::Named(case))
            } else {
                let k = self.set.list[i];
                (k, self.request(k))
            };
            let mut job = self.job(point, opts.islands, id, request);
            let need = job.columns();
            let wide = need > block || !self.fits_update(need);
            if wide || cols + need > block || pending.len() == block {
                self.flush(point, opts, work, &mut pending, cols, out);
                cols = 0;
            }
            if wide {
                match self.single_direction(point, &job) {
                    Some(x) => self.scan(point, opts, &job, &x, 1., out),
                    None => job.skip(out, OutageStatus::NearSingular),
                }
                continue;
            }
            if need > 0 {
                let (opened, changes) = job.edits();
                self.set_case_rhs(&mut work.rhs, cols, opened, changes);
            }
            job.col = cols;
            cols += need;
            pending.push(job);
        }
        self.flush(point, opts, work, &mut pending, cols, out);
    }

    pub(crate) fn screen_range(
        &self,
        point: &ScreenPoint<'_>,
        opts: &ScreenOptions,
        start: usize,
        len: usize,
        work: &mut Workspace,
        out: &mut ScreenChunk,
    ) {
        self.batch(
            point,
            opts,
            None,
            start..start.saturating_add(len),
            work,
            out,
        );
    }

    pub(crate) fn screen_all(&self, point: &ScreenPoint<'_>, opts: &ScreenOptions) -> ScreenChunk {
        let mut out = ScreenChunk::empty(self.m, self.total());
        self.screen_range(
            point,
            opts,
            0,
            self.total(),
            &mut self.workspace(opts.block),
            &mut out,
        );
        out
    }

    pub(crate) fn screen_cases_all(
        &self,
        point: &ScreenPoint<'_>,
        opts: &ScreenOptions,
        cases: &[ResolvedCase],
    ) -> ScreenChunk {
        let mut out = ScreenChunk::empty(self.m, cases.len());
        self.batch(
            point,
            opts,
            Some(cases),
            0..cases.len(),
            &mut self.workspace(opts.block),
            &mut out,
        );
        out
    }
}

fn exceeds(mw: f64, multiple: f64, zero: bool, threshold: f64) -> bool {
    if zero {
        mw.abs() > 1e-6
    } else {
        // An overflowing multiple still signals a violation.
        multiple > threshold
    }
}
