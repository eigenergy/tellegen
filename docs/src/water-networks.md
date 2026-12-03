# Water networks (experimental)

Tellegen opens EPANET `.inp` water distribution networks as cases, simulates
them over their horizon, and optimises their pump schedules. It is an
experimental feature: turn on **Experimental features** in Settings, and the
host must supply the water engine (see [Deployment](#deployment)).

PowerIO reads the file (`powerio-water`): the network as stated, and its SI
hydraulic view at each instant. The solvers are in the `tellegen-water`
crate and run in the browser in a WASI worker.

## Opening a network

Open or drop an `.inp` file, or pick **Townsville** in the case menu: an
approximate model of the city's network traced from public GIS (24,255
nodes), which `/?example=townsville` also opens. A network with longitude
and latitude draws on the map where it is. Projected coordinates (UTM, MGA,
a national grid) need their coordinate system. A file can name it in a
comment on the first line of `[COORDINATES]`, as
[water-network-tracing](https://github.com/frederikgeth/water-network-tracing)
writes (`;EPSG:7855 GDA2020 / MGA zone 55`), and the network lands on the
map; otherwise name its EPSG code in the panel, which also overrides the
file's. A network without coordinates, or one in an unnamed projection, is
placed by clicking the map. A GeoJSON or CSV file opened
with the network places its nodes by ID and routes its pipes.

The **Diagram** view draws the network as the file does (over map tiles
when its coordinates are geographic) or as a generated schematic.
Reservoirs, tanks, pumps and valves use the usual P&ID symbols: a valve's
bow tie is filled when it is shut, and a regulating valve (PRV, PSV, FCV,
PBV) carries a pilot and its type. Zoomed out, the most important
equipment stays visible (sources, then pumps and regulating valves, then
other valves and closed pipes) and junctions appear as you zoom in.

Without a run the diagram colours **pressure zones**: the junctions joined
by open pipes, separated by pumps, regulating valves and closed links,
each labelled with what supplies it and its hydraulic grade. **Trace to
supply** follows the junction or pipe under the pointer (or the selected
junction) back to the reservoir, tank, pump or regulating valve that
feeds it: along the flows at the shown instant of a run, else along the
shortest paths in its zone.

With a run, the views show its state at the instant the time dock shows:

| View | What it shows |
|---|---|
| Network | Pipes by diameter, equipment by kind |
| Pressure | Junctions against a service band (20 to 80 m by default): low in red, high in purple |
| Head | Hydraulic grade, on pipes and junctions |
| Flow | Pipes by velocity and width by flow, with arrows when zoomed in |
| Stress | Pipes too fast or losing too much head, standing water, junctions outside the band, tanks near empty or full |

The limits are editable in the legend. **Worst over the run** shows each
element's extreme over every instant instead of the shown one. The worst
values are labelled, as many as fit.

## Simulating

**Simulate** runs EPANET's extended period simulation: hydraulic and pattern
time steps, `[CONTROLS]` (time, clock time, tank level and junction
pressure), tanks filling and draining, and links closing at a full or empty
tank. `[RULES]` are not applied; a note says so. The time dock follows the
run as each instant is solved, and the map colours nodes by pressure and
sizes links by flow at the instant shown. There is no time limit; **Stop**
keeps the instants already simulated.

**Method** chooses how each instant is solved:

| Method | What it is |
|---|---|
| Global gradient (fastest, default) | The global gradient algorithm (GGA, Todini and Pilati), with the standard status logic for check valves, pumps and control valves, started from the previous instant. An instant it cannot solve fails the run, which then suggests the fallbacks. |
| Global gradient, with fallbacks | The same, but where it does not converge the instant falls back to the content model and then to NC (slower); the run's notes count the fallbacks. |
| Content model | The convex content (energy) formulation on Clarabel, polished by Newton's method. It has no active control valves. |
| NC | The complementarity formulation on POUNCE: every element law, with active PRVs, PSVs and FCVs as complementarity pairs. |

All four reach the same state where they apply; the tests hold them to it,
and to EPANET's results on its example networks.

Junctions with no open path to a reservoir or tank at some instant (an
island behind closed links or a PRV pointing away from it) cannot be
supplied. GGA solves the rest of the network, as EPANET does, and the run's
notes name the ones with demand, as EPANET reports them disconnected; the
content model and NC refuse such an instant.

## Pump schedules

**Optimise** minimises pump energy (kWh), or cost under the file's
`[ENERGY]` tariff, over the horizon with one period per hydraulic step.
Each chosen pump runs between a lowest and highest relative speed; other
pumps follow the file's controls. Options set a pressure floor and whether
tanks must end at their starting level. The schedule comes from NC or NCD on
POUNCE and is locally optimal; the convex lower bound shows how far from
optimal it can be.

The file's `[OPTIONS]` govern convergence as in EPANET: when GGA's
iterations run out (at least the file's `TRIALS`), `UNBALANCED CONTINUE n`
runs `n` more with link statuses frozen and keeps the state, noted as
unbalanced, while `UNBALANCED STOP` (the default) falls back to the other
methods. A state far from any balance is never kept. `CHECKFREQ`,
`MAXCHECK` and `DAMPLIMIT` schedule GGA's status checks and damp its steps
as they do EPANET's. GGA's own convergence test is tighter than EPANET's
`ACCURACY`.

## Limits

- General purpose valves are not represented; such a network opens but
  cannot be simulated.
- Constant-power pumps (EPANET's `POWER` keyword) and custom (piecewise
  linear) pump curves are solved by GGA only; the content model, NC, pump
  schedules and their bounds refuse them.
- Where a network balances in more than one state (a constant-power pump
  feeding a pressure reducing valve, say), GGA may settle in a different
  one from EPANET's.
- Demands are demand driven (DDA); a pressure-driven demand model in the
  file is reported and not applied.
- Tanks with volume curves are not simulated.
- Large utility models that EPANET itself leaves unbalanced at some
  instants may not converge with GGA either; a run then notes the
  unbalanced instants, or falls back.
- Water quality is not computed.

## Deployment

The water engine is a separate asset (`tellegen_water_wasi.wasm`) that links
POUNCE, which is EPL-2.0. Its distribution is not yet approved, so the web
app's builds leave it out unless `TELLEGEN_WATER_ASSET=1`; the dev server
serves it once `npm run wasm:water` has built it. A host passes its URL as
`waterWasmUrl` (the web app reads `PUBLIC_TELLEGEN_WATER_WASM_URL`); without
one, Tellegen offers no water features. `waterExamples` lists networks the
host serves for the case menu (`id`, `label`, `region`, `url`, `fileName`;
the file may be gzipped); the web app serves Townsville from
`/examples/water/`.

## Agents

With Experimental on, the browser's agent tools include
`inspect_water_network`, `query_water_network`, `simulate_water`,
`optimize_pump_schedule` and `select_water_element`
([Agent tools](webmcp.md)).
