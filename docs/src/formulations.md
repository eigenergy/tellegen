# Formulations

Use the same network, operating point and conventions when comparing
two calculations. A PowerIO problem instance can specify its objective
and constraints. Read economic quantities only when that objective gives
them an economic meaning.

| Calculation | Model and assumptions |
| --- | --- |
| Balanced DC | [Power flow and OPF](#dc-power-flow-and-dc-opf-bθ), [islands](#islands) and [branch conventions](#dc-compatibility) |
| Balanced AC | [Polar power flow](#ac-power-flow-polar), [AC OPF](#ac-optimal-power-flow) and [SOCWR relaxation](#conic-socwr-jabr) |
| Unbalanced AC | [IVR OPF](#experimental-native-multiconductor-ivr-opf) and [result conventions](#multiconductor-opf-result-conventions) |
| Operating decisions | [Load service](#diagnose-unserved-load) and [transmission switching](#optimal-transmission-switching) |

See [sensitivity analysis](sensitivity-interface.md) for local responses
and [validation](validation.md) for comparison against reference solutions.
For a first calculation in the app, see [choose a calculation](calculations.md).

## Branch flow results

Join `flows` to the network used for the solve by `branch`. It is a one-based
row number in that network. Count out-of-service rows. If line 2 of three
parallel lines is open, look for branches 1 and 3 in the result. A source
`uid`, when present, distinguishes circuits with the same endpoints. Row
numbers can change when you reorder equipment or change the network.

A result row reports the power entering a modeled branch at each terminal.
`pf` and `pt` are active power in MW. `qf` and `qt` are reactive power in MVAr.
For example, 50 MW at the from end and −49 MW at the to end give 1 MW of loss.
DC results carry only `pf`. Use `loading_info` to check the rating separately.

An energized line can carry zero power. An absent row gives no measurement.
Check equipment status and island diagnostics before interpreting a gap.
Open lines, branches on de-energized islands, branches connected to a
bus declared isolated and self-loops folded into bus shunts have no
separate AC power flow row. If the topology and diagnostics cannot
explain a missing row, leave that reading and any affected totals
unavailable. Do not fill the gap with zero.

Each in-service three-winding transformer adds three rows after the source
branches, in winding order. An open winding keeps its position. Removing
an unsupplied island during a solve also leaves the surviving branch and
star bus numbers intact. Older results could renumber windings after either
operation. Check the transformer and winding before reusing a saved selector.

Portable PowerIO solutions store branch powers in source table order and
winding powers on the transformer. A missing power reads as `NaN` in the
typed solution. DC exports give the lossless opposite-end power as `−pf`.

## DC power flow and DC OPF (B–θ)

Select an explicit branch convention to match
PowerModels DCP/PGLib DC or MATPOWER/PowerModels DCMP. See the
[optimality compatibility matrix](formulations.md#dc-compatibility).
Phase-shifting variants include an affine branch flow and nodal injection term
in addition to the angle-dependent matrix below.

The linearized power flow couples bus angles $\theta$ to injections through the
susceptance-weighted graph Laplacian

$$ B = A^\top\operatorname{diag}(b)A, \qquad B\theta = p, $$

where $A$ is the branch-by-bus incidence matrix. The weights in $b$ are
the negatives of the public branch susceptances. They are positive for
inductive lines. Here $p$ is the vector of
net active injections in the model’s units and $\theta$ contains bus angles
in radians. Set a reference angle in each island. The default DC OPF
minimizes generation cost subject to power balance and the chosen
network and generator limits. Clarabel solves the resulting convex
quadratic program.
`solve_module_json` is the portable entry. Rust callers that already own a
`DcOpfInstance` can use `solve_instance`.

MATPOWER model 2 quadratic generator costs are read directly. Convex model 1
piecewise linear costs use one epigraph variable and one inequality per segment,
so dispatch, objective values, prices, and supported implicit derivatives refer
to the declared curve. Malformed and nonconvex model 1 rows are rejected before
the program is assembled. At a breakpoint or an active set change, the marginal
value or its derivative need not be unique; the sensitivity API reports the
local KKT linearization and numerical checks identify stencils that cross a
different active set.

### Linear constraints

A DC OPF request may add linear constraints over branch flows, bus net
injections, and generator outputs. This is the usual way to state an interface
or transfer limit: a bound on a weighted sum of flows across a cut of the
network.

```json
{
  "formulation": "dcopf",
  "constraints": [
    {
      "id": "north-south",
      "terms": [
        { "kind": "branch_flow", "element": 3, "coefficient": 1.0 },
        { "kind": "branch_flow", "element": "branches:7", "coefficient": 1.0 }
      ],
      "upper": 400.0
    }
  ]
}
```

Each constraint states $l \le \sum_t c_t q_t \le u$ in MW. Either limit may be
omitted, but at least one is required. Equal limits state an equality.
Each term’s `kind` selects its quantity $q_t$.

| `kind`          | quantity                                              | `element`                       |
| --------------- | ----------------------------------------------------- | ------------------------------- |
| `branch_flow`   | from-end active flow, positive from `from` to `to`    | 1-based branch position or uid  |
| `bus_injection` | net injection: generation minus demand and shunt withdrawal | bus id or uid             |
| `generator`     | active output                                         | 1-based generator position or uid |

Terms naming the same quantity add. An element that is unknown, out of
service, on a de-energized island, or synthesized while lowering a
three-winding transformer is refused by name. A bus injection enters the program as the flow leaving the bus on its
branches, which equals the net injection by power balance. The constraint rows
therefore never depend on demand, and the reported LMP stays the marginal cost
of demand at each bus.

The `constraints` block reports `value`, `lower`, `upper`, `binding`
and `shadow_price` in request order. An inequality binds when its value
reaches a limit within tolerance. A binding limit can have zero shadow
price. The signed price
$\mu = -\partial(\text{objective})/\partial(\text{limit})$
has the LMP's units. It is nonnegative at an upper bound, nonpositive
at a lower bound and zero in the interior. An equality always binds
and its multiplier can have either sign.

For a reference bus $r$ in the same island, the price at bus $i$ is

$$ \lambda_i = \lambda_r - \sum_\ell \mu_\ell s_{\ell i}, $$

where $s_{\ell i}$ is the change in constraint $\ell$'s value per MW injected at
bus $i$ and withdrawn at $r$, and the sum also runs over binding line limits.
The shadow price is omitted, like the LMP, when the declared objective is a
feasibility objective.

Linear constraints are a DC OPF feature; DC power flow, AC power flow, and
SOCWR refuse a request that carries them. The DC KKT system carries a
multiplier for each stated limit, so sensitivity cells differentiate the
constrained program. The `ConstraintLimit` parameter differentiates with
respect to a constraint's limits, shifting both by the same MW. Its columns are
keyed by the constraint's position in the request. A Rust `Study` carries
constraints through every commit with `Study::set_constraints`. Previews,
planning, and objective gradients see them. While it has any, it refuses to save
the problem instance or its solution, since the PowerIO problem instance has no
place for them.

On the command line, the default command takes the request as its argument,
`tellegen capabilities` lists the accepted term kinds under each formulation's
`constraints`, and `tellegen describe` includes the `solve_request` and
`solve_result` schemas:

```sh
tellegen '{"constraints":[{"id":"north-south","upper":400,"terms":[{"kind":"branch_flow","element":3,"coefficient":1}]}]}' < case.pio.json
```

### Limits at scale

The program has no row for a limit it does not enforce, and no shedding
variable for a bus that cannot shed. For a standard DC OPF request, this removes a column and two rows per bus
where demand is fixed. These fixed pairs have no interior. Removing them
allowed the interior-point method to converge on PGLib's 78,484-bus case.

A DC OPF request may also choose which limits the program carries:

```json
{ "formulation": "dcopf",
  "limits": { "angle_difference": false, "thermal": "rated", "lazy": {} } }
```

- `angle_difference: false` drops the angle-difference rows, two per branch.
- `thermal` keeps `all` declared thermal limits (the default), only the `rated`
  ones (an unrated branch's synthesized limit is dropped), or the limits of a
  list of `branches`.
- `lazy` starts DC OPF without thermal limits. After each round it adds
  enforceable limits whose flow reached or exceeded the rating or the
  `near_binding` fraction (default 0.98). It reruns DC OPF until all omitted
  limits are strictly slack or it reaches `max_rounds` (default 20). If the
  optimum of this smaller program satisfies every omitted limit, it is also
  optimal for the full problem.

With `limits`, the response's `limit_rounds` records the limits enforced in
each round, which ones were violated or added, the program size, and the
interior-point iteration count. Keep the angle-difference rows with `lazy` when
every generator cost is linear. Without them, the first round bounds no angle
or flow, which can stall the interior point method on a degenerate linear
program. The `dcopf-scale-bench` binary in `crates/benchmarks` measures each
option on PGLib's `case78484` and on a synthetic 100k-bus mesh.

Limit options combine with linear constraints and with several islands: every
round carries the request's constraint rows and one reference row per island.
Sensitivity cells differentiate the program the last round solved, in which a
limit left out holds a zero multiplier. With `lazy` that is the full program's
derivative: the last round leaves out only limits with slack, which the full
program would also hold at a zero multiplier, and a limit the flows meet exactly
joins another round rather than being left out at its bound. With `thermal`
set to `rated` or a list of `branches`, or with `angle_difference: false`, it
is the derivative of the reduced program the request asked for: a dropped limit
stays dropped when the parameters move, even if the flows would then cross it.

Branch angle-difference bounds are enforced in radians, as PowerIO prepares
them. MATPOWER's unconstrained `-360`/`360` spelling and an unset `0`/`0` pair
take PowerIO's PowerModels pad, ±1.0472 rad (PowerModels' own constant for 60
degrees, 2.4e-6 rad wider than π/3). When a branch has no thermal rating,
PowerIO synthesizes its fallback rating over that padded window and the
terminal voltage bands. Explicit tighter source bounds are preserved.

## Islands

A network may hold several islands: sets of buses joined by in-service
branches and three-winding transformers but not by each other. Each
supplied island has its own power balance. The DC programs fix
the angle at every reference bus. With nothing to trade across islands, each
island clears at its own price.

Two kinds of island need a decision first, and the response's `diagnostics`
block reports each one:

- `island_deenergized`: an island with no in-service generator cannot serve its
  load, so the calculation excludes that island. Its buses carry no results. The
  diagnostic reports the unserved load in MW.
- `island_reference_designated`: in the DC calculations, the OPFs and load
  service, a supplied island that states no reference bus gets one at the bus
  of its largest generator by `pmax`, the rule PowerIO applies to a network
  with no reference at all.

The AC power flow solves the reference buses the case states and designates
none. Every supplied island needs at least one in-service reference bus and at
least one bus that is not a reference. In a balanced network, a reference bus
is in service when an in-service generator sits on it. A reference bus without
one is solved as a load bus, as MATPOWER does, if its island has another
reference. Otherwise the solve stops with error code `island_reference`, and
the message names each failing island and its out-of-service reference buses.
The common cause is a reference whose generator is out of service.

An island may have several reference buses. Each one holds its stated voltage
magnitude and angle and absorbs the power mismatch at its own bus, as in
MATPOWER's `newtonpf`. In a typed AC power flow instance, the references are its
`Reference` specifications. Such a reference can represent an external source:
it keeps its voltage and angle even without a generator there, and adds no
generator row to `dispatch`.

## AC power flow (polar)

The nodal power balance in polar coordinates,

$$ S_i = V_i \sum_j \overline{Y_{ij}} \overline{V_j}, $$

is solved by Newton–Raphson on the reduced system
$\partial(P, Q)/\partial(\theta, V_m)$. Buses are typed slack / PV / PQ (PV and
slack buses hold the generator voltage setpoint, and at PQ buses both angle and
magnitude are unknown). Newton’s method takes damped steps with a backtracking
line search and returns the first converged operating point.
Each island's slack holds its stated reference angle (zero at a designated
reference), and every other angle in the island is measured on it. Select `acpf`
in `solve_module_json`.

A typed reference can balance a bus without a local generator when
another in-service generator supplies its island. PowerIO excludes islands
without any in-service generator. A reference on an excluded island cannot
supply its load. For network-derived controls, PowerIO requires all online
generators at a controlled bus to agree on the voltage setpoint, including
units with regulation disabled.

The default `"start": "flat"` uses the setpoint magnitudes and each island's
reference angle. With `"start": "case"`, Newton uses each bus's stored
magnitude and its angle relative to the island's reference bus.
Star buses of three-winding transformers start from the transformer's
stored star voltage, and a typed AC power flow instance's initial point
overrides the stored values. A bus whose stored magnitude is not positive
starts at its setpoint. A stored point that satisfies the initial equations
and reactive limits needs zero Newton steps.

### AC power flow controls

Set `ac_options` on one `acpf` request to change convergence, fallback or
reactive limits. Other formulations reject these options. This request tries
only the stored start and holds PV voltages even when reactive output exceeds
the generator limits.

```json
{
  "formulation": "acpf",
  "start": "case",
  "ac_options": {
    "fallback_to_flat": false,
    "restarts": 0,
    "tolerance": 1e-10,
    "max_iterations": 25,
    "enforce_q_limits": false
  }
}
```

| Field in `ac_options` | Default | Effect |
| --- | --- | --- |
| `tolerance` | `1e-8` | Largest absolute active or reactive mismatch must be strictly below this positive value in pu. |
| `max_iterations` | `50` | Maximum Newton steps in each round of each start. Must be at least one. |
| `fallback_to_flat` | `true` | Try the flat start if the stored case start fails. |
| `restarts` | `4` | Maximum deterministic perturbations of the flat point after earlier starts fail. Zero disables perturbations independently of the flat fallback. |
| `enforce_q_limits` | `true` | Switch a PV bus to PQ at its aggregate generator reactive limit, releasing its voltage magnitude. The slack keeps regulating. |
| `q_limit_tolerance` | `1e-6` | Allow violations up to this nonnegative amount in pu before switching a PV bus. |
| `max_q_rounds` | `12` | Maximum rounds per start, including the initial solve. Must be at least one. A pending switch at the cap fails the start. |

Tolerances must be finite. Counts are integers. The maximum work budget
`(restarts + 2) × max_q_rounds × max_iterations` must fit in an unsigned
32-bit integer, including room for the case and flat starts.

In Rust, `solve_ac_pf_instance` uses the defaults. Pass a
`ControlledRequest` to `solve_ac_pf_with_settings` to customize a solve.

```rust,ignore
use tellegen::{AcPfOptions, ControlledRequest, Problem, SolveRequest, solve_ac_pf_with_settings};

let mut request = ControlledRequest::from(SolveRequest {
    formulation: Problem::AcPf,
    ..Default::default()
});
let mut options = AcPfOptions::default();
options.tolerance = 1e-10;
options.restarts = 0;
request.ac_options = Some(options);
let result = solve_ac_pf_with_settings(&instance, &request)?;
```

`initialization` records the successful start. A result of
`{"requested":"case","used":"flat","attempts":2}` means the stored start
failed and the flat fallback converged. A perturbed success also includes
its one-based `restart` number.

**`iterations.count` sums Newton steps across every reactive limit round
and every start**, including failed starts. A computed Newton direction counts
once even if backtracking rejects it. Line search trials add no steps.
`iterations.residual` is the final mismatch infinity norm in pu. Sensitivities
use the final PV and PQ assignments. If every start fails, the error includes
the number of starts and total Newton steps.

### AC generator dispatch and reactive limits

Read `dispatch` for each online generator's `pg` (MW) and `qg` (MVAr).
Positive values inject power. `gen` is the one-based source row, leaving gaps
for offline units. `bus` is the original bus number. Only solved generators
appear. Older results may omit `dispatch`.

- At each slack, the first online generator covers the active power left
  after the others meet their schedules. Generation equals net injection plus
  load at solved voltage less fixed HVDC injections, within Newton tolerance.
- A typed instance with fixed HVDC injections states net powers including
  the transfers. If either terminal loses supply, the solver removes the
  transfer at both ends and keeps the generator schedules and voltage
  controls. For example, a 41 MW net injection that includes a 9 MW export
  becomes 50 MW when the line disconnects. With HVDC ignored it stays 41 MW.
- Other units keep scheduled P, and units at PQ buses also keep scheduled Q.
  If a typed bus specification overrides a scheduled total, the first online
  generator takes the difference.
- At slack and PV buses, units with voltage control off contribute scheduled
  Q. Regulators share Q at the same fraction of each range above its minimum.
  For example, ranges of 0 to 20 and 10 to 50 MVAr split 40 MVAr into 10
  and 30. A switched bus puts every regulator at the binding endpoint.
- Slack and unenforced or tolerated PV outputs can exceed limits. With zero
  total range, regulators split any residual equally, or all units do if none
  regulate. Infinite endpoints use the magnitude of the target plus the
  absolute finite endpoints for sharing only, capped at the largest finite
  value. Inverted bounds are invalid.

Very wide reactive ranges can require opposing outputs so large that rounding
loses the bus total. In that case each unit starts at the value in its range
closest to zero. Regulators split the remaining MVAr in proportion to how far
each can move toward the required limit. Fixed units stay fixed. The solver
checks the sum of the reported MW and MVAr at each generator bus and returns
an input error if it cannot represent a balanced dispatch.

Set the top-level flag `{"formulation":"acpf","report_q_limits":true}` to get
`q_limits`. Each row gives the `bus`, binding `side` (`lower` or `upper`),
total generation `qg_mvar`, requested `vm_set_pu` and solved `vm_pu`. Only PV
buses still operating as PQ appear, with the final side if they switched again.
The array is empty when none remain switched or enforcement is off. The
default omits it. Rust callers can also use `Study::ac_pf_q_limits()` at
the committed solution.

### Voltage-dependent loads

A ZIP or exponential load (`LoadVoltageModel` in PowerIO) changes with
the voltage at its bus. At each Newton iteration, AC power flow evaluates
the load and its voltage derivative. For bus voltage magnitude $V_m$
and load nominal voltage $V_n$, let $x = V_m/V_n$. Active demand is

$$ P_L(V_m) = P_0 + P_1 x + P_2 x^2 + \sum_k a_k x^{\gamma_k}. $$

The same form applies to $Q_L$. The ZIP coefficients $P_0$, $P_1$ and
$P_2$ give the constant-power, constant-current and constant-impedance
contributions at nominal voltage. In a physical network, active power
coefficients use MW and reactive power coefficients use MVAr. Dividing
by the system MVA base gives the per-unit values used in the Newton
iteration. A normalized network supplies these values directly.
Each exponential term adds
$a_k x^{\gamma_k}$. Exponents of 0, 1 and 2 recover the three ZIP
behaviors. The totals `p` and `q` in the file take precedence. Any
remainder after the current, impedance and exponential terms becomes
constant power, including edits to the total alone.

In the Newton Jacobian $\partial(P_{\mathrm{calc}}+P_L)/\partial(\theta,V_m)$,
the load adds the following derivative to the active power row and
voltage magnitude column of its bus.

$$
\frac{\mathrm{d}P_L}{\mathrm{d}V_m}
= \frac{P_1 + 2 P_2 x + \sum_k \gamma_k a_k x^{\gamma_k-1}}{V_n}.
$$

The reactive power row uses the same derivative with $Q$. A PV or
slack bus holds a specified voltage. If a PV bus reaches a reactive
limit and becomes PQ, its load derivative enters the reduced system.
The slack injection balances the losses and loads at the solved voltages.

The nominal voltage $V_n$ is optional, and every PowerIO reader leaves it out:
the load is then stated at the bus base voltage ($V_n = 1$ pu). A stated
`v_nom` carries no unit, so it is read against the bus base, as kV
(`v_nom / base_kv`) or as per unit (`v_nom`). A reading is plausible in
$[0.5, 2]$ and usual in $[0.8, 1.25]$. The reading taken is the only plausible
one, or the only usual one when both are plausible: a 0.4 kV bus with
`v_nom = 0.4` and a 0.69 kV bus with `v_nom = 0.69` are both 1 pu. A value that
reads usually both ways but differently (a 0.9 kV bus with `v_nom = 1`), or
plausibly but unusually both ways, or neither way, is refused. For an exponent
below one, $x^\gamma$ has an unbounded slope at zero voltage, so below
$x = 10^{-3}$ the term follows its tangent. A load with no constant-power part
and exponents of one or more draws nothing at zero voltage, so $V_m = 0$
satisfies that bus’s power-balance equation at any nominal loading, and past the maximum loadability it is the only
solution. A solution with any voltage-dependent load below $x = 10^{-3}$ is
therefore refused as a collapsed voltage (after the other starts have been
tried).

The AC power-flow result reports `load_voltage_dependent` with the buses of such loads. The AC
sensitivities differentiate the same Newton system, load derivatives included.
Their demand parameter, like a demand edit, is constant-power demand added at
the bus: at a bus with a ZIP or exponential load it does not scale that load's
nominal power. A saved or exported case writes the edit onto a constant-power
load at the bus, adding one if necessary. Running AC power flow on the
exported case reproduces the committed operating point. SOCWR and AC OPF hold every load at constant power and refuse a
network with voltage-dependent loads.

## Diagnose unserved load

Ordinary OPF keeps demand fixed. **Diagnose failure** runs a separate optimization with the same network and physical limits. The solver chooses where to curtail eligible positive load and minimizes total unserved MW. For example, with 90 MW of demand, 80 MW of generation capacity and sufficient line capacity, lossless DC OPF requires 10 MW of curtailment. The report gives requested, served and unserved MW, affected buses, and available island evidence. A numerical failure gives a solver status. An island reported as de-energized includes its bus IDs and known unserved MW. Positive in-service demand on a bus already typed isolated also contributes to requested and unserved MW.

The browser engine and Rust expose two explicit policies. `{"mode":"minimum_unserved"}` asks for the fewest unserved MW. `{"mode":"priced","cost_per_mwh":10000}` adds the specified cost per unserved MWh to the declared generation cost. Prices must use the same currency as the generator costs. The report lists generation and shedding costs separately. Diagnosis runs on a copy of the case.

| Calculation | What the reported MW establish |
| --- | --- |
| DC OPF | A converged convex optimum gives the minimum under DC assumptions. The diagnostic includes its dual lower bound in MW. A point accepted at reduced solver accuracy is labeled feasible. |
| SOCWR | A converged minimum-unserved dual objective gives a numerical lower bound for nonlinear AC when both models use the same thermal limits. The report omits the AC bound when SOCWR enforces a synthesized rating or a stated zero rating. The relaxed operating point may lack consistent AC voltage angles. |
| Nonlinear AC OPF | The solver's point passed independent physical checks. Its unserved MW are achievable for that point. Local convergence supplies no global minimum certificate. |
| Native multiconductor OPF | One fraction per eligible load scales all its coils, preserving phase connections, P/Q relationships and voltage-dependent behavior. Requested and unserved MW use nominal load. The result includes actual coil withdrawals at solved voltages. |

For a fixed-injection power flow, each island's balancing generators can move within their operating limits. The other generators retain their active-power schedules. AC power flow keeps one slack per island. Other voltage-regulating buses, including additional generator-backed references, hold their setpoints until their generators reach an aggregate reactive-power limit. A bus at its reactive ceiling may fall below its voltage setpoint, and a bus at its reactive floor may rise above it. A unit with voltage regulation disabled keeps its scheduled reactive output on a mixed bus. If every unit at the slack has regulation disabled, they can still balance the island within their physical limits. The diagnostic uses the same near-ideal jumper charging treatment as AC power flow. Custom boundary specifications that cannot be translated and unavailable optimizers produce an explicit unsupported result. The nonlinear browser calculation uses the separately enabled AC solver. The experimental multiconductor optimizer is available through the native `mc-opf` feature.

Browser applications call `diagnoseLoadService(moduleJson, formulation, edits, resolvedSettings, acOpfWasmUrl)` to minimize unserved MW under the accepted calculation settings. Applications can use `optimizeLoadService` for DC OPF or SOCWR with a price for unserved energy and `optimizeAcLoadService` for the optional nonlinear AC worker.

Rust callers can use `tellegen::load_service::optimize_json(module, request, policy)` for balanced inputs, or `tellegen::mc_opf::optimize_mc_load_service` for a native multiconductor OPF instance. The balanced request uses the same formulation, edits and applicable constraints as a regular calculation. The numeric `lower_bound_mw` appears only when minimizing unserved demand produces a converged dual bound.

## Conic SOCWR (Jabr)

The Jabr second-order cone relaxation lifts the voltage product to W-space
variables $w_i = |V_i|^2$, $w^r_{ij} = \Re(V_i \overline{V_j})$,
$w^i_{ij} = \Im(V_i \overline{V_j})$, with the rotated cone coupling

$$ (w^r_{ij})^2 + (w^i_{ij})^2 \le w_i w_j. $$

Clarabel solves the convex SOCWR relaxation with second-order cones. Its dual objective gives a numerical lower bound on AC OPF with matching physical limits. Both models enforce selected zero ratings as zero flow. SOCWR can also enforce a synthesized limit on unrated equipment. It uses the same exact quadratic and convex piecewise
linear generator cost representation as DC OPF. Select `socwr` in
`solve_module_json`.

These formulations compile to native Rust and WebAssembly.

## Experimental native multiconductor IVR OPF

The opt-in `mc-opf` feature solves unbalanced AC OPF in current–voltage
rectangular (IVR) coordinates, with explicit terminals and neutrals. It has
separate native entry points over `McAcOpfInstance`; see the
[solver decision](formulations.md#experimental-native-multiconductor-ivr-opf)
for build commands and API availability.

PowerIO owns canonical electrical semantics, source mappings, units, selected
bounds and solver-independent IVR preparation. Tellegen compiles that prepared
data into expressions, invokes POUNCE, and independently validates the physical
result. BMOPFTools is an external reference for tests, not a runtime dependency.

DELTA equipment and THREE_LEG inverters require phase-only terminal maps.
PowerIO preparation rejects neutral and earth endpoints, honoring explicit
terminal conventions. Tellegen reports `InvalidInput` at `Preparation` with
`BUILD.MULTI.OPF_INVALID` before optimization. Both `solve_mc_ac_opf_instance`
and `McOpfSession::new` check the terminal map. Two-terminal DELTA remains one phase-to-phase
coil; WYE and SINGLE_PHASE return connections remain supported. Session edits
change numerical values, not terminal roles or connection topology.

Fixed power-factor control uses bounded coefficients:
`sqrt((1 - abs(pf)) * (1 + abs(pf))) * P - pf * Q = 0`, with signed
`0 < abs(pf) <= 1`. The sign follows OpenDSS and the BMOPF schema: `pf > 0`
puts Q on the same side as P, `pf < 0` on the opposite side (PowerIO 0.11
prepared the opposite sign). Capability bounds still intersect this physical law.
Acceptance also recomputes the relation from original input profiles and
physical P/Q ledgers, independently of prepared coefficients. Passing an
absolute power-equation tolerance is not a relative PF accuracy certificate.
`MC_OPF.POWER_FACTOR_ACCURACY_UNQUALIFIED` reports requested and achieved PF
when the requested magnitude is at or below the acceptance tolerance, observed
relative accuracy exceeds that tolerance, the sign relation is wrong, or
zero dispatch makes operating PF undefined. This diagnostic does not declare
an otherwise accepted physical point infeasible.

### Public native workflow

The runnable `crates/tellegen/examples/mc_opf_workflow.rs` example uses only public
PowerIO and Tellegen APIs. From the repository root:

```sh
cargo run -p tellegen --no-default-features --features mc-opf --locked \
  --example mc_opf_workflow
cargo run -p tellegen --no-default-features --features mc-opf --locked \
  --example mc_opf_workflow -- instance.module.json edits.json result.module.json
```

The first command explicitly promotes the bundled four-bus network to an OPF
instance and increases one load coil's nominal active power by 1 W. The second
requires a PowerIO IR module containing a declared `McAcOpfInstance`
and a JSON array of `McOpfEdit` values. It checks input diagnostics before
extracting the instance, preserving the declared objective, constraints and
initial point. Bare networks require an explicit `McAcOpfInstance::from_network`
decision in the caller. The walkthrough requires at least one load coil; it
selects that coil's nominal active power for its derivative query.

An edit file for the bundled feeder could contain:

```json
[{"edit":"load_power","load":"w","p_w":[101,140,80],"q_var":[20,30,10]}]
```

Names and coil order come from the canonical instance; powers are W and var.
The example runs multiconductor OPF, checks the resulting operating point,
applies the edits, and reruns OPF from that point with dual collection enabled. It exports and imports the complete
`McOpfResult` PowerIO report, then reuses one sensitivity view for objective
forward and adjoint queries. The JSON summary on stdout shows physical
residuals, terminal voltages in V, result fingerprints, session counters,
warm-start choice, dual qualification and query diagnostics. The optional third
argument writes the complete report, replacing an existing file at that path;
without it, no file is written. The printed summary is illustrative, not a
versioned persistence format. The report remains the persistence boundary.

The initial physical result has no duals, so its sensitivity query reports
`MissingDuals`. Edits/options make current sensitivity access report
`StaleResult` until the next OPF run succeeds. Unavailable sensitivities remain
separate from physical rejection. Solve/import failures exit unsuccessfully;
typed `McOpfError` failures are printed as JSON on stderr. A physically accepted
result with unavailable sensitivities still exits successfully: inspect the
summary's `sensitivities.status` before using derivatives.

The `mc_opf` module's report and selector types are also re-exported at the crate
root. `McOpfParameter::new` constructs a selector and `unit()` gives its physical
unit; construction does not establish that the parameter exists or is
differentiable at a particular result. `McOpfTerminalId::new` takes a bus name
and that bus's local terminal label. These native APIs remain experimental and
opt-in; the generic `SolveRequest`, `Study`, CLI, Python and browser adapters do
not gain MC OPF support through this example.

### Equations and derivatives

Variables include rectangular terminal voltages, branch and winding currents,
continuous taps, and explicit active/reactive power auxiliaries. KCL, fixed
shunts, ideal switches and the coupled branch law

$$ V_{\mathrm{from}} - V_{\mathrm{to}} = Z I $$

are affine. Retaining currents avoids inverting zero or singular impedance
matrices. Complex power uses

$$ P = V_r I_r + V_i I_i, \qquad Q = V_i I_r - V_r I_i. $$

These links, squared voltage/current limits, and continuous tap products are
quadratic. Apparent-power limits use explicit $P,Q$ auxiliaries so that
$P^2 + Q^2 \le S_{\max}^2$ remains quadratic; substituting the voltage–current
products into this circle would make it quartic. Sequence voltages similarly
use affine auxiliaries before imposing norm bounds. Dispatch cost is linear in
the active-power auxiliaries.

POUNCE's exact sparse quadratic evaluator handles these polynomial rows. Each
row Hessian is constant; the weighted Lagrangian Hessian still changes with the
constraint multipliers. General load laws and smooth inverter controls use
POUNCE's existing sparse automatic differentiation. Finite differences are
validation tools, not production derivatives.

ZIP, constant-current and exponential laws use a positive voltage domain via
$\ell = \log(|U|/U_{\mathrm{nom}})$ and
$|U/U_{\mathrm{nom}}|^2 = \exp(2\ell)$, with power terms expressed as exponentials
of $\ell$. This avoids an artificial epsilon floor. Pure impedance laws instead
use the affine relation
$I = \overline{S_{\mathrm{nom}}}U/U_{\mathrm{nom}}^2$, including at zero voltage;
constant-power equivalents use fixed $P,Q$. Smooth volt-var/volt-watt controls
use a nonnegative magnitude auxiliary and stable softplus transitions with width
0.002 times the mean physical knot voltage.

### Supported electrical profile

- Coupled lines with shunts at both ends, standalone shunts, ideal open/closed
  switches, and earth-referenced ideal sources with grounded neutrals.
- WYE, delta and two-wire constant-power, constant-current, constant-impedance,
  ZIP and exponential loads; generators; and connection-aware capacitors.
  Unequal capacitor coil ratings are lowered to the exact terminal-shunt matrix.
- Single-phase, center-tapped, WYE/delta and fixed n-winding transformers;
  Type A/B autotransformer regulators, whose BMOPF ratio is the regulated over
  source voltage for both types (`regulator_type` records the hardware only;
  PowerIO 0.11 read a type-A ratio inverted); and ABBC/BCAC/CABA open-delta
  regulators. A regulator's series impedance is the sum of its two stated
  sides and does not move with the tap, as in the BMOPF specification.
  Preparation preserves polarity, delta roll, leakage coupling, core shunts,
  neutral impedance/return bonds, and distinct coil and terminal ratings.
  Supported two-sided subtypes have continuous taps; n-winding transformers
  have fixed taps and may use mixed connections. Every winding of an
  n-winding unit must have the same phase count: a two-terminal winding is
  one coil, so a unit that pairs it with a two-phase winding is refused.
- Single-, three- and four-leg inverters, with active/reactive power, current,
  neutral-return and apparent-power limits; signed power factor; supported
  phase-ground, phase-neutral and phase-phase volt-var/volt-watt controls with
  per-phase or averaged sensing; and isolated DC-link active-power coupling.
- Phase-ground, phase-neutral, phase-phase and neutral-voltage limits;
  positive-, negative- and zero-sequence voltage limits; a cap on the voltage
  unbalance factor; and bus/line angle windows strictly inside
  $(-\pi/2,\pi/2)$.

A bus's `vuf_max` caps the voltage unbalance factor, the magnitude of the
negative sequence voltage $V_2$ over that of the positive sequence voltage
$V_1$, as the ratio it is and not as a cap on $|V_2|$ at an assumed $|V_1|$:

$$
|V_2|^2 \le u^2\,|V_1|^2 .
$$

The value is dimensionless, 0.02 for two percent. It needs exactly three phase
terminals, and it belongs to the bus's `terminal_voltage_bounds` selection. The
model divides the row by $u^2$ and by the square of the bus's own voltage base,
so it has the same size at 11 kV as at 230 V. The row is not convex, so a solve
can end in a local optimum. The acceptance check
measures the ratio from the terminal voltages. The dual audit reports the row's
multiplier; there is no marginal value for the cap itself yet. The limit
listing of a distribution study has no row for it either.

Instance constraint selection uses `transformer:<name>` in `conductor_limits`
for transformer limits and `ibr:<name>` in `generator_capability` for inverter
capabilities. Droop, power-factor and DC-link equations remain physical laws
when capability limits are deselected.

Preparation rejects unsupported profiles explicitly: DC networks,
terminal-referenced source voltages, floating source neutrals,
unknown semantic extras, unreferenced conductor islands, ideal cycles or ideal
paths joining multiple fixed references, bounded load laws, and unsupported
inverter policies. The latter include conflicting power-factor/droop settings,
three-leg droop, non-VA-fraction curves and extra minimum-active-power policies.
Legacy negative neutral resistance must be normalized upstream to an explicit
open connection. A profile rejection is not a proof of electrical infeasibility.

### Explicit initial points

Attach a canonical `OperatingPoint<MulticonductorNetwork>` using
`McAcOpfInstance::with_initial_point`. Build the point with PowerIO's
`MulticonductorOperatingPointBuilder::for_point(network.clone())`. Supported
quantity families are terminal voltage magnitude (V), terminal angle (rad),
load/generator terminal active and reactive power (W/var), and physical
transformer tap coefficients. Families may be omitted independently; a supplied
family must cover all of its canonical identities. Builder vectors use the
point network's table/terminal order. Projection matches stable identities, so
the target instance may use a different order or numerical bases.

For a converged canonical `McAcPfSolution`,
`mc_opf_initial_point_from_pf(&solution)` creates a voltage-only point. When
starting from Tellegen's `McPfResult`, first call
`result.to_powerio_solution(&pf_instance)`. This is an explicit caller choice;
the OPF entry point does not run PF automatically.

Only the numerical starting vector changes. Network data, objective, selected
constraints, bounds, and the physical fingerprint remain unchanged. Tellegen
prepares an equivalent physical instance without its seed, then projects the
original point into the compiled IVR coordinates. The returned solution and
canonical JSON retain the original physical instance and seed values. Returned
seed columns are normalized to the instance's order for portable JSON. When serializing an input instance
directly through PowerIO, construct its point in that instance's order too;
PowerIO's stored assignment decoder requires matching column order.

Fixed source/ground voltages and fixed transformer taps take precedence, with
`MC_OPF.INITIAL_POINT_PROJECTED` remarks. Active taps use the canonical physical
coefficient, including the inverse scaling of Type A and Type B regulators. Missing voltages use
the ordinary compiled defaults. Branch/winding currents are inferred from
seeded voltages where consistent; otherwise their unspecified guesses remain
zero, including for inconsistent ideal-branch voltage guesses. Device currents
default to the load law or prescribed power at the seeded voltage. Explicit
load/generator powers are terminal powers, including neutral returns, not delta
coil powers or changes to demand/dispatch limits. They determine current guesses
through the device's connection incidence. Power, sequence-voltage, droop
magnitude and logarithmic-voltage auxiliaries are then recomputed; compiler
zero reductions still apply.

Nonfinite values, negative magnitudes, nonpositive taps, mismatched identities,
terminal power guesses incompatible with the seeded voltages/connection, and
zero voltages in logarithmic load coordinates return
`MC_OPF.INITIAL_POINT_INVALID` with a target. Capacitor steps and switch states
return `MC_OPF.INITIAL_POINT_UNSUPPORTED`: equipment state belongs on the
network. The initial guess can violate operating limits or KCL. Before accepting
a result, Tellegen independently checks the final voltages, currents, powers,
and limits. Omitting the initial point uses the default cold start.

<a id="retained-sessions-and-edits"></a>

### Reuse a compiled model across edits

`McOpfSession::new(instance, options)` prepares and compiles a native MC OPF
instance without solving it. `solve()` uses the last accepted primal when
available. `solve_cancellable(McOpfStart::Declared, cancel)` instead selects the
instance's explicit initial point, or its ordinary cold start if absent.

### Progress, limits and stopping

`solve_mc_ac_opf_instance_controlled(instance, &options, control, &settings)`
and `McOpfSession::solve_controlled(start, control, &settings)` take a
`SolveControl` and `SolverSettings`. The observer receives phase and iteration
events. `settings.max_iterations` replaces `options.max_iterations` for this
call. The recorded budget and iteration count cover every attempt, including
restoration. Solver tolerances adjust POUNCE's stopping criteria. The physical
check always uses `options.acceptance_tolerance`.

The physical check measures each residual against the network's own scale,
so its verdict does not depend on `voltage_base_v` or `power_base_va`:

| Residual | Measured against |
|---|---|
| Voltage equations (`kvl_pu`) | the largest source voltage, `reference_voltage_v` |
| Power definitions and prescribed powers (`power_link_pu`, `prescribed_power_pu`) | the apparent power the devices exchange, `reference_power_va`: generation and consumption counted once, at least 1 VA |
| Current balances, at terminals and between transformer windings (`kcl_pu`) | the reference power over the reference voltage |
| Limits (`relative_limit_violation`) | the bound itself; a zero bound uses the reference of its unit, or one for a ratio or an angle |

`kcl_a`, `kvl_v` and `power_link_va` report the largest residuals in amperes,
volts and volt-amperes. A base far from the network's scale can still make the
solver stop short of the tolerance, and the check then refuses the point.

After a stop, `McOpfOutcome::Stopped` or `McOpfSessionOutcome::Stopped` carries
the last available voltages, currents, powers and residuals without duals.
The point has an `MC_OPF.STOPPED` warning and terminates as `IterationLimit`
or `Failed`. Before a point exists, cancellation returns a `Cancelled` error
and a deadline returns `NumericalFailure`. An unsuccessful session attempt,
including invalid settings, clears `current_result()` and preserves the last
accepted result and its warm start. Session defaults stay unchanged.

```rust,no_run
# extern crate tellegen;
# extern crate powerio;
use tellegen::{McOpfEdit, McOpfSession};
# fn example(instance: powerio::McAcOpfInstance) -> Result<(), Box<dyn std::error::Error>> {

// `instance` is the caller's declared McAcOpfInstance.
let mut session = McOpfSession::new(instance, Default::default())?;
session.solve()?;
session.apply_edits(&[McOpfEdit::LoadPower {
    load: "load_1".into(),
    p_w: vec![120.0],
    q_var: vec![25.0],
}])?;
let accepted = session.solve()?;
let json = accepted.result.to_module_json()?;
# Ok(())
# }
```

Edits use canonical identities and equipment ordering. Supported fields are
load nominal coil P/Q (preserving its voltage law), inverter availability,
generator/source dispatch costs, generator P/Q bounds, line current/apparent
power overrides, scalar bus phase-ground voltage bounds, and constraint-family
selection. Load edits specify coil powers; initial-point power columns specify
terminal powers. Cost units are the canonical currency/kWh, with either a scalar
or one value per coil. Removing a line override restores linecode inheritance;
removing a scalar bus voltage bound restores any canonical vector fallback.

`InverterAvailability` takes an explicit per-coil `p_max_w` vector. It replaces
canonical `p_max` and sets `p_avail` to the vector's sum for controls; `None`
clears both fields. Other capability fields stay unchanged, and selection still
determines which bounds are enforced. Released PowerIO preparation uses
`p_avail` as a control reference, so changing that scalar alone would not impose
new dispatch bounds. The session API does not infer a phase allocation or a
separate shared DC-link constraint.

`InverterControlProfile` patches a named shared profile's power factor,
volt-var breakpoints/q limits, or volt-watt breakpoints/p limits. `None` leaves
that field unchanged. Breakpoints are positive, strictly ordered volts; output
limits are finite dimensionless fractions in canonical array order. The edit
affects every inverter using the profile. Existing control families, voltage and
power references, aggregation and assignments stay fixed. Power factor must
satisfy `0 < |pf| <= 1`. Invalid edits reject the entire batch.

A nonempty edit batch is applied to a candidate instance, prepared and compiled
before committing one new revision. Rejected batches leave the session intact.
The session reuses its compiled model for repeated OPF runs and changes
to solver options or acceptance tolerances. Physical edits always recompile because coefficients are embedded in
expressions and zero ratings can change the reduced equations. Numerical base
changes also recompile. Topology, connection maps and other unsupported edits
require a new session. `compilation_count()` makes this cache policy observable.

Compatible warm starts carry primal coordinates by compiler identity, reset
proven zero columns and recompute dependent auxiliaries. After a base change
or ambiguous compiler names, the previous physical voltage/tap report is
projected in SI units instead. An unusable warm seed falls back to the declared
start with `MC_OPF.SESSION_WARM_START_DISCARDED`. `McOpfSessionResult::start`
records the path used. Each attempt creates a fresh optimizer and evaluator;
the session does not reuse multipliers or matrix factorizations as optimizer state.
Optional dual reports remain attached to their accepted result revision. Warm starts
need not be feasible and do not guarantee convergence or fewer iterations.

Results carry the input `revision`, solve `attempt`, and `compilation` counters.
`current_result()` returns `None` after an edit, changed options or a failed or
cancelled attempt. `last_accepted()` explicitly exposes the historical result
with its original revision and instance. Failed attempts never replace that
result or its warm-start primal. Empty edit batches, identical options and
rejected changes leave the current result intact. Whether you call `solve_mc_ac_opf_instance` or use a session, Tellegen
checks the same physical equations and writes the same portable result format.
The session keeps its counters and cache in memory.

<a id="mc-opf-solver-coordinates"></a>

### Solver coordinates

The model is always written at the working bases `voltage_base_v` and
`power_base_va`. `McOpfOptions::scaling` chooses the coordinates POUNCE
iterates in. Tellegen gives the solver one factor for each variable and each
constraint row, and the solver returns the point and its multipliers in the
working coordinates. A mode cannot change the problem, its acceptance check,
its results or its multipliers. It changes the path the solver takes, so the
iteration count can differ, and a problem with several local optima can end in
a different one.

| `scaling` | Voltage base | Power base |
|---|---|---|
| `Global` (default) | `voltage_base_v` everywhere | `power_base_va` everywhere |
| `PerUnit { power_base_va }` | one for each galvanic zone | the stated one |
| `ZonalAmpacity(parameters)` | one for each galvanic zone | one for each zone, from its ratings |

`Global` applies no solver scaling and is the behaviour of earlier versions.
In JSON the modes are `"global"`, `{"per_unit": {"power_base_va": 1e6}}`,
and `{"zonal_ampacity": {...}}`.

`calc_mc_opf_zone_table(network, &parameters)` returns the zones and their
bases without building a model:

- A galvanic zone is the set of buses joined by lines, closed switches and
  regulators. An open switch joins nothing. Only an isolating transformer
  separates two zones.
- A zone holding a voltage source takes the source's largest voltage magnitude
  as its phase to neutral base. When it holds several sources, the first one in
  the network's source table sets the base, even if another is higher. Each
  isolating transformer carries the base to the zone on its other side by the
  ratio of the two windings' nominal phase voltages, each multiplied by its
  winding's stated tap. A zone reached twice keeps its first base. A zone no
  transformer path reaches takes the first source's base.
- A source without a positive voltage magnitude sets no base. In a network where
  no source has one, every zone gets a base of 1 V.
- The ampacity power base of a zone is `fixed_power_base_va` (1 MVA) when the
  zone holds a voltage source, when no isolating transformer touches it, or
  when its line to line base is above `low_voltage_threshold_v` (1 kV). Any
  other zone takes its voltage base times the largest conductor rating of its
  lines and closed switches. A line with only an apparent power rating counts
  as that rating over the voltage base. A zone with no rated branch takes the
  largest rated current of the transformer windings in it, and a zone with
  neither takes `fallback_power_base_va` (1 MVA).

Each zone records which rule set its base. A line, closed switch, transformer
winding or voltage source on an undeclared bus is an error.

`McOpfResult::scaling_zones` lists the voltage and power base each zone received,
and the saved report keeps the list. When a zone of two or more buses falls back to a transformer rating or
the fallback base, the run carries an `MC_OPF.SCALING_WEAK_ZONE_BASE` warning.
The result is still valid. The base may fit the zone's currents poorly.

A variable's factor is the working base of its quantity over the target base
at its bus: voltage, current (`S / V`) or power. A tap ratio, a served
fraction and a logarithm have factor one. A row's factor follows from its own
terms in the scaled variables. A current balance is measured in the target
current and a power definition in the target power. A row of voltage products,
such as an angle limit, is divided by its largest scaled coefficient. A
normalised limit such as `(a / cap)² + (b / cap)² ≤ 1` keeps factor one, and so
does a voltage unbalance cap.

A retained session keeps its compiled model and its warm start when only
`scaling` changes.

`Global` stays the default. On 49 benchmark cases where both reach the same
objective, `ZonalAmpacity` and `Global` took the same total number of
iterations, and between 0.88 and 1.10 times as many on any one case. `PerUnit`
with a 1 MVA base took about 16 % more iterations than `ZonalAmpacity` on a
subset of them. `ZonalAmpacity` is worth trying on a network with medium and low
voltage zones when a solve is slow or stops short.

Compare objectives as well as iterations: with free taps or volt-var control,
two modes can stop at different local optima. On one volt-var case `Global` took
187 iterations and `ZonalAmpacity` 97, but they ended at different points, with
the objective 0.9 % lower under `ZonalAmpacity`. That is not a like for like
speedup.

#### Solve time on large networks

`McOpfOptions.inner_refinement` (default `true`) lets the linear solver refine
every back-solve itself. The nonlinear solver refines each step against the
full system either way, so the inner pass is usually redundant. With it off,
50 feeder cases of 3,000 to 28,000 buses reached the same objective to twelve
digits in the same number of iterations, give or take four.

The time it saves depends on the case and the solver version. Those 50 cases
took a third less solve time with POUNCE 0.21. POUNCE 0.24 is faster to begin
with, and leaves less to save: of two large feeders timed again, one took 17 %
less time and the other showed no clear difference.

It stays on by default because the solver's own test set has a problem that
needs half as many iterations again without it. Compare the objective, the
iteration count and the time on your own network before relying on it.

### Results

`McOpfResult` reports SI terminal voltages and physical branch, device and winding
ledgers, keeping terminal and coil axes distinct, including neutral returns.
Each terminal is identified by bus and terminal label. Each coil has a local
zero-based index and explicit positive/negative terminals; an absent negative
terminal means physical ground. Complex arrays are `[real, imaginary]`, with
field suffixes identifying volts, amperes and VA. Device currents and powers
are positive for load withdrawal and source/generator/inverter injection.
Branch currents leave the bus toward the branch. Transformer coil and shunt
currents enter the equipment.

Transformer rating ports retain their prepared winding/port names and selected
limits. These ports may include magnetizing current or represent through-power;
they are measurements, not extra terminal injections. Bare winding
currents and separate core/grounding shunt ledgers reconstruct physical KCL.
The optional transformer `tap` is the optimized physical coefficient in the
canonical winding convention; fixed taps remain in the retained instance.

`McOpfResult::to_module_json` and `solve_mc_ac_opf_module_json` emit a canonical
PowerIO `McAcOpfSolution` plus version 11 of the namespaced module extension
`org.eigenergy.tellegen.mc_opf`. The canonical value retains voltages,
source/generator dispatch and the original instance. The extension carries the
complete ledgers, axes, optimized taps, numerical options/bases, residuals,
input diagnostic summaries, fingerprint, iterations, optional profile and optional
dual report. Reports from versions 1–7 with assigned fixed-PF controls are
rejected and must be solved again: their PF rows and multipliers use the old
scaling. Version 1 reports remain readable when they contain neither PF controls
nor dual data. Version 2–6 dual reports without PF controls are checked using
their original parameter mappings and dense rank
audit before current sparse rank qualification and newly
supported load/inverter/transformer/control-profile derivatives are recomputed from the retained canonical
instance. Versions 7–8 use their original largest-residual sparse pivot order
and work accounting for verification before sparsity-aware rank qualification
is recomputed. A result read from version 9 or earlier is saved again as version 9,
because it has no residual references to write; older unsupported entries are not
silently accepted as current claims. Version 11 adds the solver coordinates to the
options and the zone bases they resolved to. An older report reads as `Global` with
no zones, and one that carries either is rejected. A version 10 report is saved
again as version 11. Upgrading does not rerun optimization.
This uses PowerIO's existing extension mechanism without changing its schema.

`McOpfResult::from_module_json` reads this complete report and preserves module
records and unrelated extensions on re-export. It rejects missing/unknown report
versions, inconsistent identities or vector lengths, changed instance/base
fingerprints, and disagreement with canonical voltage columns.

Version 10 added the five physical residual fields. A report from version 10 on
must have all of them. Its reference power must match the saved device ledgers, and
its residuals in amperes, volts and volt-amperes must match the dimensionless
ones. A report from version 9 or earlier has only the six dimensionless
residuals, in the working units of its solve. They are kept as saved, and the
physical fields read as zero. That report was accepted against its working
bases, so the rechecks on import measure each residual against its reference or
one working unit, whichever is larger. They never allow less than the version
that saved it, so the change of rule refuses no older report. Solve again to
judge such a point by the present rule.

Reading a report with dual data recompiles its declared problem, recomputes the derivative/KKT
diagnostics, and checks the stored primal against the physical ledgers and
canonical voltages. It rejects inconsistent multipliers, scaling metadata and
derived marginal claims.
Reading does not rerun the solver or certify an external result. A canonical solution
without the extension remains readable through PowerIO, but cannot be imported
as a complete `McOpfResult`.

Tellegen accepts an operating point after [independent physical checks](validation.md#multiconductor-ivr-opf)
confirm the residuals are within tolerance. The result establishes local numerical success.
[Local forward and adjoint sensitivities](sensitivity-interface.md#native-multiconductor-opf)
are available for a verified regular dual point and supported physical parameters.

### Dual diagnostics and local marginal values

Set `McOpfOptions.collect_duals = true` to populate `McOpfResult.duals`.
Collection is off by default. The report includes original-objective-scale
constraint and variable-bound multipliers, stationarity, complementarity,
dual-feasibility and primal residuals, and an active-constraint rank audit.
Physical acceptance remains independent: a failed diagnostic or unavailable
marginal value does not invalidate an otherwise accepted physical solution.
Missing multipliers or failed derivative evaluation produce
`MC_OPF.DUALS_UNAVAILABLE`; finite but unreliable duals remain inspectable with
an explicit report status.

Each row has a unique compiler ordinal, a descriptive label and any squared-norm
normalization radius in working units. Ordinals identify rows within that compiled
problem, not across revisions. Labels need not be unique and are never parsed
to recover parameter identities. Omitted fixed equations and zero-reduced rows
retain source information; synthetic zero definitions are identified explicitly. Raw
row multipliers use `L = f + lambda*g`: lower-side multipliers are negative,
upper-side multipliers positive, and equality multipliers unrestricted.
They use compiled row units. **IVR KCL multipliers are not nodal energy prices.**

Typed marginal entries instead report the envelope derivative of operating cost
(currency/hour) with respect to an identified physical parameter in W, var, A,
VA, V or dimensionless ratio. A positive value means increasing that parameter raises local cost.
For example, a lossless load served at 0.2 currency/kWh has an active-power
marginal of 0.0002 (currency/hour)/W. Supported parameters are nominal
load coil P/Q, selected generator coil P/Q bounds, inverter availability and
capabilities, effective branch conductor and transformer port current/apparent-power
ratings, physical continuous tap bounds, prepared voltage-magnitude limits,
and inverter control-profile settings.
Branch ratings sum contributions from both ends. Squared-norm rows include the
derivative of their normalization radius, so their raw multiplier is not itself
the physical limit marginal. Values are invariant to numerical bases and solver
objective scaling within numerical tolerances.

Parameter identities describe effective prepared limits. A shared linecode edit
can affect several branch parameters; a scalar bus bound may affect several
voltage measurements. These entries are not derivatives of arbitrary canonical
input fields. Load mappings cover constant power, constant current, constant
impedance, ZIP and exponential laws. They hold nominal voltage, exponents and
ZIP coefficients fixed. Canonical scalar/per-coil coefficients and their defaults
are retained even when nominal P/Q is zero and preparation removes its terms.
The derivative is with respect to nominal W/var, not the load's realized power at
the solved voltage. Fixed-tap setpoints and transformer
impedances do not have parameter mappings. Coincident generator/inverter lower and upper bounds do not
yield separate one-sided bound marginals.

Inverter entries use owner `Inverter` and the canonical inverter name. The
`Availability` direction (W) follows `McOpfEdit::InverterAvailability`: increment
one explicitly allocated `p_max` coil and recompute `p_avail` as the sum. It
includes the selected upper P bound, a PMax-referenced volt-watt target on that
coil, and every PAvailable-referenced target through the summed availability.
The vector must be finite and nonnegative, the selected allocation positive,
and an observed `p_avail` must already agree with its sum. Otherwise availability
is `UnsupportedParameter`; the solver does not invent an allocation or reset a
control reference as part of differentiation.

Inverter `ActivePowerLower/Upper` and `ReactivePowerLower/Upper` vary canonical
per-coil bounds in W/var while holding other fields, including `p_avail`, fixed.
`ApparentPowerRating` varies per-coil `s_max` in VA. These mappings include
PMax/SMax-referenced volt-watt and SMax-referenced volt-var effects, even when
capability constraints are deselected. Curve knots, fractions, voltage references,
aggregation and power-factor coefficients stay fixed. A reference change can
therefore have nonzero value even if its own capability bound is inactive.

`CurrentRating` varies `i_max` in A: its axis follows canonical `terminal_map`
for single-phase/four-leg equipment, including the neutral, and coil order for
three-leg delta equipment. For a two-wire inverter preparation takes the minimum
of phase and return ratings; the looser finite rating has zero local derivative,
and an exact tie refuses independent current-rating partials. Ratings must exist
and be finite. Zero-rating reductions retain the existing conservative refusal;
a zero nameplate used only as a control reference is also unsupported. All these
entries remain conditional on the same regular local branch and active set.

Shared profile entries use owner `ControlProfile` and the canonical profile
name. `VoltVarBreakpoint` and `VoltWattBreakpoint` use volts and an axis indexing
the canonical breakpoint array. `VoltVarFraction` and `VoltWattFraction` use
dimensionless ratio units and index `q_limits` and `p_limits`, respectively:
index 0 is the high-voltage endpoint, index 1 the low-voltage endpoint.
`PowerFactor` has no axis and varies the signed canonical `pf` in ratio units.
Each derivative sums all affected coils of every inverter assigned that profile,
holding nameplates, availability, references and aggregation fixed. Breakpoint
derivatives include the preparation rule for smoothing width as well as interval
slopes. Averaged voltage monitors retain their full chain rule. Unity power
factor is a valid setting but has no finite two-sided derivative; its marginal
and sensitivity are unsupported, as are unused profiles. Switching control
families, references or profile assignments is outside this local interface.

Transformer entries use owner `Transformer` and the prepared transformer identity.
For `CurrentRating` (A) and `ApparentPowerRating` (VA), `axis` indexes that
transformer's result `ports` array, whose name and endpoints identify the physical
measurement. These are effective selected port limits, with all electrical
coefficients held fixed. A canonical nameplate or winding rating can feed several
ports and can also set impedance bases; its full derivative is not generally one
port derivative. Combine port directions only when the canonical edit leaves
electrical coefficients fixed. Current ports can include exciting current, while
through-power ports may use bare winding currents. Zero-rating reductions retain
the existing conservative refusal; absent or deselected ratings are unsupported.

`TapLower` and `TapUpper` have no axis and vary the physical continuous tap bounds
in ratio units, holding the nominal tap and transformer coefficients fixed. The
mapper applies the chain rule for both `tap_nominal * alpha` and the
regulator convention `tap_nominal / alpha` (Type A and Type B alike). The inverse convention swaps the
compiled bound sides and has a negative bound derivative. An inactive tap bound
has zero derivative on the same active set. Fixed/discrete tap choices and edits
that change the transformer equations are outside this interface.

The load mapper follows the chosen compiled current or power law without
changing the physical equations. It includes both real and imaginary current
rows for an impedance-form load and uses the logarithmic-voltage coordinate
when present. At positive voltage this also handles a zero coefficient that
hides a nonconstant law. At zero voltage, pure impedance current-law parameter
derivatives remain defined; hidden non-impedance laws are reported unsupported
because their neighboring compiler profile requires positive voltage. Nonfinite
derivative evaluations are likewise withheld without invalidating an accepted
physical solution. Voltage-law coefficient and nominal-voltage derivatives are
not exposed.

`Conditional` means a first-order envelope value assuming the same regular local
stationary branch and active set. It is not a second-order sufficiency test,
global price, or proof that the optimal-value function is differentiable.
Values are withheld after failed KKT checks, any zero-limit reduction,
numerically dependent active rows, weakly active inequalities, or an unaudited
rank. The rank audit uses normalized, pivoted, twice-reorthogonalized sparse row
QR with a `1e-9` numerical rank threshold. Column incidence restricts updates to
overlapping rows; no dense active-Jacobian copy, normal equations or numerical
fill dropping is used. The audit permits up to 2,000,000 live coefficients and
100,000,000 sparse coefficient visits. These bounds limit fill and work rather
than the number of active rows. `active_rank.qualification` reports completion,
fill/work exhaustion or nonfinite arithmetic, along with input/peak nonzeros,
work, limits, accepted pivots and the smallest accepted pivot. Peak nonzeros are
coefficient counts, not allocated bytes. An incomplete audit reports
`RankNotChecked` and no rank; a completed deficient audit reports `RankDeficient`.
Both preserve physical results, raw multipliers and KKT residuals. This is a
numerical independence test, not a condition-number estimate or uniqueness proof.
Active-side tolerance is `1e-7*(1+abs(bound))`
in compiled coordinates. KKT acceptance uses `1e-6` for relative stationarity,
relative complementarity, normalized primal violation and absolute dual-sign
violation. Relative stationarity divides each coordinate residual by one plus
the sum of absolute gradient, Jacobian-multiplier and bound-dual contributions;
relative complementarity divides by `1+abs(objective)`. Active inequality rows
are weak when `abs(lambda)*norm(row_gradient) <= 1e-8` (variable bounds use
`z <= 1e-8`). This conservative policy exposes diagnostic limits explicitly.


<a id="acopf-pounce-decision"></a>

<a id="acopf-pounce-decision-ac-optimal-power-flow"></a>

## AC optimal power flow

AC OPF minimizes generation cost subject to nonlinear AC power balance,
voltage bounds, generator limits and branch limits. Tellegen uses POUNCE and
checks the electrical equations and limits after the solver returns.
A successful solver status alone does not establish a usable result.

<a id="acopf-pounce-decision-browser"></a>

### Browser

The demo runs AC OPF in a separate worker. Its WebAssembly file is built and
released separately from the ordinary engine because POUNCE uses the EPL-2.0
license. See [licenses](third-party-notices.md) and
[release instructions](deployment.md#release-architecture-separate-ac-opf-download).
The app must finish loading that file before AC OPF is available.

In the Network panel, a demand change, line rating change or reset takes
effect when AC OPF succeeds. Cancelling the calculation keeps the last
accepted inputs, result and price sensitivity. If the calculation fails,
load-service diagnosis uses the proposed demand and ratings so you can
investigate the failure while the previous result stays on screen.

Each case tracks its own calculation choice. You can change that choice
while the solver loads or the app checks settings. After a successful run,
the app refreshes the price sensitivity for the selected bus or line when
the calculation provides prices.

The worker and compiled module are reused between calls. Each AC OPF run gets fresh
WebAssembly memory. Cancellation terminates the active worker, and the next
call creates another. `releaseAcOpfWorker()` releases an idle worker.

The viewer requests every iteration from the AC OPF worker. The worker
also sends phase changes and a checkpoint every two seconds. The viewer
refreshes the live plot at most ten times per second within an attempt.
Controlled solves with progress
enabled use WASI `fd_write` on virtual descriptor `0x7fff_fffe`. Older hosts
can call the original entry point without installing a progress handler.
Once a solver update reports at least one second of elapsed time, the
app shows the phase, iteration, infeasibility and elapsed solver time.
This clock starts at the nonlinear solve and includes recovery attempts.
The chart plots up to 96 recent reports at their actual iteration numbers.
Its lower edge marks the solver's constraint tolerance, 1e-8 for Standard
or 1e-10 for Tight. During feasibility restoration the solver works on a
different problem. A dashed marker and a label show where each phase starts.
The chart keeps earlier reports in the window and starts a separate line for
each phase. If the iteration counter repeats or restarts, the horizontal axis
shows report order. Missing or invalid residuals leave gaps. A new recovery
attempt starts a fresh window.

Open **AC OPF trace** after a solve to inspect reports from all attempts.
Move the slider with the arrow keys or drag it to examine the values at a
report. The cursor follows that report through the chart. The trace records
the solver outcome separately from the accepted result, including when the
solver fails or stops. **Download trace (JSON)** saves every received report.
The case holds one trace in memory until the next calculation or case removal.
Memory grows with the report count. Older AC OPF downloads can throttle the
stream. When the solver supplies a larger iteration total, the inspector
shows both counts.

**Stop** terminates the worker immediately. The last reported
iteration can be newer than the checkpoint. In that case the app shows
both iterations and keeps the checkpoint residual with the saved point.
If no checkpoint arrived, the app says so. The previous accepted solution
stays on screen. The browser sets no iteration limit.

Settings lists AC OPF's starting point and "Allow limit violations at a
cost" with its penalty, what it minimizes, which line limits it enforces
(all lines, rated lines, chosen lines or none, and angle limits on or off),
its accuracy and "Keep trying if the first solve fails". Accuracy is shown as
the largest bus power mismatch it accepts, in MW and Mvar at the case's base.
With soft limits on, the solve card lists each violated limit, worst first;
selecting one selects its line or bus. The app asks for the solver log of
every solve and shows it under the solve card's Details.
`solveAcOpfModuleControlled(url, module, { settings, onProgress, signal })`
gives other pages the same progress and outcome.

Large or difficult cases may take substantially longer than a power flow or
DC OPF. Compare timings for the same case,
settings and initial state; browser startup time and numerical solve time
are different measurements.

<a id="acopf-pounce-decision-native-rust"></a>

### Native Rust

Enable the `acopf` feature. This example accepts a stored PowerIO AC OPF
instance and returns its AC OPF result.

```rust,no_run
# extern crate tellegen;
# extern crate powerio;
use tellegen::{Problem, SolveRequest};

fn solve(module_json: &str) -> Result<(), String> {
    let module = tellegen::ir::deserialize_module(module_json)?;
    let powerio::PioValue::AcOpfInstance(instance) = module.into_value() else {
        return Err("expected an ac_opf_instance".into());
    };
    let request = SolveRequest {
        formulation: Problem::Acopf,
        ..Default::default()
    };
    let result = tellegen::solve_ac_opf_instance(&instance, &request)?;
    println!("{:?}", result.status);
    Ok(())
}
```

### Start, limit and stop an AC OPF solve

Use these optional fields on a nonlinear AC OPF request.

| Field | Effect |
| --- | --- |
| `opf_start` | Set `from` to `case` for stored values, `flat` for unit magnitudes and zero angles, `power_flow` for solved voltages, or `dc_opf` for dispatch and angles. With `solution`, include `vm`, `va` or `dispatch` from a previous result. Omitted entries keep their case values. |
| `objective` | Minimize generation cost (`cost`), minimize real losses in MW (`losses`), or seek a feasible point (`feasibility`). |
| `limits` | Choose `thermal` and `angle_difference` as for DC OPF. Lazy enforcement is available only for DC OPF. |
| `soft_limits` | An empty object adds penalties for exceeding thermal ratings, voltage bounds and angle limits. Set `thermal`, `voltage` or `angle` to false to keep those limits hard. |
| `solver` | Set `time_limit_s`, `max_iterations`, `tolerance`, `constraint_tolerance` or `acceptable_tolerance`. The iteration limit covers retries and defaults to 2,000. The deadline includes initialization. Preparatory AC power flow and DC OPF check for expiry between iterations. Model assembly and an individual factorization can finish after the deadline. |

A zero MVA limit in PowerIO 0.12 requires zero active and reactive power
at both ends of the branch. For soft thermal limits, the penalty applies
to the larger terminal flow in MVA divided by the system base. A zero
`RATE_A` in a MATPOWER file denotes an unrated branch. PowerIO imports it
as an unlimited rating.

For AC OPF, `solver.accuracy` sets the bus mismatch threshold to 1e-6 per
unit (`standard`) or 1e-8 (`tight`). Set `recovery` to false for a single
attempt. Set `print_level` to 1 for phases or 5 for iterations. The result
includes `solver_log` and echoes any `pounce_options` applied after the named
settings. The engine checks those options against `POUNCE_OPTION_ALLOWLIST` before
starting the solve.

A physically feasible dispatch can have unreliable prices when the solver
stops early. Tellegen reports prices and computes sensitivities only with
finite multipliers and an unscaled KKT error at most 1e-6. Check
`iterations.solver_kkt_error` and the `acopf_prices_unavailable` diagnostic
if a cost-minimizing solve returns no prices.

The objective minimizes generation cost plus the price of excess MVA per
system base, voltage deviation in per unit and angle deviation in radians.
The default `penalty` is 100,000 per unit of excess. A local optimum can
still violate physical limits. The solver initializes each penalty slack
from the starting voltages and the larger apparent power at either end
of a line. Different starts can lead to different local optima. Check
the angle differences and total cost when comparing them.

A full turn leaves power flows unchanged but can add a large angle penalty.
Along a spanning forest the solver searches the 360° interval centered on
each soft angle band narrower than a turn. Other branches can span a full
turn around a loop. All penalties use the returned angle differences.
The solver reports nonconvergence if an artificial bound sets the price
or if shifting a group of buses by a full turn would reduce the penalty.

Read `objective` for generation cost and `violation_cost` for the penalty
on the reported physical excesses. `limit_violations` lists amounts above
1e-6 per unit or radians, in MVA, per unit or radians. Changing the
solver tolerance leaves this reporting threshold unchanged. Prices measure
the marginal cost of demand including penalties. Sensitivity requests
require hard limits.

Controlled solves return `SolveOutcome::Stopped` with the reason, iteration
count and last available point. A stopped point carries no prices. Check
`feasible` separately before interpreting the voltages, flows or dispatch.
Physical residuals include excesses over the original limits even when
the optimizer can pay to exceed them. The maximum uses per-unit powers
and voltages, with angle errors in radians.
A stop before the first point leaves `response`, `max_violation` and
`feasible` null. The original entry points return `cancelled` or
`not_converged` errors on a stop.

Use `ControlledRequest::from(request)` with a native `SolveRequest`.
The JSON request keeps all fields at the top level. A progress observer
can request a stop during an iteration.

```rust,no_run
# extern crate tellegen;
# extern crate powerio;
use tellegen::{Flow, SolveControl, SolveEvent, SolveOutcome, ControlledRequest};

fn solve(instance: &powerio::AcOpfInstance, request: &ControlledRequest) -> Result<(), String> {
    let control = SolveControl::new()
        .with_time_limit(std::time::Duration::from_secs(30))
        .with_observer(|event| {
            if let SolveEvent::Iteration { iteration, primal_infeasibility, .. } = event {
                eprintln!("{iteration}: {primal_infeasibility:.2e}");
            }
            Flow::Continue
        });
    match tellegen::solve_ac_opf_instance_controlled(instance, request, control)? {
        SolveOutcome::Solved(output) => println!("{:?}", output.response.objective),
        SolveOutcome::Stopped(stopped) => println!("{:?}  residual {:?}", stopped.reason, stopped.max_violation),
        _ => {}
    }
    Ok(())
}
```

With `--progress`, the CLI writes one JSON event per line to stderr.
Diagnostics, including interrupt messages, may also appear on stderr.
Read the result from stdout. During AC OPF the first Ctrl-C requests
a stop and returns the last available point (exit code 130). A second
Ctrl-C exits immediately.

With the `sensitivity` feature, `SolveRequest.sensitivities` can request local
AC OPF derivatives with respect to active/reactive demand, branch ratings and
generator bounds. A selected zero rating has no two-sided rating derivative.
The derivatives describe the returned local optimum while its active
constraints stay unchanged. Weakly active or dependent constraints, nonunique
solutions and unsuitable numerical conditioning produce an error; they do not
produce a derivative that looks valid. See [sensitivities](sensitivity-interface.md#balanced-ac-opf).

For the equations, supported inputs and multiconductor formulation, see
[calculations](formulations.md). See [validation](validation.md) for numerical
comparisons and their limits. Historical development measurements are kept in
[`validation/history`](https://github.com/eigenergy/tellegen/tree/main/validation/history).


<a id="dc-compatibility"></a>

<a id="dc-compatibility-dc-opf-variants-and-optimality-compatibility"></a>

## DC OPF variants and optimality compatibility

Tellegen keeps **Legacy Tellegen** as its default. To reproduce a PowerModels
DCP or PGLib **DC** baseline, select **PowerModels DCP / PGLib DC**. To use the
MATPOWER DC equations, select **MATPOWER / PowerModels DCMP**. Loading a PGLib
case does not automatically change the selected variant.

These options select different optimization problems. An optimal solution of
one problem need not have the same cost, dispatch, congestion or prices as
another. None is a guarantee of AC feasibility, AC optimality, or a lower bound
on AC cost. The PGLib AC baseline is a different comparison.

<a id="dc-compatibility-compatibility-matrix"></a>

### Compatibility matrix

Let `Δθ = θfrom − θto`, `k = x/(r²+x²)`, `τ` be the effective tap magnitude,
and `φ` the phase shift in radians. Source tap zero means unity. Branch power
is positive from the from-bus to the to-bus. The table describes **equation
compatibility**; optimal-objective agreement also requires the checklist below.

| UI selection / API token | Active branch flow | PowerModels DCP / PGLib DC | MATPOWER DC / PowerModels DCMP | AC OPF objective |
| --- | --- | --- | --- | --- |
| **Tellegen (default)** — `series_susceptance` | `k(Δθ−φ)` | When all shifts are zero | When `r=0` and `τ=1` | No equality guarantee |
| **PowerModels DCP** — `series_susceptance_no_phase_shift` | `kΔθ` | Exact equations | When `r=0`, `τ=1`, `φ=0` | No equality guarantee |
| **MATPOWER** — `tap_adjusted_reactance` | `(Δθ−φ)/(xτ)` | When `r=0`, `τ=1`, `φ=0` | Exact equations | No equality guarantee |
| **Susceptance with taps** — `tap_adjusted_series_susceptance` | `k(Δθ−φ)/τ` | When `τ=1`, `φ=0` | When `r=0` | No equality guarantee |
| **Reactance only (1/x)** — `reactance_only` | `Δθ/x` | When `r=0` | When `τ=1`, `φ=0` | No equality guarantee |

Conditional entries are sufficient conditions on every active branch, not an
exhaustive list of cases that happen to yield equal costs. All five options
agree when `r=0`, `τ=1`, `φ=0`. Taps can change radial-network angles without
changing its fixed-injection flows; meshed networks redistribute flows.

Equation parity assumes the same branch orientation and impedance reference
side. PowerModels `parse_file` may reverse antiparallel transformers, scaling
`r,x` by `τ²`, inverting `τ`, negating `φ`, and reversing angle bounds.
The two tap-adjusted conventions are invariant under this complete reversal
(with reversed flow sign); the three tap-ignoring coefficients change by
`1/τ²`. PowerIO preserves source orientation, so independently parsing the
same file does not by itself guarantee DCP parity for off-nominal transformers.

In per unit, nodal balance is `pg,i − pd,i − gs,i = Σout f − Σin f`,
where `f` includes the selected shift term. Fixed HVDC terminal injections
enter the same balance separately.

The built-in DCP and DCMP equations are checked against **PowerModels 0.19.9**.
MATPOWER compatibility here means its documented DC equations, tested
numerically through PowerModels DCMP; it is not a claim that a separate
MATPOWER executable ran. The other three modes use explicitly labelled,
validation-only PowerModels extensions.

<a id="dc-compatibility-what-must-match-before-comparing-optimal-objectives"></a>

### What must match before comparing optimal objectives

- Use the same case revision and per-unit base, active equipment and island
  references. Resolve bus identities and generator aggregation consistently.
- Match the full generator cost curves, including constant terms, quadratic
  scaling and piecewise-linear segments, and match generation limits.
- Match thermal **active-power** limits, angle-difference limits, shunt active
  withdrawals, fixed HVDC injections and any caller-supplied constraints.
- Match preprocessing: zero-impedance handling, three-winding lowering,
  reference angles, missing ratings and unconstrained angle windows.
  Tellegen's network path applies PowerIO's PowerModels ±60° (1.0472 rad) pad
  and may synthesize an unrated thermal limit over it; that is not equivalent
  to an unlimited MATPOWER branch.
- First check primal residuals and solver status, then compare objective using
  an explicit numerical tolerance. Equal objective does not imply unique
  dispatch or prices. Compare dispatch only when uniqueness is established,
  and duals only for a nondegenerate active set, in matching units and signs.

The selector changes neither thermal ratings nor voltage/reactive constraints.
DC models omit the latter. A user wanting an AC-operable dispatch should replay
it with AC power flow and inspect voltages, reactive generation and apparent
power at **both** branch ends. A locally solved AC OPF is a feasible local
reference, not a certified global optimum.

<a id="dc-compatibility-selecting-and-retaining-a-variant"></a>

### Selecting and retaining a variant

The browser's **Calculation → DC variant** control validates the common
calculation settings and builds a replacement study. If DC OPF succeeds, the
browser updates the displayed result and sensitivities. If it fails, the
previous result stays on screen. An imported typed instance owns
its convention; its selector is read-only. A nondefault variant cannot fall
back silently to the legacy-only HTTP calculation service.

The same stable token works in CLI/Python JSON requests and `solveModule`:

```json
{
  "formulation": "dcopf",
  "branch_susceptance_formula": "series_susceptance_no_phase_shift"
}
```

It also applies to `dcpf`. Other formulations reject this option. Omission on a
network preserves the legacy default; omission on a typed instance inherits
its convention. A matching explicit request is accepted; a conflict is an error.
The common settings API accepts the same token in
`overrides.branch_susceptance_formula` for `dcopf` and `dcpf`. Its default is
`null`, meaning inherit the input convention. The shared `@tellegen/svelte/webmcp`
adapter uses accepted settings for previews, sensitivities and exact updates.
Saved studies retain the convention together with their other calculation settings.

Every new DC result reports the resolved `branch_susceptance_formula`.

```ts
const study = await createStudy(moduleJson, 'dcopf', {
  branch_susceptance_formula: 'tap_adjusted_reactance'
});
```

Rust offers `Study::new_with_options` and `Study::from_module_with_options`
with `StudyOptions`. Durable `CreateStudy` requests accept the same optional
field. Saved instances, solutions and study sessions retain the choice;
network-only exports intentionally contain network data without solver options.
The original constructors retain their behavior.

`SeriesAdmittance(Susceptance)` sensitivities remain derivatives with respect
to raw series `b`, holding raw `g` and transformer settings fixed. Tellegen
applies the selected coefficient's chain rule to both the matrix and its phase
injection. This does not introduce transformer-tap sensitivities.

<a id="dc-compatibility-engineering-basis-and-evidence"></a>

### Engineering basis and evidence

Ignoring resistance (`1/x`) and ignoring conductance (`x/(r²+x²)`) are distinct
conventional approximations. Transformer ratios and phase shifts are further
choices. At unit bus voltage magnitudes and effective angle difference zero,
the full complex transformer model has active-flow angle derivative
`x/((r²+x²)τ)`. That local derivative justifies the tap-adjusted series option;
it does not establish that it predicts every network's AC flows best.
At general operating voltages, let `ρ = vf vt`, `δ = Δθ − φ`, and
`g = r/(r²+x²)`. The from-end derivative is
`ρ(k cos δ + g sin δ)/τ`; the symmetric-transfer derivative is
`ρ k cos δ/τ`. The simplified `ρk/τ` slope assumes `δ=0`.

- [PowerModels formulation details](https://lanl-ansi.github.io/PowerModels.jl/stable/formulation-details/)
  and [v0.19.9 DC implementations](https://github.com/lanl-ansi/PowerModels.jl/blob/v0.19.9/src/form/dcp.jl).
- [MATPOWER DC modeling](https://matpower.app/manual/matpower/DCModeling.html)
  and [PGLib v23.07 baselines](https://github.com/power-grid-lib/pglib-opf/blob/v23.07/BASELINE.md).
- Stott, Jardim and Alsaç, [DC Power Flow Revisited (2009)](https://doi.org/10.1109/TPWRS.2009.2021235).
- Taheri and Molzahn, [Optimizing Parameters of the DC Power Flow (2024)](https://arxiv.org/abs/2310.00447).

The reproducible harness in
[`validation/dc-variants`](https://github.com/eigenergy/tellegen/tree/main/validation/dc-variants)
pins the Julia environment, identifies built-in versus custom models, checks
residuals before objectives, records input hashes, and reports AC failures and
constraint violations. Its small strictly convex congested case is also an
offline Rust regression fixture. See [validation](validation.md) for the wider
solver qualification and its limits.

The recorded small and 300-bus comparisons agree with PowerModels across all
five options. The 13,659-bus stress case still shows numerical discrepancies:
matching DCP equations does **not** currently guarantee PGLib objective parity
on that case. Tellegen's existing `optimal` status also includes Clarabel's
reduced-accuracy termination. Scenario metrics preserve Clarabel's native `Solved` or `AlmostSolved` termination. The CATS siting oracle also records the dual cost and absolute primal–dual gap. Inspect those quantities and the residuals when comparing close costs.
The harness README records the objective gaps, residuals and AC convergence
failures; this change does not retune the solver or change its status mapping.

## Multiconductor OPF result conventions

The canonical solution carries two generator columns. `generator_active_powers()`
uses terminal-map order, including the neutral, and injection-positive terminal
powers. `generator_coil_active_powers()` (PowerIO 0.12.3 and later) is the
generation-positive active dispatch of each coil in watts: generators in table
order, and each generator's coils in the order of its `p_min`, `p_max` and
`cost` entries. A WYE generator has one coil per phase terminal in terminal-map
order and no neutral entry; a three-terminal DELTA generator has coils from
terminal 1 to 2, 2 to 3 and 3 to 1. The detailed report also carries each
coil's positive and negative terminal IDs and its complex power in
`devices[].coil_power_va`. Use the coil values for generator cost and coil
bounds. For a DELTA device or a nonzero neutral voltage, coil and terminal
powers differ. The terminal column keeps its existing meaning.

Canonical active/reactive mismatches are measured in MW/MVAr. The detailed
report separately checks current balance, voltage equations, device power,
limits and the objective. Both successful POUNCE stopping levels must pass
those checks; an acceptable-level stop also carries an explicit diagnostic.
At tiny or zero dispatch, an absolute power-equation tolerance does not
establish relative power-factor accuracy, and the report says so.

OPF requires phase-only DELTA maps and rejects unsupported terminal roles
before solving. Power flow supports a broader set of two-terminal connections.
The [formulation review and independent OpenDSS comparisons](https://github.com/eigenergy/tellegen/tree/main/validation/evidence/mc-opf-review)
describe these contracts and the tested cases.

The numerical review is complete. [Issue #338](https://github.com/eigenergy/tellegen/issues/338)
remains open for a canonical per-coil dispatch representation and phase-neutral
DELTA support; those changes are not part of this patch. Saved report versions
6, 7 and 8 are checked under their original rank rules before upgrade to
the current rank audit, and altered rank claims are rejected. Report versions are
separate from package versions.

## Optimal transmission switching

The native `ots` feature runs LACOTS, DCOTS and nonlinear ACOTS on a
PowerIO `AcOtsInstance`. Its branch table supplies the physical row identities,
initial statuses and switching costs. The solver visits combinations of
switchable rows in increasing order of the number of changes. PowerIO checks
the open-line budget and islanding policy and fixes each accepted topology.
Initially open lines can close when the instance selects them. Fixed lines
retain their status. A switching cost enters the objective when the instance
selects that term.

For LACOTS, let $u_i=|V_i|-1$ and measure angles in radians. For either
terminal of a closed branch, Tellegen uses the flat-point complex power and
the polar derivatives from PowerIO's pi model,

$$
S_{ij}^{\mathrm{lac}}=S_{ij}(\mathbf 1,\mathbf 0)
+J_{ij}(\mathbf 1,\mathbf 0)
[\theta_i,u_i,\theta_j,u_j]^\top.
$$

The affine offset matters for taps, phase shifts and terminal charging.
At bus $i$ the shunt draws $(g_i-jb_i)(1+2u_i)$. Summing terminal powers
for a network of series elements with unit taps gives the bus blocks
$[G,-B;-B,-G]$ acting on $[u;\theta]$.
Clarabel enforces active and reactive balance. Both ends of each rated
branch satisfy $\lVert(P,Q)\rVert_2\le S_{\max}$.
A stated terminal current limit imposes
$\lVert(P,Q)\rVert_2\le I_{\max}(1+u_i)$ at that end.
The voltage, generator and angle bounds come from the fixed instance.


DCOTS uses MATPOWER's tap-adjusted reactance and phase shift,
$P_{ij}=(\theta_i-\theta_j-\phi_{ij})/(x_{ij}\tau_{ij})$, at unit
voltage. Both approximations retain convex quadratic or convex piecewise
linear generation costs. ACOTS runs Tellegen's polar AC OPF on each legal
topology and returns the lowest-cost validated local solution it found.
The search is useful for small switching budgets. With $k$ switchable rows
and budget $b$ it visits up to $\sum_{j=0}^b {k\choose j}$ status vectors.
The output records whether the search exhausted them. A local nonlinear
failure leaves that topology unresolved.

`restore_ac` replays the chosen dispatch against $S=V\overline{YV}$,
holds the branch statuses and all loads fixed, and starts nonlinear AC OPF
from the predicted dispatch. For a DC plan the replay uses unit voltage and
scheduled reactive generation. If nonlinear AC OPF fails from the predicted dispatch, it retries once from
the case’s initial point. A successful restoration carries the PowerIO
`AcOtsSolution`, active and reactive mismatch in physical units, and
$\sum_g |P_g^{\mathrm{AC}}-P_g^{\mathrm{plan}}|$ in MW. The AC OPF calculation
checks generation and bus bounds, angle differences and terminal ratings.
Voltage-dependent loads, storage dispatch and terminal ratings on a folded
self-loop are outside the supported AC model.

Run the comparison from the repository root.

```sh
cargo run --locked -p tellegen-cli --features ots -- ots-compare \
  crates/tellegen/tests/data/dc_variants/case3_variants.m --max-switched 1
```

The command reads a network case or a stored `.pio.json` instance and prints
JSON. A network allows any number of switching actions. A typed OTS input
keeps its own budget unless `--max-switched` overrides it. The default
`--topology-limit 1000` counts visited status vectors, including policy
rejections. Each model reports its own search time. The restoration record
gives its elapsed time and the recovered dispatch. `--time-limit SECONDS`
bounds each model's search and its restoration together; a search that runs
out reports `stopped` with its incumbent. `--max-iterations N` bounds each AC
solve, and an ACOTS dispatch that runs out is counted in `failed`. Rust
callers can use `tellegen::ots::{solve_ots, restore_ac}` directly, or
`solve_ots_controlled` and `restore_ac_controlled` with a `SolveControl` and
`SolverSettings`. The observer receives a `topology k` phase before dispatch
and each AC solve's phases and iterations. A stop before dispatch or during
an interrupted AC solve leaves that topology out of `visited`. The independent
AC checks retain their 1e-6 per unit tolerance for balance and equipment limits.
