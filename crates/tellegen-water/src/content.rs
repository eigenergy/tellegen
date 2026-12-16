//! The content model as a Clarabel conic program.
//!
//! Variables are one flow `q̂_l` per open link and one epigraph `t̂_k` per
//! power term, in per-unit: `q = Q q̂` with `Q` the flow base, heads in units
//! of the head base `H`. A term `Φ(q) = K |q|^p / p` becomes `τ ≥ |κ q̂|^p`
//! with `κ = (K Q^(p-1) / (p H))^(1/p)` and unit cost on `τ`: the triple
//! `(τ, 1, κ q̂)` lies in the power cone of exponent `1/p`.

use clarabel::algebra::CscMatrix;
use clarabel::solver::SupportedConeT::{NonnegativeConeT, PowerConeT, ZeroConeT};
use clarabel::solver::{DefaultSettings, DefaultSolver, IPSolver, SolverStatus, SupportedConeT};
use powerio_water::hydraulics::{FlowDirection, HydraulicSnapshot, LinkLaw};
use serde::{Deserialize, Serialize};

use crate::gga::CSMALL;
use crate::residuals::{check_solution, HydraulicResiduals};

/// Why a snapshot cannot be solved as a content model.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[non_exhaustive]
pub enum WaterFlowError {
    /// Active pressure or flow control valves are set point controls, not
    /// head loss laws; fix their status, or solve with NC or NCD.
    ControlValves(Vec<String>),
    /// These junctions are connected to no reservoir or tank through open
    /// links, so their heads are undetermined.
    Unanchored(Vec<String>),
    /// The solver proved, or stopped at a point indicating, that no state
    /// meets the constraints (a pressure floor the pumps cannot reach).
    Infeasible(String),
    /// The solver did not reach an answer.
    Solver(String),
    /// The caller's progress sink asked to stop.
    Stopped,
}

impl std::fmt::Display for WaterFlowError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ControlValves(ids) => write!(
                f,
                "active control valves have no head loss law in the content model: {}",
                ids.join(", ")
            ),
            Self::Unanchored(ids) => write!(
                f,
                "junctions not connected to a reservoir or tank: {}",
                ids.join(", ")
            ),
            Self::Infeasible(s) => write!(f, "infeasible: {s}"),
            Self::Stopped => write!(f, "stopped on request"),
            Self::Solver(s) => write!(f, "{s}"),
        }
    }
}

impl std::error::Error for WaterFlowError {}

/// Solver options.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(default)]
pub struct WaterFlowOptions {
    /// Clarabel's gap and feasibility tolerances.
    pub tolerance: f64,
    pub max_iter: u32,
}

impl Default for WaterFlowOptions {
    fn default() -> Self {
        Self {
            tolerance: 1e-10,
            max_iter: 200,
        }
    }
}

impl WaterFlowOptions {
    pub(crate) fn validate(self) -> Result<(), WaterFlowError> {
        if !(self.tolerance.is_finite() && self.tolerance > 0.0 && self.max_iter > 0) {
            return Err(WaterFlowError::Solver(
                "use a positive finite tolerance and a positive iteration limit".into(),
            ));
        }
        Ok(())
    }
}

/// The steady state of a snapshot.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct WaterFlowSolution {
    /// Flow on each snapshot link, m³/s, positive from `from` to `to`; zero
    /// on closed links.
    pub flows: Vec<f64>,
    /// Head at each snapshot node, m.
    pub heads: Vec<f64>,
    /// Emitter outflow at each node, m³/s.
    pub emitter_flows: Vec<f64>,
    /// The content at the optimum, m⁴/s (head × flow).
    pub content: f64,
    /// Interior point iterations.
    pub iterations: u32,
    /// Newton polishing iterations, or `None` when polishing was refused and
    /// the conic point is the answer.
    pub newton_iterations: Option<u32>,
    /// The independent check of the head loss laws and mass balance.
    pub residuals: HydraulicResiduals,
}

/// The loosest tolerance a stalled Clarabel solve is retried at.
pub(crate) const RETRY_LIMIT: f64 = 1e-6;

/// The largest head residual (m) at which a state polished from a stalled
/// conic point is accepted.
const STALL_HEAD_TOL: f64 = 1e-6;
/// The largest mass balance residual, relative to the flow base, at which a
/// state polished from a stalled conic point is accepted.
const STALL_BALANCE_TOL: f64 = 1e-9;

/// One power term `K |q|^p / p` on variable `var`.
struct PowerTerm {
    var: usize,
    k: f64,
    p: f64,
}

/// Union-find over node indices.
fn find(parent: &mut [usize], mut i: usize) -> usize {
    while parent[i] != i {
        parent[i] = parent[parent[i]];
        i = parent[i];
    }
    i
}

/// Refuse snapshots with junctions that have no path to a fixed head, and,
/// unless `allow_controls`, active control valves (the content model has
/// no law for a set point; NC and NCD state them as complementarity).
/// Refuse the pump laws `what` does not yet formulate (custom curves and
/// constant power); GGA solves them.
pub(crate) fn refuse_pump_tables(
    snapshot: &HydraulicSnapshot,
    what: &str,
) -> Result<(), WaterFlowError> {
    let ids: Vec<&str> = snapshot
        .links
        .iter()
        .filter(|l| matches!(l.law, LinkLaw::PumpTable { .. } | LinkLaw::PumpPower { .. }))
        .map(|l| l.id.as_str())
        .collect();
    if ids.is_empty() {
        return Ok(());
    }
    Err(WaterFlowError::Solver(format!(
        "{what} does not yet formulate custom-curve or constant-power pumps: {}",
        ids.join(", ")
    )))
}

pub(crate) fn check_solvable(
    snapshot: &HydraulicSnapshot,
    allow_controls: bool,
) -> Result<(), WaterFlowError> {
    check_controls(snapshot, allow_controls)?;
    check_anchored(snapshot)
}

/// [`check_solvable`]'s control valve half alone, for a solver (GGA) that
/// settles unsupplied islands itself.
pub(crate) fn check_controls(
    snapshot: &HydraulicSnapshot,
    allow_controls: bool,
) -> Result<(), WaterFlowError> {
    if snapshot.nodes.is_empty() {
        return Err(WaterFlowError::Solver(
            "the water network has no nodes".into(),
        ));
    }
    if let Some(note) = snapshot.diagnostics.iter().find(|d| {
        d.code() == "BUILD.WATER.ASSUMPTION" && d.message().contains("demand driven (DDA)")
    }) {
        return Err(WaterFlowError::Solver(note.message().to_owned()));
    }
    let controls: Vec<String> = snapshot
        .links
        .iter()
        .filter(|l| matches!(l.law, LinkLaw::Control { .. }))
        .map(|l| l.id.clone())
        .collect();
    if !allow_controls && !controls.is_empty() {
        return Err(WaterFlowError::ControlValves(controls));
    }
    Ok(())
}

/// Every junction must reach a fixed head through open links.
fn check_anchored(snapshot: &HydraulicSnapshot) -> Result<(), WaterFlowError> {
    let nodes = &snapshot.nodes;
    let links = &snapshot.links;
    let mut parent: Vec<usize> = (0..nodes.len()).collect();
    for l in links {
        if !matches!(l.law, LinkLaw::Closed) {
            let (a, b) = (find(&mut parent, l.from), find(&mut parent, l.to));
            parent[a] = b;
        }
    }
    let mut anchored = vec![false; nodes.len()];
    for (i, n) in nodes.iter().enumerate() {
        if n.fixed_head.is_some() {
            let root = find(&mut parent, i);
            anchored[root] = true;
        }
    }
    let unanchored: Vec<String> = (0..nodes.len())
        .filter(|&i| nodes[i].fixed_head.is_none() && !anchored[find(&mut parent, i)])
        .map(|i| nodes[i].id.clone())
        .collect();
    if !unanchored.is_empty() {
        return Err(WaterFlowError::Unanchored(unanchored));
    }

    Ok(())
}

/// Solve the content model of `snapshot`.
#[allow(clippy::too_many_lines)] // one block per element kind, kept together
pub fn solve_water_flow(
    snapshot: &HydraulicSnapshot,
    options: WaterFlowOptions,
) -> Result<WaterFlowSolution, WaterFlowError> {
    options.validate()?;
    check_solvable(snapshot, false)?;
    refuse_pump_tables(snapshot, "the content model")?;
    let nodes = &snapshot.nodes;
    let links = &snapshot.links;

    // Bases: total demand (at least 1 L/s) and the largest fixed head span.
    let total_demand: f64 = nodes.iter().map(|n| n.demand.abs()).sum();
    let q_base = total_demand.max(1e-3);
    let h_base = nodes
        .iter()
        .filter_map(|n| n.fixed_head)
        .map(f64::abs)
        .fold(1.0, f64::max);

    // Junction rows: dense index among junctions.
    let junction_row: Vec<Option<usize>> = {
        let mut next = 0;
        nodes
            .iter()
            .map(|n| {
                (n.fixed_head.is_none()).then(|| {
                    next += 1;
                    next - 1
                })
            })
            .collect()
    };
    let n_junction = junction_row.iter().flatten().count();

    // Columns: one flow per open link, one per emitter, then the epigraphs.
    let mut link_var = vec![None; links.len()];
    let mut n_var = 0;
    let mut linear: Vec<f64> = Vec::new();
    let mut one_sided: Vec<usize> = Vec::new();
    let mut terms: Vec<PowerTerm> = Vec::new();
    // Incidence entries (junction row, var, ±1) for the balance rows.
    let mut incidence: Vec<(usize, usize, f64)> = Vec::new();

    let fixed = |i: usize| nodes[i].fixed_head;
    for (li, l) in links.iter().enumerate() {
        if matches!(l.law, LinkLaw::Closed) {
            continue;
        }
        let var = n_var;
        n_var += 1;
        link_var[li] = Some(var);
        // −H_from + H_to for fixed ends, per unit.
        let mut c = 0.0;
        if let Some(h) = fixed(l.from) {
            c -= h / h_base;
        }
        if let Some(h) = fixed(l.to) {
            c += h / h_base;
        }
        if let Some(row) = junction_row[l.from] {
            incidence.push((row, var, 1.0));
        }
        if let Some(row) = junction_row[l.to] {
            incidence.push((row, var, -1.0));
        }
        match l.law {
            LinkLaw::Resistance {
                r,
                alpha,
                m,
                direction,
            } => {
                if r > 0.0 {
                    terms.push(PowerTerm {
                        var,
                        k: r,
                        p: alpha + 1.0,
                    });
                }
                if m > 0.0 {
                    terms.push(PowerTerm { var, k: m, p: 3.0 });
                }
                if r <= 0.0 && m <= 0.0 {
                    // A lossless link (an open valve without a minor loss)
                    // has GGA's linear loss CSMALL q: content CSMALL q²/2.
                    terms.push(PowerTerm {
                        var,
                        k: CSMALL,
                        p: 2.0,
                    });
                }
                if direction == FlowDirection::Forward {
                    one_sided.push(var);
                }
            }
            LinkLaw::PumpCurve { a, b, c: exponent } => {
                c -= a / h_base;
                terms.push(PowerTerm {
                    var,
                    k: b,
                    p: exponent + 1.0,
                });
                one_sided.push(var);
            }
            LinkLaw::Closed | LinkLaw::Control { .. } => unreachable!("filtered above"),
            _ => {
                return Err(WaterFlowError::Solver(format!(
                    "link `{}` has a law this formulation does not know",
                    l.id
                )))
            }
        }
        linear.push(c);
    }
    // Emitters: a one-sided link from the junction to its own elevation.
    let mut emitter_var = vec![None; nodes.len()];
    for (i, n) in nodes.iter().enumerate() {
        if let (Some((k, gamma)), Some(row)) = (n.emitter, junction_row[i]) {
            if k > 0.0 && gamma > 0.0 {
                let var = n_var;
                n_var += 1;
                emitter_var[i] = Some(var);
                incidence.push((row, var, 1.0));
                terms.push(PowerTerm {
                    var,
                    k: k.powf(-1.0 / gamma),
                    p: 1.0 / gamma + 1.0,
                });
                one_sided.push(var);
                linear.push(n.elevation / h_base);
            }
        }
    }
    let n_flow = n_var;
    // A fixed-head-only island with all links shut has no columns.
    // Do not pass a zero-dimensional KKT matrix to the factorization.
    if n_flow == 0 {
        return Err(WaterFlowError::Solver(
            "the content model needs an open link or an emitter".into(),
        ));
    }
    let n_total = n_flow + terms.len();
    // Each epigraph carries unit cost: with κ = (K Q^(p-1) / (p H))^(1/p),
    // the term is τ ≥ |κ q̂|^p, so every cone sees an O(1) slack whatever the
    // pipe's resistance.
    linear.resize(n_total, 1.0);
    let kappa: Vec<f64> = terms
        .iter()
        .map(|t| (t.k * q_base.powf(t.p - 1.0) / (t.p * h_base)).powf(1.0 / t.p))
        .collect();

    // Rows: balance (zero cone), one-sided flows (nonnegative), power cones.
    let mut rows = Vec::new();
    let mut cols = Vec::new();
    let mut vals = Vec::new();
    let mut b = vec![0.0; n_junction];
    for (i, n) in nodes.iter().enumerate() {
        if let Some(row) = junction_row[i] {
            b[row] = n.demand / q_base;
        }
    }
    // −(A q̂)_i = d_i / Q: inflow minus outflow equals demand.
    for &(row, var, sign) in &incidence {
        rows.push(row);
        cols.push(var);
        vals.push(-sign);
    }
    let mut cones: Vec<SupportedConeT<f64>> = vec![ZeroConeT(n_junction)];
    let mut next_row = n_junction;
    if !one_sided.is_empty() {
        for &var in &one_sided {
            rows.push(next_row);
            cols.push(var);
            vals.push(-1.0);
            b.push(0.0);
            next_row += 1;
        }
        cones.push(NonnegativeConeT(one_sided.len()));
    }
    for (j, term) in terms.iter().enumerate() {
        // s = (τ, 1, κ q̂) = b − A x.
        rows.push(next_row);
        cols.push(n_flow + j);
        vals.push(-1.0);
        rows.push(next_row + 2);
        cols.push(term.var);
        vals.push(-kappa[j]);
        b.extend([0.0, 1.0, 0.0]);
        next_row += 3;
        cones.push(PowerConeT(1.0 / term.p));
    }
    let a = CscMatrix::new_from_triplets(next_row, n_total, rows, cols, vals);
    let p = CscMatrix::zeros((n_total, n_total));

    // Clarabel can stall short of a tight tolerance on a badly scaled
    // network; the Newton polish and the independent check below judge the
    // answer, so retry looser (to 1e-6) before giving up.
    let mut tolerance = options.tolerance;
    // A stall even at the loosest tolerance still hands its point to the
    // Newton polish, the global gradient algorithm, which converges
    // quadratically from close by: the state is accepted only if the polish
    // converges and the independent check passes.
    let mut stalled_point = None;
    let solver = loop {
        let settings: DefaultSettings<f64> = DefaultSettings {
            verbose: false,
            tol_gap_abs: tolerance,
            tol_gap_rel: tolerance,
            tol_feas: tolerance,
            max_iter: options.max_iter,
            ..DefaultSettings::default()
        };
        let mut solver = DefaultSolver::new(&p, &linear, &a, &b, &cones, settings)
            .map_err(|e| WaterFlowError::Solver(format!("Clarabel setup failed: {e:?}")))?;
        solver.solve();
        let status = solver.solution.status;
        if matches!(status, SolverStatus::Solved | SolverStatus::AlmostSolved) {
            break solver;
        }
        let stalled = matches!(
            status,
            SolverStatus::InsufficientProgress | SolverStatus::MaxIterations
        );
        if stalled && tolerance >= RETRY_LIMIT {
            stalled_point = Some(status);
            break solver;
        }
        if !stalled {
            return Err(WaterFlowError::Solver(format!(
                "Clarabel ended with status {status:?}"
            )));
        }
        tolerance = (tolerance * 100.0).min(RETRY_LIMIT);
    };
    let x = &solver.solution.x;
    let z = &solver.solution.z;

    let flows: Vec<f64> = link_var
        .iter()
        .map(|v| v.map_or(0.0, |v| x[v] * q_base))
        .collect();
    let emitter_flows: Vec<f64> = emitter_var
        .iter()
        .map(|v| v.map_or(0.0, |v| x[v] * q_base))
        .collect();
    let heads: Vec<f64> = nodes
        .iter()
        .enumerate()
        .map(|(i, n)| match (n.fixed_head, junction_row[i]) {
            (Some(h), _) => h,
            (None, Some(row)) => z[row] * h_base,
            (None, None) => unreachable!("every node is fixed or a junction"),
        })
        .collect();
    // Polish to machine precision with the conic active set; keep the conic
    // point if the active set does not hold.
    let (flows, heads, emitter_flows, newton_iterations) =
        match crate::newton::polish(snapshot, &flows, &heads, &emitter_flows, q_base) {
            Some(p) => (p.flows, p.heads, p.emitter_flows, Some(p.iterations)),
            None => (flows, heads, emitter_flows, None),
        };
    let residuals = check_solution(snapshot, &flows, &heads, &emitter_flows);
    if let Some(status) = stalled_point {
        let converged = newton_iterations.is_some()
            && residuals.max_head_residual < STALL_HEAD_TOL
            && residuals.max_balance_residual < STALL_BALANCE_TOL * q_base.max(1.0);
        if !converged {
            return Err(WaterFlowError::Solver(format!(
                "Clarabel ended with status {status:?}, and the Newton polish did not finish from its point"
            )));
        }
    }
    Ok(WaterFlowSolution {
        flows,
        heads,
        emitter_flows,
        content: solver.solution.obj_val * h_base * q_base,
        iterations: solver.solution.iterations,
        newton_iterations,
        residuals,
    })
}
