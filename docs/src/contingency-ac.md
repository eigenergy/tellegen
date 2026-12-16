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
