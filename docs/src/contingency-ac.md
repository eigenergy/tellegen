# Build an AC contingency model

Use `ac::AcModel::from_module(&module, &options)` to keep the import
diagnostics. Use `AcModel::from_network` for a balanced network or
`AcModel::from_dc(dc.n_source_buses, dc)` to reuse its prepared bus,
branch and generator order. Read the diagnostic list on `model.dc`.

The AC model retains both ends of each branch, shunts and voltage-dependent
loads in per unit on `model.dc.base_mva`. For a ZIP load, evaluate its
three coefficients as `p + i * vm + z * vm * vm` at the operating voltage.
Angles are radians. An exponential load has no ZIP representation here.
An HVDC terminal contributes once, either as a prepared generator or via
the fixed injections of a supplied PowerIO instance.

The first `model.gens.online` generator rows align with the DC dispatch.
Offline machines follow in source order. A PV machine can hold the
voltage at a remote bus. Machines regulating a group of retained ties
share a single voltage equation.

## Check an operating point

Call `PfOptions::validate()` before solving. Set `tolerance` to a finite,
positive number. The stopping error is the largest active or reactive
mismatch in per unit, held voltage error in per unit, or fixed angle
error in radians. Scaling used in the sparse solve leaves this norm
unchanged. With `max_iterations = 0`, the solver checks the initial
voltages without a Newton step. Changes to the control equations can
restart the step budget. The total counts attempted updates across
those segments, including steps taken before a rejected device change.

A generator at a reactive limit gives up its voltage equation. With
`QLimits::AfterMismatch`, an early threshold delays switching until the
mismatch falls below the threshold. The final limit check still runs.
`QLimits::Ignore` leaves generators unconstrained. Tap, phase shifter
and switched shunt adjustments each follow their own control setting.

`Slack::Distributed` shares the active imbalance in proportion to unused
headroom or downward room at participating machines. A `SlackLimit`
result indicates insufficient room. Check control caps separately when
the equations converge. A frozen device can remain outside its band.

## Read one-sided reactive limits

The optional `at_limits` and `beyond_limits` arrays in an AC detail
contain reactive power in MVAr. Every row supplies `bus`, `limit`,
`q_mvar`, `q_min_mvar` and `q_max_mvar`. Both bound keys are required.
For `limit = "max"`, only `q_min_mvar` can be null. For `limit = "min"`,
only `q_max_mvar` can be null. A null represents an unbounded opposite
side, which Rust restores as negative or positive infinity respectively.
A numeric zero is a finite bound.

## Screen AC outages

Each case starts with the base dispatch and control positions. A named
case can remove branches, generators and shunts, return an offline generator
and change constant power, current and impedance loads. The net demand
dropped with an island includes the edits evaluated at the solved base
voltage. Only newly disconnected physical buses count toward system loss.
The internal star point of a three-winding transformer has a separate count.

Power loading uses the larger terminal MVA. Current loading first divides
each terminal MVA by its own per-unit voltage. A three-winding leg uses
its physical terminal alone. On an interface a positive coefficient selects
real power entering the from end and a negative coefficient selects real
power entering the to end. The magnitude scales the selected reading.
This convention retains real losses.

A missing rating leaves the flow unbounded. An explicit zero is a binding
limit with a tolerance of 0.000001 MW or MVA and no loading multiple.
Set rating overrides in per unit. Supply one value per prepared branch
for each of A, B and C. Use positive infinity for an unbounded rating.

Check the outage status before reading voltages and loadings. A case
skipped by the DC prefilter has no AC mismatch, voltage extrema or settled
controls. A DC violation still triggers an AC solve when its loading
ratio overflows. A solved case can still report capped or frozen controls.

## Check a single AC result

Use `outage_brute_force` for one branch or `case_brute_force` for a named
case. Both start from the solved base controls and dispatch. They rebuild
the admittance matrix, find the reference component by traversing closed
equipment and solve the AC equations without a cached factor. They share
the sweep's terminal models and Newton equations.

```rust
# extern crate tellegen;
# extern crate powerio;
use powerio::BalancedNetwork;
use tellegen::contingency::{ac::{AcScreenOptions, AcScreener}, engine::BranchKey, Basis};

fn check_first(grid: &BalancedNetwork) -> Result<(), tellegen::EngineError> {
    let options = AcScreenOptions::default();
    let screen = AcScreener::from_network(grid, Basis::Setpoints, &options.pf)?;
    let key = BranchKey::Row(1);
    let detail = screen.outage_detail(&key, &options)?;
    let rebuilt = screen.outage_brute_force(&key, &options)?;
    assert_eq!(detail.result.status, rebuilt.result.status);
    Ok(())
}
```

Sweep branch rows start at one. Named case positions start at zero and
include unresolved cases. After checking status, compare disconnected
buses, control moves, voltages and power at each surviving terminal.
A failed solve retains its finite mismatch when available and leaves
the flow and voltage tables empty.
