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
