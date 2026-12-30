# Sensitivity analysis

<a id="the-sensitivity-interface"></a>

A sensitivity is the **local change in one quantity per unit change in
another** at a solved operating point. A branch response of −0.30 MW/MW
means that adding 1 MW at the specified bus would reduce the branch’s
signed flow by about 0.30 MW under the local model. If flow already goes
against the branch's reference direction, the magnitude can increase.

| Response to active demand | Units | Interpretation |
| --- | --- | --- |
| Generator dispatch | MW/MW | Additional active output at one generator |
| Branch flow | MW/MW | Signed change at a specified terminal |
| Nodal price | Cost units per MWh per MW | Change in the price at one bus as demand changes at another or the same bus |

Check that the initial result, demand edits, equipment ratings and
settings match. A binding limit can change, a cost curve can have a
corner and tied bids can admit several dispatches. A balanced set of
response coefficients alone cannot establish a unique response.
[Recalculate](browser-example.md#check-the-result) after committing an
edit. The [engine API](engine-api.md#solves-and-studies) specifies when
the DC demand response is available and how to check its step bounds.

## Implicit differentiation

Write the system of power-flow or optimality equations as $F(z,p)=0$.
Let $z$ collect the unknowns and $p$ the parameters. At a differentiable
solution with nonsingular Jacobian $K=F_z$, the implicit function theorem
gives

$$ K \frac{\partial z}{\partial p} = -F_p. $$

A solver can apply the inverse through a linear solve. There is no need
to form a dense inverse to compute a particular response.

## Operand / Parameter vocabulary

This vocabulary and the shared driver below serve the balanced DC/AC/conic
formulations. The experimental native MC OPF API is described
[separately below](#native-multiconductor-opf).

An **operand** is the output being measured. A **parameter** is the
input being varied. Specify active or reactive power, the branch
terminal or the voltage representation when relevant.

- `Operand` includes `Price`, `Dispatch`, `Flow { power, end }` and `Voltage(kind)`.
- `Parameter` includes `Demand`, `Cost`, `LineLimit`, `SeriesAdmittance`,
  `ShuntAdmittance`, `VoltageBound`, `GenBound`, `Transformer`, `Switching`
  and `ConstraintLimit`.

`ConstraintLimit` (DC OPF) shifts both limits of a request's linear constraint
by the same amount, or the fixed value of an equality, in MW. Its columns are
keyed `ElementId::Constraint(i)` by the constraint's position in the request.
The DC KKT carries a multiplier for each stated limit of each linear constraint,
so every other DC cell differentiates the constrained program as well.

Each formulation maps a request to its own KKT rows or reports the combination as
unsupported.

## The object-safe `Differentiable` trait

The trait supplies $K$, the parameter columns $F_p$, an operand
selector and formulation-specific regularization. It is object safe
(`&dyn Differentiable`), so a single driver can work with the DC
Karush–Kuhn–Tucker (KKT) system, the AC Newton system (`AcNewton`)
and the conic KKT system (`ConicKkt`).

## Forward and adjoint

Let $S$ map changes in $z$ to the reported operand, including its sign.
For the implicit contribution to the derivative, either calculation
gives $-S K^{-1}F_p$.

| Mode | Linear solve | Reported contribution |
| --- | --- | --- |
| Forward | $K X = F_p$ | $-S X$ |
| Adjoint | $K^\top Y = S^\top$ | $-Y^\top F_p$ |

The driver incorporates the leading minus sign when reporting the
result. Forward mode needs one right-hand side per parameter. Adjoint
mode needs one per operand. `Mode::Auto` chooses the smaller count and
uses forward mode for a tie.

## Per-cell parity classes

Finite differences check the analytic columns for each combination of operand and parameter.

- **Clean** cells use active power and have relative error $< 10^{-3}$.
- **Jabr-coupled (soft)** cells use squared voltage or reactive power.
  Degenerate cone directions require a looser tolerance.
- The **norm floor** excludes columns whose derivatives lie below the
  regularization floor.

See [Validation](validation.md) for how these classes are checked, and
[Methodology](validation.md#methodology) for how the figures are produced.

## Balanced AC OPF

Enable both `acopf` and `sensitivity` for native use. The browser's separate
AC OPF worker includes the same derivative implementation. Its parameters are
active/reactive bus demand, branch ratings and active/reactive generator
bounds. Outputs include active/reactive prices, generation, branch flows at
either end, voltage magnitudes and voltage angles. Feasibility problems do not
have generation-cost prices.

The calculation uses the accepted local solution and its multipliers, with the
active constraints held unchanged. It checks stationarity, constraint activity
and the unmodified KKT matrix before returning a derivative. A weakly active
bound, dependent constraints or a nonunique solution can make a requested
matrix unavailable. The error is part of the result contract; retrying the same
request is not evidence of a valid derivative. This calculation does not prove
a global AC optimum or predict changes across an active-constraint transition.

Finite-difference checks cover the offered parameter/output combinations, and
a lossless example checks price signs against DC OPF. See the
[measurements and browser checks](https://github.com/eigenergy/tellegen/tree/main/validation/evidence/acopf-cleanup).

## Native multiconductor OPF

The opt-in native `mc-opf` feature exposes `McOpfResult::sensitivities()` and
`McOpfSession::sensitivities()`. Solve with `McOpfOptions.collect_duals = true`
first. Construction checks the complete saved-report invariants, recompiles the
declared problem, and builds one sparse factorization from its verified primal
and original-scale multipliers. It does not rerun optimization. The returned
`McOpfSensitivities` borrows the accepted result and reuses its factorization for
subsequent queries. The feature enables the existing optional faer dependency;
no additional dependency versions or shipping adapters are enabled.

For a complete runnable example covering edits, warm starts, report persistence,
unavailable derivatives and both query directions, see the
[public native workflow](formulations.md#public-native-workflow).
It uses `McOpfParameter::new(owner, component, axis, kind)` with canonical
equipment identity and a zero-based coil/port axis. `parameter.unit()` describes
the parameter kind's unit; query qualification still checks existence, active
constraints and differentiability. For its objective-only query, a forward
direction of 1 W and an adjoint objective weight of 1 yield the same numeric
local marginal cost in (currency/hour)/W. Forward values generally retain
output units per unit path change, while adjoints divide the weighted output
unit by each parameter's physical unit.

```rust,ignore
use tellegen::{McOpfParameterDirection, McOpfSensitivityOutput};

// `result` is an accepted MC OPF result with dual collection enabled.
let local = result.sensitivities()?;
// Select an explicit identity from local.parameters(), for example load coil P.
let direction = McOpfParameterDirection {
    parameter: selected_load_p,
    delta: 1.0, // one watt per unit change in the path parameter alpha
};
let derivatives = local.forward(
    &[direction],
    &[McOpfSensitivityOutput::Objective],
)?;
```

`forward` accepts a combined direction in physical parameter units and returns
`d(output)/d(alpha)` for each selected output. Repeated parameter entries add.
`adjoint` accepts `McOpfOutputWeight` entries defining one weighted scalar output
and returns its gradient with respect to selected `McOpfParameter` identities.
Each query uses one backsolve, apart from any numerical refinement; many
parameter or output contractions reuse that solve. Callers own the units of a
weighted scalar that combines different physical quantities. Returned entries
carry output or parameter units explicitly and retain request order.

Parameters use the same mappings as
[local marginal values](formulations.md#dual-diagnostics-and-local-marginal-values):
nominal load coil P/Q for constant-power/current/impedance, ZIP and exponential
laws, selected generator P/Q bounds, inverter availability and capabilities, effective branch
current/apparent-power ratings, transformer port ratings and physical continuous
tap bounds, prepared voltage limits, and inverter control-profile settings. Inactive supported
limits have zero derivatives on the fixed active set. Unknown, unsupported or
coincident-bound parameters produce an error even if their requested weight is
zero; they are never silently treated as inactive limits. Shared linecodes and
scalar bus bounds can affect several effective parameters.

For voltage-dependent loads, P/Q directions vary the canonical nominal coil
powers while holding the voltage-law coefficients, exponents and nominal voltage
fixed. The parameter column includes the exact mixed state–parameter derivative
in stationarity. Canonical metadata preserves terms removed at zero nominal
powers and follows scalar/per-coil defaults and coil incidence. Current-law
rows differentiate `conj(S)*U/abs(U)^2`; power-law rows differentiate the voltage
factor directly, using the log-voltage variable when the compiler introduced it.
This supports zero-P/Q transitions without changing the physical formulation.
At zero voltage, unsupported neighboring positive-voltage profiles are refused;
pure impedance current laws retain their finite derivative. Derivatives with
respect to ZIP fractions, exponents or nominal voltage are not exposed.

Inverter directions use canonical per-coil P/Q bounds and apparent-power ratings,
and terminal current ratings (coil current for three-leg delta). Availability
follows the retained-session edit: one allocated `p_max` entry changes and the
sum becomes `p_avail`. It requires a positive selected allocation and a coherent
observed total. The mappings include all affected volt-var/volt-watt references,
including cross-coil PAvailable targets and averaged voltage monitors. Exact
control-reference partials enter both feasibility and stationarity through the
compiler's existing magnitude lifts. This does not perturb curve coefficients or
introduce numerical finite differences. Two-wire current-rating ties, absent or
nonfinite ratings and zero nameplates do not provide independent partials. See
the linked marginal-value documentation for complete field and axis semantics.

`ControlProfile` directions vary a shared profile's volt-var/volt-watt voltage
breakpoints, output fractions, or signed power factor. They accumulate across
all assigned inverters and coils, including averaged voltage monitors. Exact
mixed derivatives include both the interval slopes and the breakpoint-dependent
softplus smoothing width. No runtime finite differences are used. Breakpoints
use volts; fractions and power factor use ratio units. Unity power factor has
no finite two-sided derivative, and unused profiles are unsupported. For the
bounded PF row `a*P + pf*Q`, the parameter partial is `(-pf/a)*P + Q`,
including both mixed state derivatives; no division by `pf` is needed. Control
families, references, assignments and aggregation stay fixed.

Transformer rating parameters address effective selected result ports in A/VA,
holding electrical coefficients fixed. A shared winding nameplate may require
several port directions and can also change impedance bases; arbitrary canonical
nameplate edits are not represented by a single port parameter. Tap-bound inputs
use physical ratio units, including the bound-side reversal and negative chain
rule of Type A and Type B regulators. The physical formulation and nominal tap stay fixed.

Outputs include operating cost, earth-referenced terminal voltage real/imaginary
parts, magnitude and local angle, device coil or terminal P/Q and rectangular
current, and branch-end P/Q and rectangular current. Units are currency/hour,
V, radians, W, var and A. Device selectors include kind and identity, preventing
load/generator name collisions. Coil indices and terminal labels are distinct;
neutral returns and delta terminal powers use the complete physical incidence.
Branch currents leave the bus toward the branch and include the selected end's
shunt. Device signs follow the physical result ledgers. Gradients differentiate
physical measurements rather than assuming auxiliary power columns are exact.
Voltage magnitude and angle at zero are unavailable; angle derivatives describe
a local continuous angle, not the discontinuity of a wrapped display value.

`Transformer` outputs use `McOpfTransformerAxis`: a coil index, a bus/terminal
identity, or a named rating port. Coil and terminal currents enter the transformer;
terminal outputs sum bare winding incidence, including delta and neutral returns.
Separate core/grounding shunt ledgers are excluded from these winding-terminal
outputs. Named ports reproduce the result's rating measurements, including
exciting-current and through-power conventions; they are not extra KCL injections.
P/Q and rectangular-current outputs use W/var/A and differentiate the physical
voltage-current products. `TransformerTap` returns the optimized physical ratio,
with the appropriate direct or inverse derivative. Fixed taps have no such output.
Unknown components, terminals, coils or port names are rejected.

Raw multiplier outputs, network-admittance parameters, fixed/discrete tap
setpoints and control-mode switching are not part of this interface.

For active constraints $c(x,\theta)=0$, let $L=f+\lambda^\top c$
and let $J_c$ be the constraint Jacobian with respect to $x$. The first
row below expresses stationarity. The second enforces the active
constraints.

$$
F(x,\lambda,\theta)=
\begin{bmatrix}
\nabla_x f + J_c^\top\lambda \cr
c
\end{bmatrix}
=0.
$$

Differentiating in $z=(x,\lambda)$ gives the KKT matrix

$$
K=
\begin{bmatrix}
\nabla_{xx}^2 L & J_c^\top \cr
J_c & 0
\end{bmatrix}.
$$

For a parameter direction $\theta^{\prime}$, solve
$K z^{\prime}=-F_\theta \theta^{\prime}$.
For a scalar output $h$, solve $K^\top a=\nabla_z h$ and contract
$-a^\top F_\theta$.

POUNCE supplies exact sparse Jacobians and the Lagrangian Hessian, using
only active-row multipliers and the original objective scale. A normalized
rating row $g=G(x)/\theta^2$ contributes $-2g/\theta$ in the constraint
derivative and $-2\lambda \nabla g/\theta$ in the stationarity derivative.
Both branch ends are included. No supported output has an additional
explicit parameter term.

The symmetric KKT matrix is equilibrated and factored with sparse LU, without
diagonal regularization or a pseudoinverse. Before exposing a view, construction
solves every coordinate right-hand side, streaming the computed inverse `X`
through linear workspace. For the equilibrated matrix `B`, it requires
`||I-BX||_1 < 0.5` and the bound
`||B||_1 ||X||_1 / (1-||I-BX||_1) <= 1e12`, with a floating-point accumulation
allowance. This checks all directions, including null directions orthogonal to
dense probe vectors. Construction costs one sparse backsolve per KKT column;
no dense inverse is retained, and queries reuse the qualified factorization.
Each query also checks its componentwise residual against the original
unregularized matrix and can perform two refinement steps.

`view.diagnostics()` returns the active rank qualification, variable/active-row
counts, KKT dimension and assembled nonzeros. `forward_with_diagnostics` and
`adjoint_with_diagnostics` return the same derivatives as the ordinary methods,
plus the query's residual infinity norm, componentwise backward error,
refinement count and maximum residual/tolerance ratio. That ratio must be at
most one, with tolerance `1e-10 + 1e-8*(|rhs| + |K|*|x|)` per row. These statistics
describe the assembled matrix and backsolve, not factor memory or forward error.

The inverse check is
a numerical safeguard, not an interval-arithmetic or second-order sufficiency
certificate. Every returned derivative is conditional on the same
regular stationary branch and active set; it does not certify global optimality
or predict behavior across active-set transitions.

`McOpfSensitivityError` distinguishes missing duals, stale results, inconsistent
reports, unreliable duals, unsupported parameters/outputs, malformed requests,
derivative-evaluation failure, singular/unstable KKT systems and failed linear
solves. The existing conservative dual eligibility checks still apply, including
zero-limit reductions, weak activity and incomplete or deficient sparse rank
qualification. The rank audit budgets sparse fill and work instead of imposing
the legacy 256-row cutoff; its outcome and usage are retained in the dual report.
It normalizes rows and applies twice-reorthogonalized sparse QR, preferring the
sparsest residual row whose norm is at least half the largest remaining norm
and exceeds the `1e-9` pivot tolerance. The global largest norm controls
termination. This reduces fill on feeders without dropping small coefficients,
forming normal equations or relaxing the tolerance. The limits remain two
million live coefficients and 100 million work units; candidate visits also
count as work. A completed audit is a numerical rank test, not a singular-value
or conditioning certificate. Near the tolerance boundary, pivot order can affect
the reported numerical rank. Larger or denser feeders can still exhaust a budget
and return no rank; physical feasibility does not override that refusal.
Eligibility and factorization errors carry the available `active_rank`; a
failed backsolve carries its last finite `linear_solve` diagnostics when available.
Sensitivities additionally refuse
ambiguous narrow inequalities and loss of stationarity when inactive multipliers
are removed. Physical acceptance alone does not establish this eligibility.

The session entry point requires `current_result()`: edits, changed options and
failed or cancelled attempts invalidate access. Rust borrowing prevents edits
while a sensitivity view is in use. An explicitly selected or cloned historical
result remains an independent snapshot of its original instance. Portable
version 9, 10 and 11 results can rebuild a view after import. Version 2–8 dual reports
are verified with their original mappings and rank audit (dense for versions
2–6, largest-residual sparse pivots for 7–8) before upgrading to current mappings
and sparsity-aware qualification. Versions 1–7 with assigned PF
controls are rejected because their constraint scaling differs; rerun multiconductor OPF to regenerate them. Factorizations and views are
native in-memory objects and are not serialized. Neither queries nor failures
change the session's accepted result, warm start or revision.
