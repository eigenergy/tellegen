# Distribution dispatch

Enable the experimental Rust feature `tellegen/distribution-opf` to prepare a
multiconductor dispatch. It includes the optional nonlinear solver. The default
build leaves it disabled.

`distribution_opf::instance_from_module` accepts a PowerIO multiconductor
network, power flow instance or optimal power flow instance. Call
`DispatchPlan::inventory` to identify each generator and inverter by its
device kind, name and zero-based channel. Each row lists the actual terminals
of that channel. A delta connection uses a pair of terminals.

`DispatchPlan::new` makes an independent study copy. Choose the channels
that can change and provide lower and upper bounds in W and var for each.
Equal values fix that quantity, including a zero bound. All other channels
keep their baseline injections. The baseline uses stated generator powers.
For an inverter, available active power is split in proportion to its apparent
power ratings, with zero reactive power. Missing available power starts at zero.
Requested bounds must respect equipment capabilities. The study preserves
current and apparent power limits alongside the new dispatch bounds.

The automatic objective uses stated energy costs when present. Otherwise it
minimizes net source import in kW, allowing negative values for export.
Choosing the cost objective explicitly requires a stated cost. Choosing source
import gives each source unit weight and clears device costs on the study copy.

## Check a fixed dispatch

Pass the complete list of channel injections to `DispatchPlan::ac_check`.
Use `baseline()` for the starting point. The check replaces each injection
with an equal negative constant-power withdrawal on its original connection.
It keeps voltage-dependent loads and disables the optional low-voltage
regularization that could change fixed powers.

The check uses multiconductor power flow. On feeders with closed ideal switches,
it solves the current-voltage equations with a fixed dispatch, without the
optional optimization bounds. The result identifies this alternative as
`fixed_ivr`. Both methods supply complex bus voltages and the flows into each
line end. The sum of the two active powers gives that line's real loss.
Convergence alone says nothing about equipment limits.

`Point::as_start` transfers complete measured voltage phasors to a matching
instance, in bus and terminal order. A stale terminal map or a point missing
angles fails validation.
