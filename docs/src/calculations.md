# Choose a calculation

Use **power flow** to check a dispatch you specify. Use **optimal power
flow (OPF)** to find a dispatch subject to constraints. A calculation
can converge with equipment outside its ratings if the model calculates
flows without enforcing those ratings.

Open **Calculation** above the network. On a phone, open **Network**.
An individual file can start its default calculation as soon as it
opens. Check the calculation name and result in **Network**. A stored
problem instance fixes the calculation. A case opened from a folder or
ZIP waits for you to run it.

## Balanced transmission networks

| Question | Choose | Check in the result |
| --- | --- | --- |
| Can I meet demand at lower cost with a different dispatch? | **DC OPF** | Generation cost, active power in MW, binding constraints and locational marginal prices (LMPs) |
| Are bus voltages and branch loadings within limits at the scheduled generation? | **AC power flow** | Voltage magnitude in per unit (pu), reactive power in MVAr, losses and branch loading |
| How does an AC relaxation compare with a feasible dispatch? | **Relaxed AC OPF** | Objective and relaxed voltages. Check [the relaxation assumptions](formulations.md#conic-socwr-jabr) before treating the objective as a bound |
| Can I optimize a dispatch while modeling losses, reactive power and voltage limits? | **AC OPF** | Convergence, constraint residuals, objective and the local operating point. The browser loads this experimental solver separately |

The DC approximation omits losses and fixes voltage magnitudes. A DC
dispatch can violate AC limits. AC power flow uses the case’s generation
setpoints, with balancing by the reference machine and adjustments allowed
by the model. Check the dispatch before comparing a power flow with an
optimization. Changing calculation alone does not transfer an optimized
dispatch to the case’s generator setpoints.

The balanced AC calculation uses the larger **apparent power** at
the two terminals to check an MVA rating. Current depends on voltage.
On consistent per-unit bases, 0.98 pu apparent power at 0.95 pu voltage
corresponds to 0.98 / 0.95 ≈ 1.032 pu current. See
[branch readings](read-network.md#follow-the-power).

An AC OPF solve can reach a local optimum. A relaxation can admit points
that violate the original AC equations. To compare two cost figures,
match loads, generator costs, in-service equipment and active constraints
first. Cases with a feasibility or loss objective need their own
interpretation. See [model equations](formulations.md) and
[validation](validation.md).

## Check the run

Open **Details** in **Network**. Check the calculation, its status, and
any omitted equipment or islands before relying on the numbers. A
previous result can remain on screen while a new calculation starts or
after a cancellation. Read its label and settings before exporting.
For a local DC OPF case, **File → Save solution** requires a current
solution. Leave contingency inspection to save the base solution.

- **Unavailable** can mean the host lacks a solver, an input model is
  unsupported, or an edit does not apply. A line rating edit, for
  example, must be reset before switching to AC power flow.
- **Infeasible** means the solver reports no point satisfying the stated
  model and bounds. Check loads, available generation and ratings.
- **Did not converge** means the solver failed to establish a solution.
  Check input data, islands, initial voltages and
  [calculation settings](settings.md). This alone does not prove
  infeasibility.

## Other engineering questions

For a feeder with phase and neutral conductors, use
[distribution power flow](multiconductor-pf.md). To study an outage, run
[contingency analysis](contingency.md). To follow a disturbance in time,
start with a case and its [dynamic models](dynamics.md).
