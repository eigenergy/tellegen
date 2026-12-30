# Water networks (experimental)

Open **Edit → Settings** (**Menu → Settings** on a phone) and turn on
**Experimental features**. Open an EPANET `.inp` file or choose
**Townsville** in
[Examples](https://tellegen.dev/?examples). The browser downloads
[the Townsville example](https://tellegen.dev/?example=townsville) on demand.
Its 19,488 nodes form an approximate network traced from public GIS data,
simplified for optimisation. The tanks, their fill pumps and the energy
tariff are assumptions.

Choose **Simulate** to check pressures and flows. If the network has pumps
and a positive duration, use **Optimise** under **Pump schedule** to look for
a schedule. Both calculations run in a browser worker.

Zoom in to see individual junctions and short pipes. The map simplifies crowded
areas at low zoom. Simulations use the full network at every zoom.

## Place the network

Open a GeoJSON or CSV file with the network to match nodes by ID and route
pipes. Longitude and latitude place the network directly on the map. PowerIO
reads a coordinate system declared in the first comment under
`[COORDINATES]`. For example, Townsville declares `EPSG:7855`. Select
an EPSG code in the panel to override the file or supply a missing code. Click the map to position an
unlocated network, or use **Diagram** for a schematic view.

## Inspect a simulation

Use the time slider to inspect an instant. Arrow keys move between solved
instants, including control events between regular steps. Node colour shows
pressure and line width shows flow. **Stop** keeps the completed instants.

## Explore the diagram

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

Edit service limits in the legend. **Worst over the run** checks each
element across all instants. In Flow, line width shows peak flow and colour
shows peak speed. Arrows return when you choose a single instant. In Stress,
high speed and headloss take precedence over standing water. Tank symbols
show the level furthest from the middle of their range. Tooltips and supply
traces follow the time slider.

The default **Global gradient** method uses the previous instant as a
starting point. Check the run notes for unbalanced steps and junctions
without a path to a source. A disconnected junction has no pressure reading.

If the default method fails, choose **Global gradient, with fallbacks**.
It tries the convex content model and then NC at the failed instant.
You can also run either method directly. The content model uses Clarabel
and requires inactive control valves. NC uses POUNCE to model active
pressure and flow controls. Both require a connected supply.

## Schedule pumps

Set a positive duration in the input file. Under **Options**, select the
pumps you can adjust. Enter positive multipliers of the speed at each
period start. A speed pattern replaces the stated speed before timed
controls apply. Unselected pumps keep the resulting speed for that period.

Choose energy in kWh or cost using the file's `[ENERGY]` prices per kWh.
Both objectives use each pump's efficiency curve or the global efficiency
(default 75%). For a tariff with a nonzero `DEMAND CHARGE`, only the
energy objective is available. Set a pressure floor in metres, which
applies wherever a junction draws water, and choose whether each tank must
finish at or above its initial level.

Scheduling samples demand, prices and timed controls at each period start.
It skips pressure and tank-level switches on every link and ignores
`[RULES]`. Use **Simulate** to inspect controls between period starts.

**Optimise** uses one decision per hydraulic step, shortening the final
period to fit the horizon. NC and NCD search for a local solution. Select
**Lower bound** to compare its objective with a convex relaxation when
available. If the solver finds no schedule, check the pressure floor,
speed ranges and tank requirements.

## Model limits

- Simulation applies simple `[CONTROLS]` and demand-driven withdrawals.
  Check the notes for ignored `[RULES]` or a pressure-driven demand model.
- Use global gradient for constant-power pumps and piecewise linear pump
  curves. Scheduling and its lower bound require supported pump curves.
- General purpose valves prevent import. Tanks with volume curves prevent
  simulation and scheduling. Tellegen does not model water quality.

## Serve the water worker

The demo ships the worker separately. For a local build, run
`npm run wasm:water` and set `TELLEGEN_WATER_ASSET=1` when running
`npm run build:web`. Serve the `experimental-water` directory intact,
including the POUNCE licence, notice and source manifest.

An embedded host supplies `waterWasmUrl` pointing to
`tellegen_water_wasi.wasm`. The web app accepts an override through
`PUBLIC_TELLEGEN_WATER_WASM_URL`.

## Share a water case

**Allow water access** lets browser agents read the displayed network and
its results. Your browser can send this information to its AI provider.
Review each simulation, schedule and selection before it runs. **Undo last
water action** restores the previous display until a later change replaces
it. **Revoke water access** blocks further reads and cancels pending
requests. See [Agent tools](webmcp.md) for the available calls.

## Host a water example

Set `waterExamples` to a list of entries with an `id`, `label`, `region`,
`url` and `fileName`. The app serves Townsville as a gzip file under
`/examples/water/`. A catalog entry may contain up to 32 MiB of UTF-8
text after decompression. The controller identifies it by ID and URL,
so a local file with the same name stays separate.

[Townsville data sources and license](https://github.com/eigenergy/tellegen/blob/main/apps/web/static/examples/water/townsville_ATTRIBUTION.txt)
