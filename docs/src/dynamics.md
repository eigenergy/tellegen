# Dynamic simulation

<a id="dynamics-in-the-app"></a>

Enable **Experimental features** in [Settings](settings.md). Open
**Dynamics** to examine voltages, rotor angles and frequency after
a fault, trip or load step. A [root mean square (RMS) simulation](#rms)
starts from an AC power flow. It uses the original case, without
steady-state demand or rating edits. Check **Edits ignored** if you
have been changing the case.

## Trip a generator in WECC 240

1. In [Examples](https://tellegen.dev/?examples), select **WECC 240**.
   You can also choose **Open WECC 240 demo** in **Dynamics**. The
   browser loads the network, dynamic models and bus coordinates.
   [Credits](https://tellegen.dev/credits/) lists the sources and licenses.
2. Wait for **Starts settled** to read **Yes**. In **Event**, choose
   **Trip Palo Verde unit**. The simulation disconnects generator N at
   bus 1431 at 1.0 s. Keep the 20 s duration and 5 ms integration step.
3. Choose **Run simulation**. In **Frequency**, follow the center of
   inertia through the trip. Find its minimum, then compare the final
   value with 60 Hz. The example should read **Stable**.
4. Check **Matches reference**. **Yes** means the network, events,
   step, duration and model options match the published configuration.
   For numerical differences from PowerSimulationsDynamics.jl 0.16.2,
   see the [reference comparisons](benchmark-results.md#rms-validation).

The four WECC events use the validation study’s load values, constant
impedance loads, the exact low-voltage load law and its choices for
renewable low-voltage gain, saturation and converter ramp. They disable
reactive limits at initialization. Changing the setup can change the
response. Removing all events restores the preceding simulation options.

## Opening a dynamic case

Drop a balanced case and its PSS/E `.dyr` file together. Add coordinates
to place it geographically. With a case open, choose **Open .dyr file**
or drop a `.dyr` to attach or replace its models. A `.txt` file containing
DYR records also works.

Check the machine and renewable plant counts. **Starts settled** checks
a 2 s simulation with no events. A maximum speed drift above 10⁻⁶ pu
can affect the response to the first event. Use **Show in Log** to
review the input and model notes before interpreting a run.

## Events

Select a bus or branch. Choose an action for the equipment in **Network**.

| Selection | Action | Event |
| --- | --- | --- |
| Bus | **Apply a fault here** | Three-phase fault with a default reactance of 0.0001 pu |
| Bus with load | **Change load** | Change the load by the entered percentage |
| Bus with units | **Trip** | Disconnect the chosen generator |
| Branch | **Trip circuit** | Open the selected circuit |
| Branch | **Fault on this line** | Apply a fault 1% from the chosen end and clear it by opening both ends |

Add up to 16 events. Each starts at 1 s by default. Edit **Start** in
seconds and **Clear after** in cycles. Six cycles last 100 ms at 60 Hz
and 120 ms at 50 Hz. For parallel lines, check the circuit ID.

## Running

Set **Duration**, **Step** and **Loads** in **Options**. Simulations
can last up to 120 s. Choose a step of 1, 2.5 or 5 ms. **Advanced**
sets low-voltage load behavior, reactive limits at initialization,
renewable plant treatment and the reference model options.
**Run simulation** (Ctrl/Cmd+Enter) starts a worker. **Stop** ends
the run and leaves the steady-state result intact.

## Reading the result

- **Map** colors show voltage magnitude. Rings at generators show speed
  relative to nominal. Use the geographic map for simulation overlays.
- **Playback** speed changes how quickly you see the samples. The
  integration step stays fixed. Focus the timeline and use Space to
  play or pause. Step with the arrow keys or hold Shift to step 100 ms.
  Jump between events with `[` and `]`. **Slow at events** plays the
  interval around each event at a quarter of normal speed.
- **Traces** show frequency, rotor angles relative to the center of
  inertia, bus voltages and loads. Select a trace to pin it and locate
  the bus. Drag to zoom. **Show as table** samples up to six traces
  every 0.5 s. A short fault can fall between table rows.
- **Stable** can still carry a voltage concern. **Unstable** identifies
  loss of synchronism or island runaway. **Not settled** means the
  response has yet to settle by the end of the run. For **Failed**,
  inspect **Details** for the solver message.

Tellegen’s [screening criteria](#rms-screening) use
`tellegen-rms-screening-1`. A planning assessment against TPL-001 or
WECC criteria requires separate checks. The model omits protection,
underfrequency load shedding and motor loads.

## Experimental tools

The same **Experimental features** preference enables two additional
tools when the engine supports them.

- With a prepared case, open **Modes → Compute modes** for
  [small-signal analysis](#rms-linear-analysis). The plot shows
  frequency in Hz against damping ratio, with vertical guides at 5%
  and 10%. Oscillatory modes above 0.05 Hz with finite damping appear
  on the plot. Damping at or above 30% appears at the right edge.
  **Unstable modes** also counts real and slower modes and counts each
  conjugate pair once. **Lowest damping** covers only plotted modes.
  The table lists up to 12 in order of increasing damping. The dense
  calculation can take several minutes in a browser. Use **Stop** to end it.
- For a local case without dynamic data, choose **Generator type** and
  **Add dynamic data**. The generated parameters describe typical
  equipment. Use measured or verified machine data for a specific plant.

## Agents

The WebMCP tool `simulate_dynamics` runs a simulation and returns the
screening result and measurements. See [WebMCP](webmcp.md).

<a id="rms"></a>

<a id="rms-rms-dynamic-simulation"></a>

## RMS dynamic simulation

`tellegen::rms` simulates electromechanical (RMS, phasor-domain) dynamics. A
PSS/E `.raw` case is paired with its `.dyr` dynamic data; PowerIO reads the
`.dyr` records through typed PSS/E schemas and links them to the case's
generators; tellegen initializes every machine from the AC power flow,
integrates the network and device equations, applies events, and records the
trajectories.

<a id="rms-the-boundary"></a>

### The boundary

| Layer | Owns |
|---|---|
| **PowerIO** | `.dyr` parsing (loss-preserving), typed model views (`typed_model`), PSS/E machine and circuit ids, `ZSORCE`, linking records to generators (`DynamicStudy::machines()`) |
| **tellegen** (`tellegen::rms`) | model equations, initialization, the DAE integrator, events, small-signal analysis, live sessions, the JSON front door (`simulate_module_json`, `inspect_module_json`) |

A `.dyr` file is attached to a case explicitly; nothing reads one implicitly.

<a id="rms-cargo-features"></a>

### Cargo features

Neither is a default feature of the `tellegen` crate.

- `rms` (implies `sensitivity`): the engine, its initialization from the AC
  power flow, the integrator, the models validated against
  PowerSimulationsDynamics.jl, events and recording, and the JSON front door
  (`simulate_module_json`, `inspect_module_json`).
- `rms-experimental` (implies `rms`): the less validated product layer:
  controller block graphs (`RmsSimulation::with_models`), small-signal analysis
  (`RmsRequest::small_signal`, `linear_analysis`), live sessions, checkpoints
  and replay, packed result buffers, DYR parameter editing, the model library
  and dynamize, and `tellegen::case_edit`. Without it a request for
  small-signal analysis or checkpoints is noted in the result and skipped.
  The request and result types have the same fields under both features
  (`RecordSpec::checkpoint_step`, `RmsResult::checkpoints`), so turning on
  `rms-experimental` breaks no code written against `rms`.
  Small-signal analysis (a dense `O(n³)` eigensolve) runs only when a request
  asks for it (`small_signal` is false by default).

Julia is not a dependency. PowerSimulationsDynamics.jl is the reference the
equations are translated from (BSD-3, see
[third-party notices](third-party-notices.md)) and the validation reference
([RMS validation](benchmark-results.md#rms-validation)).

<a id="rms-models"></a>

### Models

| Role | PSS/E models |
|---|---|
| Machine | `GENCLS`, `GENROU`, `GENROE`, `GENSAL`, `GENSAE` |
| Exciter | `SEXS`, `ESAC1A`, `EXST1` |
| Governor | `TGOV1`, `GAST`, `HYGOV` |
| Stabilizer | `IEEEST` |
| Renewable plant | `REGCA1` + `REECB1` + `REPCA1` (WECC generic converter, electrical and plant control) |
| Loads | each load's static law (constant power, ZIP, exponential), or one law for every bus |

`RmsSimulation::with_options` (with graphs, `with_models_and_options`) takes `RmsOptions`, fixed for that simulation
only: whether renewable plants are simulated (the default) or held at their
power flow output, whether the initialization enforces reactive limits (the
default), the loads' low-voltage behaviour, PowerSimulationsDynamics.jl
0.16.2's low-voltage gain and saturation in place of the PSS/E ones (for
comparing with that tool), and whether step matrices are factorized by blocks
(the default) or as one sparse LU.

<a id="rms-initialization"></a>

#### Initialization

The initialization starts from the static study's AC power flow, with the
generators' reactive limits enforced (PV→PQ switching), so the dynamic run
starts where the static study is. A generator bus released at a limit starts
there, its voltage off the setpoint; the notes name each such bus with its
reactive power and the voltage difference. `RmsOptions::reactive_limits =
false` holds every generator at its setpoint whatever reactive power that
takes, as PowerSimulationsDynamics.jl does; the notes then name each bus whose
reactive generation exceeds its limits, and by how much. A generator that
regulates a remote bus holds its terminal at the case's voltage instead (the
static AC power flow refuses remote regulation). Each machine is then solved
for its states and references so every derivative vanishes and it injects its
power flow current: `‖f(x0)‖∞` is below 1e-8 on every shipped case
(`RmsSimulation::initial_residual`). The exciter and governor steady states
are checked against their limits, as PowerSimulationsDynamics.jl does at
initialization. SEXS's field voltage and ESAC1A's regulator voltage `VA` are
their non-windup lags' states clamped to `EMIN`/`EMAX` (`VAMIN`/`VAMAX`), as in
PSS/E, so a step that carries the state past a limit does not pass the
overshoot on (PowerSimulationsDynamics.jl applies the state itself). A
dispatch that needs one beyond its limits still rests there, as in
PowerSimulationsDynamics.jl (the non-windup lag holds a state it is pushing
further out): that unit's clamp is widened to its starting value, and a note
names the unit, the limit and the value. With `TE = 0` (`TA = 0`) the lag is
algebraic and cannot rest past its limit, so that breach fails as below. No steady state exists when the
dispatch needs ESAC1A's `VR` beyond `VRMIN`/`VRMAX`, EXST1's voltage error
beyond `VIMIN`/`VIMAX` or its field voltage beyond `VT×VRMIN − KC×Ifd`/`VT×VRMAX − KC×Ifd`, a TGOV1 or GAST
valve beyond `VMIN`/`VMAX`, GAST power above `AT`, or a HYGOV gate beyond
`GMIN`/`GMAX`. Then the initialization fails with an error that names the unit,
the limit and the value.

<a id="rms-loads"></a>

#### Loads

With `LoadModel::PowerFlow` (the default) each load keeps the law the AC power
flow solved it with: the constant-power part, the ZIP constant-current and
constant-impedance parts, and exponential loads, the decomposition of
`load_voltage`. A part with exponent `γ` and power `P0` at the power flow
voltage `V0` draws `P(V) = P0 (V / V0)^γ` (a ZIP part `c (V / v_nom)^γ` is
`c (V0 / v_nom)^γ (V / V0)^γ`), as the current `I = (P − jQ) V / |V|²`; the
constant-impedance parts enter the admittance matrix. At `t = 0` the loads
draw exactly the power flow demand. `ConstantImpedance`, `ConstantCurrent` and
`ConstantPower` are a global override: the whole bus demand at `V0` follows
that one law (PSS/E `CONL` with all of P and Q in one class).

Below a breakpoint the parts with `γ < 2` (constant power, constant current,
exponential loads with `γ < 2`) draw the constant admittance of their power
there, `P(V) = P(V_b) (V / V_b)²`, as PSS/E converts constant-power loads
below `PQBRAK`: `RmsOptions::low_voltage_load` is `Break { v_break: 0.7 }` by
default (PSS/E's default `PQBRAK`; a bus starting below it breaks at its own
`V0`). The power is continuous at `V_b` and the current falls linearly to zero
with the voltage, where an unconverted constant-power load would draw an
unbounded current. `Exact` keeps every law down to 20 % of `V0` (below that, a
smooth floor keeps the current's direction defined at 0 V), as
PowerSimulationsDynamics.jl does. The power drawn by the loads of each bus is
recorded as `pl:<bus>` and `ql:<bus>`.

Following PowerSystems.jl, a generator without a machine record, or a
`GENCLS` with zero inertia, is a Thevenin source behind its `ZSORCE` (an
infinite bus); a missing exciter holds the field voltage and a missing
governor the mechanical torque. Records of other models are kept and named in
the run's notes, not simulated.

A renewable plant whose unit carries all three of `REGCA1`, `REECB1` and
`REPCA1` is simulated (`rms/renewable.rs`, a translation of
PowerSimulationsDynamics.jl's `RenewableEnergyConverterTypeA`,
`RECurrentControlB` and `Active/ReactiveRenewableControllerAB`, with every
flag combination it implements). Its states, the converter currents, the
REECB1 voltage filter and reactive current state and the REPCA1 filters and
integrators, are recorded as `inv.<state>:<unit>`. Where PowerSimulationsDynamics.jl
0.16.2 departs from the PSS/E definition, tellegen follows PSS/E: the
low-voltage active current gain between `Lvpnt0` and `Lvpnt1`, and `Xc` in the
compensated voltage, the converter ramp limits as rates on the currents, and
the high-voltage reactive current clamp (`Khv`, `Iolim`). A unit
with other inverter records, or without the plant controller, keeps its power
flow output as a constant-current injection; so does a plant whose `REECB1`
or `REPCA1` regulates another bus (`IREG`), which the controllers do not
measure. The notes say which.

Limits in the dynamic data must be ordered (each minimum at most its maximum,
HYGOV's `VELM` not negative, REGCA1's `Zerox` below `Brkpt` and `Lvpnt0`
below `Lvpnt1`): a generator's swapped limits refuse the case with the unit
and parameters named, and a renewable plant's hold the plant with a note.
A renewable plant whose power flow output lies past a controller limit
(REPCA1 `Qmin`/`Qmax` or `Pmin`/`Pmax`, REECB1 `Pmin`/`Pmax`, `Qmin`/`Qmax` or
`Vmin`/`Vmax`, the current limits or the LVPL ceiling), or whose terminal lies
below `Lvpnt1` or above `Volim` with `Khv > 0` so the converter injects another
current than the power flow's, has no steady state there: it is held at its
power flow output, with a note naming the limit and the value.

A controller can also be a block graph (`BlockGraph`: lags with and without
non-windup limits, lead-lags, washouts, second-order filters, PI, integrators,
sums, gains, products, limits), given with `RmsSimulation::with_models` for
one exciter, governor or stabilizer slot of a unit. `template` turns a typed
PSS/E record into the graph of the same model, so a graph starts from a
validated model.

<a id="rms-what-a-run-records"></a>

### What a run records

By default a run records every channel at every output step: two per bus (four
at a bus with load), four per branch and about eight per unit. A request's `record` (`RecordSpec`)
narrows that without coarsening anything:

- `channels`: the watch set, recorded at the full output step (keys such as
  `omega:2178`, or prefixes ending in `:` such as `omega:`). The values are
  bit-identical to a full recording's.
- `frames` with `frame_step`: further channels at their own step, exact
  samples.
- `checkpoint_step`: the full state every so many seconds, with what the
  integrator carries from step to step. `RmsSimulation::replay` runs the same
  request from a checkpoint and records any other channel after the fact: the
  samples are the run's, bit for bit.

A live session (`RmsSimulation::live`) advances on demand and takes events at
its current time; it reproduces a batch run of its event log. It takes the
same watch set (`set_record`) and gives any channel at its current time
(`snapshot`).

<a id="rms-screening"></a>

### Screening

`RmsSimulation::screen(request, result, criteria)` gives a finished run a
verdict against versioned criteria (`ScreeningCriteria`, version 1 by
default; every field can be changed), from the run's own samples. It needs
`omega:`, `delta:`, `vm:` and `va:` recorded (`RecordSpec::display()` records
them) and names any that are missing.

- **Centre of inertia (COI).** Per island, the machines in service weighted
  by `H × MBASE`; a tripped machine leaves the COI from its trip, and each
  island formed by the events is screened on its own COI. An island holding
  a voltage source (an infinite bus) is referred to the source.
- **Pole slip.** A machine whose rotor angle relative to its island's COI
  passes ±180°: *Unstable, loss of synchronism*, naming the unit and time.
- **Island runaway.** An island whose COI speed ends more than 0.05 pu from
  1: *Unstable, island frequency runs away*.
- **Settling.** COI frequency within ±0.01 Hz of its final value and the
  largest angle separation within ±1° over the last 2 s, which must follow
  the last event; otherwise *Inconclusive*.
- **Voltage recovery.** Every live bus at or above 0.8 pu within 1 s of the
  last event; a miss is reported as a voltage concern.
- **Reported figures.** COI frequency nadir and peak, RoCoF over a 0.5 s
  window, the largest `|δ − δ_COI|` (the figure the pole-slip criterion
  reads), the largest angle separation from the first event on (pair, time)
  next to the steady-state separation before it, the first swing (per
  machine, the largest excursion of `δ − δ_COI` from its value before the
  first event up to its first peak after the last event), the lowest unit
  speed and bus frequency, the lowest voltage and the final voltage range.
- **Swing trend.** From the peaks of the separation's distance to its final
  value after the last event, counting only peaks above 0.5° and above 10 %
  of the largest distance (smaller wiggles are numerical): *decaying* or
  *growing* when the last three counted peaks each shrink or grow by more
  than 2 %, *damped out* when the last peak is below that floor and within
  the settling criterion's angle band, *sustained* when three or more peaks
  count, the last among them, without a monotone trend, otherwise
  *undetermined* (too few counted peaks to tell).

`derived_series` gives `coi:omega`, `coi:delta`, `coi:f` and `f:<bus>`, each
bus's frequency estimated as `f0 (ω_ref + (1/ω0) d(va)/dt)` with the
derivative through a 20 ms first-order filter (the PSS/E `FRQ` convention),
held over the sample at each event and below 0.2 pu, and NaN while the bus is
dead.

These are screening criteria chosen by tellegen, not a planning standard.

<a id="rms-in-the-browser"></a>

### In the browser

`tellegen-wasm` exports `RmsCase` (features `rms`, and `rms-experimental` for
modes, default dynamics and DYR parameters): prepared once from a stored
module and DYR text, inspected without a run, checked with a flat run, and run
with the display channels, packed channel-major into one `Float64Array` with
the screening in a JSON head. The bus angles are replaced by the bus
frequencies; a run past 4e6 values records at a coarser output step and says
so. `@tellegen/engine` runs it in a dedicated worker (`openRmsCase`,
`BrowserRmsCase`, see [Engine API Reference](engine-api.md)); the app's
[Dynamics mode](dynamics.md) is built on it.

<a id="rms-linear-analysis"></a>

### Linear analysis

`RmsSimulation::linear_analysis` linearizes `M ẋ = f(x, u)` at the operating
point. Modes are the eigenvalues of `M_d⁻¹ (J_dd − J_da J_aa⁻¹ J_ad)` with
participation factors `|v_ki w_ik|`; algebraic states with an all-zero row and
column in `J_aa` are dropped first, as PowerSimulationsDynamics.jl does.
Frequency responses solve the descriptor system at each frequency, so no
algebraic elimination is needed.

<a id="rms-formulation"></a>

### Formulation

The state is `[Vr; Vi; device states]` with `M ẋ = f(x)`: the bus rows are the
algebraic current balance in rectangular coordinates, each machine works in its
own dq frame, and the control blocks keep their time constants in `M`, so a
zero time constant makes a state algebraic. The reference frame is the speed of
a dynamic machine at the slack bus, or the synchronous frame when a source
holds it. Each step solves the implicit trapezoidal rule with Newton's method
(device Jacobian blocks by forward differences with the step
`1e-7 × max(|x|, 1)` rounded to the step actually taken, the network and load
blocks exactly). The rule is of second order: halving a 4 ms step quarters
the difference to the next finer run (`tests/rms_physics.rs`; on a
single-machine line trip, 3.3e-5 rad of rotor angle from 4 to 2 ms, 8.2e-6
rad from 2 to 1 ms), so the default 2.5 ms step is within about 2e-5 rad of
the converged trajectory there. That holds for a trajectory on which no
limit switches. A limiter, non-windup bound or rectifier that switches inside
a step is not located in time, so through such a switch the error no longer
falls with the step: on a 0.1 s fault at the same unit through half its line
reactance, which drives its exciter to the ceiling, the rotor angle of runs
at 5, 2.5, 1 and 0.5 ms lies 1.4e-4, 8.3e-5, 7.0e-5 and 6.8e-5 rad from a
0.05 ms run, and through a twentieth of it 6.2e-4, 2.4e-4, 1.5e-4 and 1.4e-4
rad (`sexs_field_voltage_never_passes_emax` in `tests/rms_physics.rs`). The step is fixed: there is no local error estimate or step-size
control. A run takes at most 1e7 steps (`t_end / dt`), with `dt ≥ 1e-6` s.
The step matrix is factorized by blocks where every unit is a machine: each
unit's states are eliminated onto its bus by a small dense LU, and a sparse LU
(faer) factorizes the network with a 2 × 2 contribution per unit and the frame
speed as a bordered column; otherwise the whole matrix goes to one sparse LU.
Both solve the same system. A factorization is reused while the step size, the
method and the topology are unchanged. An event is applied at its exact time
and the algebraic variables are re-solved with the differential states held.
The Newton iteration is damped (backtracking on the residual): a step that
does not lower the residual is never taken; the iteration refactorizes, and if
a fresh factorization finds no descent either, the step falls back to backward
Euler, then halves, so rectifiers and limiters that switch inside a step (an
ESAC1A with KC ≠ 0 chattering at its bounds) do not stop a run. A limit a
state slides along (a PI output held at a limit while its proportional path
pulls inside, the REGCA1 active current on its rising low-voltage power limit)
is written so the state's rate is continuous there, and every implicit step
has a solution. When a step still fails, the error names the variable with
the largest residual.

Events are checked before a run starts: each needs a finite time in
`[0, t_end)`, and more than a billionth of a step before `t_end` (an event at
`t_end` would act on nothing the run records), an
element the system has (judged in time order, as the run applies them), a
fault impedance with `r ≥ 0` and `x ≥ 0`, and a load scale `≥ 0`, or the run
is refused with the event named. A run ends exactly at `t_end`: when `t_end`
is not a whole number of output steps, the last output interval is shorter.
An output step of more than 10⁷ integration steps is refused.

After a topology event, an island apart from the reference bus that keeps a
synchronous machine or source is named in the run's events: it runs at its
own frequency (renewable plants there measure the reference's frequency, as
PowerSimulationsDynamics.jl's `FixedFrequency` does, so an island fed by one
can run away). An island left with only inverters or held units, the
reference bus's included, has nothing to hold its voltage: those units trip
and its buses go dead. When the
integration fails with the network split, the error names the islands.

<a id="rms-known-limitations"></a>

### Known limitations

- **Loads** are static: no induction motor or composite load models, and no
  frequency dependence.
- **Remote voltage regulation** is held at the case's terminal voltage, not
  solved (the static AC power flow refuses it).
- **Step size** is fixed (see Formulation), and switching limiters are not
  located inside a step.
- **HVDC lines** are not modelled: a case with an in-service HVDC line is
  refused (the static AC power flow holds them as fixed injections).
- **Islands** run on (see Formulation); there is no under/over-frequency or
  overspeed protection, so an island without load accelerates without bound
  (WECC 240 with transformer 1004-1034 open: bus 1034's units reach 1.9 pu
  speed in 9 s).
- **Inverter-based resources** other than the `REGCA1` + `REECB1` + `REPCA1`
  plant (for example `REECA1`, `WTGT*`) are not modeled: such a unit keeps its
  power flow output as a constant-current injection, named in the notes.
  Voltage-dip freezing (`Vdip`, `Vup`, `Vfrz`) and a plant controller's remote
  branch flow are not modelled, as in PowerSimulationsDynamics.jl, nor is
  remote voltage regulation by a plant (`IREG`; such a plant is held).
- **Models outside the table above** are preserved by PowerIO and named in the
  notes, not simulated.
- **Trajectories** have no PowerIO value yet.

<a id="rms-differences-from-the-psse-model-library"></a>

### Differences from the PSS/E Model Library

Where PowerSimulationsDynamics.jl 0.16.2 departs from the PSS/E definitions,
tellegen follows PSS/E for:

- the REGCA1 low-voltage active current gain between `Lvpnt0` and `Lvpnt1`
  (unless `RmsOptions::psid_lv_gain`) and `Xc` in the compensated voltage;
- the REGCA1 ramp limits `Rrpwr`, `Iqrmax`, `Iqrmin` as rates in pu/s on the
  converter currents (unless `RmsOptions::psid_converter_ramp`, which limits
  the `Tg` lag's error instead: an effective ramp `Rrpwr/Tg`, 500 pu/s for
  `Rrpwr = 10`, `Tg = 0.02 s`);
- the REGCA1 high-voltage reactive current clamp: above `Volim` the injected
  reactive current falls by `Khv (V − Volim)`, down to `Iolim`
  (PowerSimulationsDynamics.jl adds the term and ignores `Iolim`);
- the SEXS field voltage and the ESAC1A regulator voltage `VA`: the
  non-windup lag's state clamped to its limits, so a step that carries the
  state past `EMAX` (`VAMAX`) does not pass the overshoot to the machine
  (PowerSimulationsDynamics.jl applies the state, which then rests past the
  limit while the input pushes further; a unit that starts past it keeps
  that rest, see Initialization);
- the IEEEST output cut-off: `VCU` and `VCL` each ignored only when it is
  zero (PowerSimulationsDynamics.jl ignores both when either is);
- a non-windup lag with a zero time constant (SEXS `TE`, ESAC1A `TA`, REGCA1
  `Tg`, REECB1 `Tpord`): algebraic, its output the clamped input;
- exciter saturation points in either order (IEEE 421.5 lists `E1 > E2`);
- the non-windup PI (HYGOV, REPCA1, REECB1): its integrator stops only while
  its input drives the output further past a limit, and integrates as soon as
  the input points back inside (PowerSimulationsDynamics.jl stops it whenever
  the output is limited, so with `Kp = 0` it never leaves the limit). Near a
  limit the integrator's outward rate is capped at `(limit − y)/(Ki τ)`,
  `τ` = 1 ms, so an output sliding along the limit has a solution (the same
  for the REGCA1 low-voltage power limit below);
- quadratic saturation `B (x − A)²/x` with `Se = 0` for `x ≤ A` (unless
  `RmsOptions::psid_saturation`; the formula alone rises again below `A` and
  diverges as `x → 0`);
- an ESAC1A's rectifier current `IN = KC Ifd / VE` with `VE` floored at 1e-3,
  so it stays finite as `VE` collapses, and `TB` as the lead-lag's mass, so
  `TB = TC = 0` bypasses it;
- constant-power and constant-current loads below `PQBRAK` (see Loads; unless
  `LowVoltageLoad::Exact`);
- the initialization with reactive limits enforced (unless
  `RmsOptions::reactive_limits = false`);
- an ESAC1A with `TR = 0`: no transducer lag (PowerSimulationsDynamics.jl
  substitutes 1 s);
- a washout (rate feedback) with `T = 0`: the block is off.

It follows PowerSimulationsDynamics.jl, and so differs from PSS/E, in:

- the REECB1 reactive current PI with `QFLAG = 1`, which has no limit;
- the placement of the REGCA1 low-voltage power limit (`LVPLSW = 1`): the
  active current is `min(Ip, LVPL)` and `Ip` stops rising at the ceiling
  (PSS/E limits the `Tg` lag itself, so after a fault `Ip` recovers from the
  ceiling at `Rrpwr`). `Ip` holds above the ceiling; below it, where
  PowerSimulationsDynamics.jl switches the rate of `Ip` to zero at the
  ceiling, tellegen caps the rising rate at `(LVPL − Ip)/τ`, `τ` = 1 ms, so
  `Ip` can ride a recovering ceiling (with a switched rate no implicit step
  has a solution there).

A fault needs a finite, nonzero impedance; a bolted fault is a small
reactance.
