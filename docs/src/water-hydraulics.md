# Solve a hydraulic network

The internal `tellegen-water` crate reads PowerIO water networks in SI units.
It is a separate workspace member. Electrical calculations do not load it.
Run the hydraulic test cases with `cargo test --locked -p tellegen-water`.
Add `--features pounce` for nonlinear models and scheduling.

## Check a simulation

In the viewer, leave **Time limit (s)** blank to run without a deadline.
A positive limit applies to each simulation or pump schedule, including
worker startup and any concurrent lower bound. **Stop** keeps completed
simulation instants. A stopped schedule has no dispatch or cost. If only
the bound times out, the finished schedule remains available.

Use `simulate` for extended periods. Each step gives elapsed seconds, heads
in m and signed link flows in m³/s. The node and link lists identify the
entries in every step. To compute a volume, multiply the flow by the time
to the **next** step. A terminal sample adds no volume. The step can end
early at a tank limit, a control action or a pattern boundary.

When a junction loses its hydraulic reference, GGA lists its node index in
that step’s `undefined_heads`. Skip its head and pressure until it reconnects.
The simulation ignores pressure controls at that junction while isolated.
The notes identify disconnected junctions with unmet demand.

- `InstantMethod::Gga` uses the global gradient algorithm and hydraulic
  status checks. Choose it to test that method alone.
- `Content` uses the convex content model and a Newton correction for
  fixed controls. Active pressure and flow set points require another method.
- `Nc` uses the nonlinear hydraulic equations on POUNCE.
- `Automatic` starts with GGA and can fall back to content and then NC.
  Inspect each step's solver, the control events and the simulation notes.

Check the last time, stop flag and notes before using a series. A truncated
series covers only the completed instants. Review `max_tank_residual` in
m³ for the volume affected by rounding at a tank limit or by overflow.
The model assumes demand-driven service. A low-pressure result can still
meet every specified withdrawal mathematically. Check service pressures
explicitly. Inspect unsupported rule controls before relying on a schedule.

## Stop a run

Use `simulate_controlled`, `solve_water_flow_nlp_controlled`,
`optimize_pump_energy_controlled` or `optimize_pump_schedule_controlled` with
`tellegen_water::SolveControl`. Set `with_stop` to a shared atomic flag or
return `Flow::Stop` from the observer. A time limit covers the whole run.
Checkpoints and the iteration budget cover POUNCE across attempts, stages,
efficiency refits and instants. Iteration zero evaluates each starting point.
GGA and content solves poll between instants and control adjustments.

Only `WaterOutcome::Solved` carries a finished result. A stopped simulation
can include completed instants. Check their time stamps and physical
residuals individually. `WaterStopped.max_violation` is the latest available
POUNCE primal infeasibility on scaled rows. The driver has no checked
physical point to return for an interrupted optimization. Its
`response` and `feasible` fields are null, even for a small residual.

The separate WASI asset advertises these controls through
`tellegen_water_control_version() == 1`. Pass a `control` object to
`simulate`, `energy` or `schedule` to receive a solved or stopped outcome.
Omit it to keep the original result and progress formats.

## Evaluate a pump schedule

`optimize_pump_schedule` optimizes continuous speed ratios over hydraulic
periods. By default the schedule ends at the network duration. An 83-minute
run with hourly steps uses a 60-minute period and a 23-minute period.
Use each period’s `duration` in seconds to compute energy and volume.
Set `periods` to request an explicit number of full steps.

Each period uses the demand, pattern values, prices and timed controls
in force at its start. Events within a period do not split the schedule.
Scheduling skips pressure and tank-level switches on every link, including
fixed-speed pumps, and ignores `[RULES]`. Simulate to check these events.

Set speed bounds and pressure floors. Use `EfficiencyModel::Network` for
the file's pump efficiency curves or global efficiency (default 75%).
`EnergyPrices::Network` selects the file's prices per kWh independently.
A nonzero `DEMAND CHARGE` requires peak power pricing, which the schedule
and its bound cannot model. Choose `Unit` or `PerPeriod` to supply a
different objective.

Use `tanks_recover` to require each terminal level to reach at least its
starting level. Reservoir costs use currency per m³. Use one currency
throughout.

On a large network (800 junctions, tanks, reservoirs and links or more), NC
first simulates the horizon. Each selected pump runs at its nominal speed and
drops to its minimum while the tank it fills is nearer full than its starting
level. The solve then varies speeds but keeps every pump and valve open, idle
or throttling as simulated, so another pattern may cost less. It replays the
answer at the chosen speeds, and reports the replayed flows and heads. Tank
levels and pressures can miss a limit by up to 1 cm. A replay that leaves
demand without a source, or needs flow a tank at its limit would stop, is
refused. The solution's `stage` then reads `simulated states`. If this finds
no schedule, the solve on every state follows and can take much longer.

A pressure floor above the highest head a junction's sources and pumps can
give stops the solve and names the junction. Set `floor_at_demand_only`
to keep `min_pressure` only at junctions with an emitter or drawing demand at
the instant solved, since pump suctions and mains on high ground often cannot
meet it. An entry in `pressure_overrides` applies either way.

NC uses signed flows. NCD separates flow directions and enforces
complementarity. Both give local solutions. Check the flow and head
residuals, the tank trajectory, valve states, pump work and efficiency
at the solved flows. Replay the proposed controls at hydraulic events
before using a schedule. A pump at zero flow delivers zero hydraulic power.

Compare a bound from `pump_schedule_lower_bound` only for the same
network, horizon, controls, efficiencies and costs. The relaxation drops
discrete restrictions. Its solution can violate the original hydraulic
laws. A failed solve or an unsupported bound leaves feasibility unresolved.
