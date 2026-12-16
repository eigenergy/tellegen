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
