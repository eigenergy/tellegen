# Transmission diagrams

Balanced (transmission) cases open as a single-line diagram. **Single-line diagram** beside the
map's zoom buttons (**Diagram** on a phone), or beside **Fit diagram** for a case drawn in diagram
coordinates, or **Show diagram** in the network panel, replaces the map with a canvas; **Show map**
or **Close** returns to the map at the view the diagram showed. The diagram opens at the map's view
when that shows the case at a useful size, and otherwise fits the case into the space the panels
leave free. While the diagram is open, the network panel's LMP, angle and demand buttons say they
apply to the map and to the diagram's **Map display** view; the diagram's own key explains the
other views.

## Geographic

The geographic diagram uses the same external map permission as the main map.
For files and saved studies, allow external maps in **Settings** to use **Basemap**.
Without permission, the network remains visible on a plain background.

The diagram first draws the case on its own positions: geographic coordinates over the map's
basemap, or drawing coordinates as given. Zoomed out, the largest generators and the transformers
stay findable as fixed-size landmarks, placed by priority so the view never fills with markers.
Closer in, transformers are drawn on their branch as two interlocking circles, each winding in the
colour of the voltage on its side, generators and loads hang below their bus, and buses are named.
Out-of-service branches are dashed. The colour of a conductor or busbar fills the whole stroke,
with a thin casing a shade darker so pale colours keep an edge against paper and the basemap.
Colour carries the data, so it takes the stroke's area: small marks need larger colour
differences to be told apart. Busbars are heavier than branch conductors.

Loads use the same demand-arrow shape as the multiconductor schematic, with a filled triangle in
a quiet grey: nearly every bus has load, so loads are context rather than the result. They
appear with the full equipment detail. Generators use the shared machine-circle glyph in symbol
ink and appear a step earlier. Both can be clicked or tapped to select their bus, and both fade
with buses outside a highlighted voltage level. A bus with generation and
load draws the symbols side by side, with visible connections back to the bus.

## Voltage levels

The key lists the case's own nominal voltages, highest first: "500 kV", "230 kV", "161 kV". It
holds at most six entries. A case with more levels merges adjacent levels into ranges, cheapest
merge first, where a merge costs the voltage ratio it spans weighted towards higher levels; so
closely spaced low levels merge first ("115–138 kV", generator terminals as "13.2–13.8 kV") and
the highest levels stay distinct longest.

On a map any two lines can touch, so colour alone reliably separates only a few classes. Each level
is therefore drawn with three cues together:

- **hue by tier**: magenta from 300 kV, blue from 100 kV, cyan from 35 kV, and neutral grey below.
  The three hues stay distinguishable from each other, and from the warning, violation and
  selection colours, under the common colour-vision deficiencies. When two of a case's levels fall
  in one tier and a lower hue is unused, the lower level takes that hue, so the main levels differ
  in hue: ACTIVSg200's 230 and 115 kV draw blue and cyan, 500/230/115 kV magenta, blue and cyan.
  Hues only move down, and never back up as voltage falls; 345/138/115/69 kV keeps 115 kV a
  lighter blue because 69 kV needs cyan;
- **shade within a tier**, darker for the higher level;
- **width by rank**, heaviest for the highest level.

The key groups the levels under their tier's name, whatever hue they draw in. Hovering a level in the key keeps it and fades the
others; clicking keeps it highlighted. Zoomed
out, levels below the top three fade so the backbone reads first.

## Results

On desktop the toolbar shows **Voltage levels**, **Operating limits**, **OPF economics**,
**Power transfers** and **Map display** as tabs; arrow keys move between them. On phones,
the labelled **View** selector lists all five views without a clipped horizontal tab strip.
The layout selector, fit and zoom controls remain beside **Display**, which reveals basemap,
shading and PNG export options. These settings start closed to leave room for the network.
A view that needs a result explains what is missing instead of being disabled.

Each result view starts with what the available data supports. Operating summaries report how
many lines and buses were checked, and distinguish missing flows from unknown rating metadata.
Missing voltages or limits prevent an all-clear summary. Out-of-service and diagnosed de-energized
equipment are excluded from checks. A checked voltage is compared with its available source bounds;
this is not a guarantee about limits absent from the case.

Economics reports the range of supplied prices without inferring thermal binding status from
price differences or uniformity. If constraint metadata is absent, its status is explicitly
unavailable. Transfers distinguish absent results, a previous calculation's retained result,
missing flows and confirmed zero active power. A largest transfer is qualified as being among
reported flows when other branch flows are missing.

**Details** expands the summary to show settings, lists and explanations; **Summary** collapses
it again. **Key and settings**, **Loading, binding and marginal relief explained**, and **MW,
MVAr and MVA explained** can be opened by touch or keyboard. Hover definitions remain available
as shortcuts. A documentation link accompanies the expanded explanation.

Prices are in objective units per MW: the units of the case's generator costs per hour. MATPOWER
files give costs in $/h, so for them this is $/MWh; payloads do not carry a currency, so the
diagram does not claim one. The diagram opens on **Operating limits**. AC power flow and AC OPF show
solved voltage magnitudes and branch utilization together, independent of the map's LMP or
demand setting. DC shows utilization and explicitly states that voltage magnitudes are not
solved. SOCWR is labelled as a relaxation.

Voltage uses a fixed 0.90–1.10 pu scale and each bus's source bounds. Downward blue and upward
red markers identify lower and upper violations, including uniform violating series.
**Shading** (on by default) shades the area around the network by where each bus voltage sits in
its own band: clear in the middle half, blue towards the minimum and brown towards the maximum,
at full strength at a limit. Shading interpolates bus values in drawing space; it is not a
measurement at every point on the map. Low- or high-voltage regions show by area before any number is read
(Overbye et al., IEEE TPWRS 2003, found contours gave the fastest violation detection). Substation
borders preserve the worst member violation. A station summary retains minimum and maximum
values with bus identities, and links to the worst bus; it never substitutes an average.

Branches below the warning threshold are thin and grey. Branches from the warning up to and
including the rating are wide and amber, and overloaded branches wider still and red. Stressed
branches are drawn on top of the others, so they stay visible at the case overview. **Key and settings** exposes the warning threshold (0–99%, default
90%), remembered in browser storage. Local gauges show 0–125% with a visible 100% tick; their
labels are not clamped to the gauge range. A leader joins each gauge to the middle of its branch.
A heavy amber outline marks operation at the rating and a filled red gauge an overload, so the
state does not rest on hue alone. Violations, warnings and selection receive priority when the
view is crowded; a gauge moves around its branch to find space before it is left out. Gauges
can be selected by mouse, touch or keyboard. Close in, static
chevrons show active-power direction.

DC utilization is absolute MW over the effective MW rating; AC utilization is the larger end's
apparent MVA over its MVA rating. Unknown ratings and synthesized DC bounds are faded and omit
equipment-percentage gauges. Out-of-service lines stay dashed, while diagnosed de-energized
buses are excluded from voltage extrema and violations. Display comparisons allow `1e-5` pu
voltage and `1e-5` fractional loading tolerance; these do not change solver feasibility.
At-rating operation does not establish economic binding or enforcement.

Open **Exceptions** to search voltage violations and loading exceptions by equipment ID. Voltage
violations are ordered by distance beyond the case bound. Loading exceptions are ordered by
overload, at rating and warning, then by utilization. Separate counts show how much voltage and
loading data is unknown.

Hovering or focusing a row in a result list highlights its equipment on the diagram. Hover
equipment for a preview. Select an exception or an item on the diagram to keep the equipment details
visible. **Frame** brings the equipment into view. **Clear** or Escape clears the selection.
The inspector shows the bus voltage and source bounds, solved generation, modeled demand and
installed capacity. For branches it shows each available endpoint MW and MVAr value, the basis and
effective rating, the limiting end and remaining capacity. When one end supplies the other, a
sentence states the flow in words ("555 MW flows from bus 189 to bus 187"). Positive endpoint flow
enters the branch from that bus. Values are rounded for reading: per-unit voltage to four
decimals, percentages to one, and MW, MVA, MVAr and prices to about three significant figures.
Hover a value for its exact figure. Missing quantities are marked unavailable.

The key retains formulation, solver status and freshness. Calculations in progress and errors
identify retained results as potentially stale; legacy payloads without status say it is
unavailable. These are base-case displays and do not establish contingency security.

**Voltage levels** preserves nominal kV identification in its own colour view. Nominal kV
labels and tooltips remain available in operating mode, where transformer strokes stay neutral
so nominal-voltage colours do not compete with result colours. **Map display** retains the map's
selected series; uniform economic or demand series use neutral grey. PNG export includes the
operating gauges, result context and station range.

### OPF economics

Choose **OPF economics** to see total locational marginal prices in objective units per MW. The
default price scale is 0–50, with wider and signed presets. The scale stays fixed as results change,
and values outside it use the end colours. A uniform price has a single numerical readout.
When prices differ, **Shading** shades the area around the network by each bus's distance from
the median LMP: blue where power is cheaper and brown where it is dearer. The full-strength
distance is the largest in the result, but at least 5% of the median or one price unit, so
small spreads stay faint. The shading shows relative price differences, not their cause, and interpolates between buses.
It uses a different reference from the bus colours, which keep the fixed absolute scale.

A wide purple branch identifies a binding DC thermal limit with positive marginal relief; other
branches stay thin and grey. The
binding list orders limits by the objective reduction from one more MW of symmetric rating.
Select a branch to frame it and see the thermal status and exact equipment values. The final solver
program supplies enforcement and binding independently of equipment utilization. If it used a
synthesized solver bound, the inspector labels it.

Solved interface and other linear constraints list their bounds, value and signed shadow price,
with links to branch members where available. The sign describes the objective reduction for an
increase in the signed limit. AC OPF and SOCWR can show total LMP where supplied. SOCWR stays
labelled as a relaxation, and the view marks unsupported or legacy constraint data as unavailable.

#### Loading is not marginal value

These quantities answer different questions:

| Readout | What it establishes | What it does not establish |
| --- | --- | --- |
| 100% utilization | The reported flow reaches the effective rating, within display tolerance. | Whether the solver enforced that rating. |
| Binding constraint | An enforced limit is reached, within reporting tolerance. | Whether relaxing it would reduce optimal cost. |
| Positive marginal rating relief | Increasing the rating has a positive local rate of cost reduction. | That the actual flow will rise by the same amount, or that a large upgrade has this constant value. |

For example, an enforced line limit can sit at 100% with zero marginal relief. Another line at 100% can
have relief of 20 objective units/MW: a small increase in its rating then has an estimated
cost benefit at that local rate. The second line is purple; both can appear in the binding list.
Changing the display warning threshold changes neither the optimization nor these values.
Equal bus prices alone do not identify a unique marginal generator. Different prices can
reflect constraints, separate islands, and, for AC, losses; interpret them with the reported
constraint data rather than diagnosing a cause from colour alone.

Nominal **kV** identifies the voltage level. **pu** compares a solved voltage with that nominal
value: 1.00 pu is nominal and 0.95 pu is 5% below it. **MW** is active power; **MVAr** is reactive
power. Both contribute to **MVA**, the apparent power used for the AC equipment-loading check.

### Power transfers

Choose **Power transfers** to see active power moving through the network. Blue line width
shows the larger reported endpoint |P| in MW on a bounded square-root scale. The default cap
is 500 MW, with 100 MW and 1,500 MW presets. Static
chevrons follow the local direction of the route when one end supplies the other. Grey distinguishes
a reported zero from faded missing flow. Red gauges and the **Overloads** list retain the independent
rating check in percent.

Use **Largest active transfers** or select equipment on the diagram to inspect signed endpoint
values. Positive flow enters the branch from the named bus. The lossless DC view gives equal and
opposite endpoint MW. AC and SOCWR show both reported active and reactive values, and omit a
through-direction arrow when the two ends supply the branch. Bus details separate solved
generation where supplied, model demand including committed edits, and installed capacity.

**Summary** and **Details** collapse the results panel to its summary (the view, its counts and
scale) and expand it again. The price-scale selector is hidden in the collapsed economics panel. It starts collapsed on a phone, where it would cover much of the
diagram, and opens when equipment is selected.

On phones, the toolbar and voltage-key controls have 44-pixel touch targets, and the renderer
allows a wider picking radius. Explicit zoom buttons supplement pinch zoom and the keyboard.
The results key stays below the toolbar when it wraps. The equipment and voltage keys can be
collapsed, and scroll within the available height. Tapping a symbol selects its bus and opens the
same details used on desktop; information is also available through search and the panels.

## Schematic

**Schematic** switches to a substation overview laid out in the engine. Each substation is a box
with one busbar per bus, the highest voltage on the left, and the transformers between its busbars.
Every connection has its own row in the box, so lines leave from the side facing the substation at
their other end without overlapping. Substations sit at, or as near as space allows to, their
geographic position, and substations in dense areas are drawn smaller, so the overview stays
registered to the basemap: switching between the two layouts moves each bus from its geographic
point into its substation. Lines run through the gaps between substations, spaced apart, and step
around any substation in their way. Each substation is named once, at the corner of its box; closer in, its
busbars carry their voltage.

A case without coordinates is placed on the map by a synthetic layout that says nothing about the
grid. Its schematic lays the substations out by their connections instead: sparse stress
(Ortmann, Klimenta and Brandes 2017) on the graph of substations, so substations a few lines
apart are drawn near each other, fitted into the same frame as the synthetic positions. ACTIVSg2000
from its MATPOWER file lays out in about 30 ms, ACTIVSg70k in a little over a second.

The method follows Birchfield and Overbye (2018): independent substation interiors, greedy
placement at the free point nearest each substation's position, and line routing through the
channels of a Delaunay triangulation of the substations. The
[layout evidence](https://github.com/eigenergy/tellegen/blob/main/validation/evidence/diagram/README.md)
records its quality and speed: ACTIVSg200 lays out in under a millisecond with no overlapping
substations and no line crossing another substation; 70,000 buses take about a third of a second.

## Substations

The engine groups buses into substations from the strongest evidence a case offers:

1. substations declared by the source: PowerIO voltage levels (CGMES, XIIDM, RAWX, PSS/E) or a
   PowerWorld `SubNum`;
2. buses at exactly the same coordinate (ACTIVSg buses carry their substation's coordinate);
3. the two ends of a transformer, unless both are located more than 2 km apart;
4. the two ends of a bus-splitting jumper: a branch between buses at one voltage whose reactance is
   under a tenth of the case's typical line, likewise unless more than 2 km apart, and only while
   the group stays under 32 buses.

Two buses declared in different substations are never joined by the weaker rules, and any bus none
of them joins is a substation of its own. A branch is a transformer when PowerIO says so (a tap or
phase shift) or when its ends have different nominal voltages. The grouping is a drawing aid, not
an electrical claim.

Network payloads carry the result: `NetworkBus.base_kv`, `NetworkBus.substation` (an index into
`Network.substations`) and `NetworkBranch.transformer`. Each substation has a stable `key`
(`sub:<declared id>` or `bus:<lowest bus id>`), a `name` when declared, the rule that grouped it
(`source`) and its distinct voltages (`kv`). Cases without coordinates group by transformers and
jumpers: ACTIVSg200 from its MATPOWER file gives the 111 substations its aux file declares, its 23
jumpers having a fifteenth of the median line's reactance.

## Saved engineering drawings

**Edit engineering drawing** opens an editable view of the current case.
For a node-breaker source, use **Substation detail and drawing**. Equipment keeps its
source identity while its position, rotation, label, colour and visibility can
change. Ports and route bends can be moved independently. A three-winding
transformer is one object with separate terminal connections. The overview
continues to aggregate equipment where that makes a large network easier to read.

Use **Keep position during layout** to preserve manual placement during
**Arrange unlocked objects**. For a bushy feeder, **Compact feeder** packs
branches into rows and columns, folds long lines and routes the connections.
In meshed networks it reorders neighbouring layers to reduce crossings.
**Route connections** keeps every object in place. Both routing actions replace
existing bends, separate parallel circuits and look for paths around symbols.
If no clear path is found, the editor reports how many connections kept their
previous bends. Move overlapping symbols and try again. **Undo** restores the
entire previous layout in one step. Opening a drawing preserves its saved bends.

Groups can be aligned horizontally or vertically. Grid snapping, undo and redo
apply to drawing edits. Add text, frames or a local
PNG, JPEG or WebP image as annotations. Layers control which content is visible.
Open **Labels, colours and filters** to choose the bus and connection defaults
for a balanced case. Label a bus with any combination of voltage (pu or kV),
angle (rad or °) and price ($/MWh or ¢/kWh). Each bus can override these fields
and its own decimal places. Values in kV require a positive nominal bus voltage.
The drawing derives relaxed voltage from the solver’s squared magnitude.

**Show active power and arrows** displays power at the source end in MW or kW.
Arrows follow its sign. Reactive power at that end (MVAr or kVAr) and loading
(% or pu) can be shown independently. Select a wire to override its fields or
read a label hidden because it would overlap another. Loading requires a stated
rating. Missing results are marked unavailable. Multiconductor results remain
in the conductor inspector.

Use **Colour by** to highlight open switches and disconnected wires or to flag
voltage and loading limits. **Show group** restricts equipment to one group
while keeping annotations. **Show connections** can hide disconnected wires or
show only wires over their stated rating. These choices, the line colour, units
and individual label overrides travel with each drawing. The numerical values
come from the current solve.

**Save drawing** stores the drawing in this browser. **Duplicate drawing** creates
a separate drawing for the same network. Export a `.drawing.json` file to retain
objects, ports, routes, annotations and presentation settings outside the browser.
Import it after reopening the same network. SVG export includes the visible
objects, labels, annotations and result overlays. Use the study controls to save
the electrical case.

For a drawing opened at its original geographic bus positions, **Local basemap**
previews a local GeoJSON file in longitude and latitude. Use lines or polygon
boundaries with at most 100,000 positions and a file size up to 5 MB. Add the
map credit, then check **Include local basemap in SVG**. The editor clips the
linework to the original drawing extent and makes no map requests. It ignores
file properties, styles and point features. Moving a bus hides the map until
you restore its original position. The file and credit stay out of saved
drawings and JSON. Select the file again in a new session.

Tellegen owns the editable drawing format. Label overrides, groups, locks,
layers and display filters describe how one user views an electrical case.
PowerIO remains the interchange format for the electrical data and the bus
positions and line routes supported by its GeoJSON diagram layers.

Drawings cannot change electrical connections or switch states. On reload, those
values come from the current case; an imported drawing with different source
connections is refused. Moving or rotating equipment therefore cannot silently
change a power-flow calculation.

### Node-breaker detail

When a source provides connectivity nodes and terminals, the drawing shows busbar
sections, breakers, disconnectors and equipment connections within their declared
substations and bays. Switch positions and connected-terminal states come from
the imported case. Generic switches keep their generic symbol.

The drawing marks a breaker as a **bus coupler** when it links two distinct
busbar nodes at the same voltage level in a substation. It follows an unbranched
path through disconnectors and internal connections. The label stays visible
when the breaker opens or when its two sections share one calculated bus.
Open the [two-station CGMES example](https://github.com/eigenergy/tellegen/tree/main/tests/data/bus-coupler)
as a folder or ZIP containing the EQ and SSH files. Select **North** to see Q17
couple BB1 to BB2. Q18 feeds the line to South.

PowerIO's transmission reader reports skipped CGMES Diagram Layout records in
its diagnostics. It provides no coordinates from that profile, so Tellegen
places the node-breaker symbols automatically. Ordinary source bus coordinates
and line routes are retained when available. See the [drawing measurements and representative cases](https://github.com/eigenergy/tellegen/tree/main/validation/evidence/engineering-drawings)
for the separate rendering, selection, editing, layout, result and export checks.

## Engine API

`txSchematicLayout(input, options)` in `@tellegen/engine` (`tellegen::tx_schematic` natively)
lays out the columns of a network: substation per bus, nominal kV, branch ends, service status and
seed positions. It returns bus positions, busbars, substation boxes, routed segments and each
branch's role (line, inside a substation, or out of service), in the units of the seeds.
`seeding: "stress"` lays substations out by their connections rather than their positions;
`route_iterations: 0` draws lines straight. `txGraph` and `txLayoutInput` in `@tellegen/svelte`
build the input from a `Network`.

## Equipment models and DC networks

**Equipment** opens a searchable, keyboard- and touch-accessible inventory. It is
available in every diagram view. The panel distinguishes a device's source state,
input settings and the selected formulation's treatment. Its scroll area stays
inside the screen, including at 320 CSS pixels.

| Equipment | Visual language | Calculation treatment |
| --- | --- | --- |
| Transformer | Two winding circles | Fixed ratio and phase shift |
| PST | Winding circles with a regulation arrow | Identified by explicit phase-control metadata, including at zero angle; setting remains fixed |
| Capacitor bank / reactor | Separate capacitor plates / coil | Individual source shunts, including zero-output and out-of-service banks; fixed admittance |
| Mixed admittance | Generic shunt symbol | Conductance and susceptance remain distinct |
| Three-winding transformer | Three winding circles | One source device mapped to three analysis branches and an internal star bus |
| SVC | Distinct symbol and explicit label | DC omits reactive controls with a diagnostic; AC rejects active SVCs |
| Storage | Distinct symbol and explicit label | Active devices rejected by the ordinary formulations |
| Switch | Open or closed contact and state label | Open contacts disconnect; closed contacts require topology reduction |
| Reduced HVDC | Two converter boxes and a labeled DC connection | Fixed terminal injections in DC PF/DC OPF/AC PF; rejected in AC OPF/SOCWR |
| Detailed DC | Separate node/branch/converter graph | Source connectivity, with a qualified solver when sufficient data exists |

A nonzero transformer phase angle alone does not identify a PST. A fixed winding
connection can introduce phase shift too. Tap positions, step tables and source
regulation settings are retained as input metadata; their presence does not mean
an automatic regulator is running. Shunt B is shown in Mvar at 1 pu: positive B
supplies reactive power and negative B absorbs it. At voltage V pu, the reactive
contribution is B V². The AC-network DC approximation omits reactive power.

The symbols use familiar single-line conventions and redundant text/state
labels. They are not a claim of compliance with a particular IEC 60617 symbol
variant. No breaker arrangement, pole arrangement or earth return is inferred
from a reduced two-terminal HVDC link. Equipment strokes are included in the
main diagram's PNG export; the separate detailed-DC inspector is not part of that
canvas export.

### Detailed DC calculation

Expand **Detailed DC network** for actual source connections. Node dots denote
junctions; crossings without dots do not. Unknown or disconnected terminal state
is explicit. AC synchronous islands are never joined by introducing an AC branch
for a DC connection. Source import diagnostics remain available under **Import
coverage**, including omissions reported by readers.

**Solve DC network** uses explicit positive/return converter terminals, resistive
DC lines, nodal current balance and `Pac = Udc Idc + a + b |Idc| + c Idc²`.
Units are kV, kA and MW. Positive Pac is withdrawal from the AC bus; negative Pac
supplies the AC bus. The explicit engine API also accepts power, current, voltage
and linear MW/kV droop controls. Every connected component needs a potential
reference and appropriate voltage regulation. Missing references, singular or
conflicting controls, nonpositive resistance and nonfinite parameters fail with
an error. The current dense solver is limited to 512 variables.

The source adapter qualifies VSC records with explicit connected terminals,
polarity, AC-bus mapping, control targets, loss coefficients and a solid ground.
It supports source VSC DC-voltage and active-power controls, and LCC DC-voltage,
active-power and DC-current controls. LCCs require an explicit rectifier/inverter
mode and fixed-power-factor reactive model. It refuses calculated commutation
models, ambiguous source droop units, valve-current relations, DC switching
or series-device reduction and missing parameters. It never fills unknown losses
with zero. Back-to-back connections need no artificial DC line; a shared DC
network can have two, three or more converters and radial or meshed wiring.

Numerical convergence and equipment feasibility are separate. Results list the
bounds actually checked, unspecified bounds and violations. A converged point
with missing ratings is not an all-clear. Point-to-point tests use the analytical
quadratic voltage solution; multi-terminal tests independently check power/loss
balance, reverse flow, outages, control loss and finite-difference sensitivities.

For imported local cases, **Solve with AC power flow** applies solved converter
Pac and Q to the original AC network. A VSC can hold fixed Q or regulate its AC
bus voltage by varying Q within stated min/max limits or a piecewise-linear
capability curve evaluated at the solved Pac. Positive Q is AC absorption.
These are PowerIO's **detailed** `VoltageSourceConverter` records. The IIDM
`VscConverterStation` reduced-HVDC model has a different setpoint convention and
must not be used to infer a sign flip for this record. The PowerIO reader version used here
preserves detailed XIIDM setpoints and curves, and CGMES `targetQpcc` and
`VsCapabilityCurve`; Tellegen evaluates P coordinates and Q bounds consistently
in PCC withdrawal convention. See the [detailed IIDM converter API](https://powsybl.readthedocs.io/projects/pypowsybl/en/latest/reference/api/pypowsybl.network.Network.get_voltage_source_converters.html).
Asymmetric Q bounds and nonzero P coordinates are covered by regression tests.
At a Q limit the controller holds that limit and reports the missed voltage
target (PQ behavior); it does not falsely report successful voltage regulation.
Competing generator/converter voltage controllers are rejected.

An LCC with fixed power factor absorbs `Q = |Pac| tan(acos(pf))` at both ends.
The rectifier/inverter mode constrains its active-power direction. Losses are
still explicit in the DC balance. This is a steady-state load-flow approximation,
not a valve/commutation model: firing/extinction-angle targets are rejected.
See the [PowSyBl load-flow model](https://powsybl.readthedocs.io/projects/powsybl-open-loadflow/en/stable/loadflow/loadflow.html)
for the same distinction between converter controls and outer regulation loops.

**Dispatch AC generation** runs AC-network DC OPF with fixed converter injections;
it does not calculate AC voltage magnitudes or Q. **Optimize joint AC/DC dispatch**
uses the separate optional nonlinear backend. Converter active-power targets become
bounded dispatch variables, while DC voltage/current schedules remain constraints.
The model includes AC nodal P/Q balances, generator cost and limits, branch limits,
DC KCL, resistive line losses and converter losses in one nonlinear problem.
VSCs retain fixed-Q or hard AC-voltage schedules; an incompatible voltage schedule
and Q limit can make the OPF fail. Joint OPF requires explicit converter P/DC-voltage
bounds and min/max VSC Q capability. P-dependent Q curves are currently rejected in
joint OPF. Taps and shunt sections stay fixed; this is not a mixed-integer OPF.
A converged local optimum is not a global-optimality certificate. Independent AC
power-balance checks and a separate DC power-flow solve validate the returned
operating point. Missing line/current ratings remain visible as unchecked bounds.

All these studies use the original imported case, not diagram edits. They reject
overlapping reduced HVDC links and AC islands that would omit a converter.
Results appear in this inspector and do not replace the main diagram's result set.
The optional POUNCE backend stays separate from the ordinary shipping WASM package.

### Automatic regulator studies

Choose **Automatic regulator study** for an AC case, or enable **Include automatic
tap, PST and shunt regulators** in a detailed AC/DC power-flow study. The source
network is cloned; original settings and equipment metadata are preserved.

Enabled uniform transformer controls adjust tap ratio to regulate voltage or
from-terminal Q, or phase angle to regulate from-terminal P. Allowed tap positions
are explicitly enumerated from the stated range and count. Pure-susceptance shunts
use their declared cumulative sections or a continuous range. Controls solve AC
power flow between bounded actions; they stop in the target band, at a setting
limit, or when discrete steps cannot reach the band. A radial PST may have no
useful influence on active-power sharing: drawing a regulator does not guarantee
control authority. Cycling, incompatible targets and nonconvergence return errors.
The pass budget is 60 plus the sum of declared discrete moves across controls,
so a 1000-section bank can traverse its full range and perform a final target
check. Candidate flows warm-start from the last accepted voltage state, with the
normal flat-start fallback; numerical Jacobians are rebuilt after control changes.
At most 64 simultaneous controls are supported.

Detailed tap tables with impedance corrections, asymmetric winding controls,
mixed-sign shunt switching sequences, partial participation and unresolved terminal
references require additional models and are rejected. This implementation is
steady state; it does not model switching time delays, wear, protection or transients.

Rust APIs: `regulation::solve_source`, `dc_grid::solve`,
`dc_grid::active_power_sensitivity`, `ac_dc::solve_source`, and
`ac_dc::solve_source_with_regulators`. Select `Problem::Acopf` in a build with the
`acopf` feature for joint optimization. Browser APIs: `solveRegulated`, `solveDcGrid`,
`solveAcDc(moduleJson, 'acpf', true)` and `solveJointAcDcModule` (optional WASI worker).
Sensitivities remain local derivatives of fixed control equations, not derivatives
through saturation or mode changes. Zero-current absolute-loss kinks are rejected
for sensitivity and smooth joint-OPF optimality qualification.

Independent DC operating-limit checks allow an absolute numerical floor of
1e-7 MW/kV (1e-8 kA) plus 2e-8 times the limit magnitude, consistent with the
nonlinear solver's bound relaxation. This accommodates binding 150 MW limits
without accepting physically meaningful excesses. Numerical convergence remains
separate from operating-limit diagnostics.


<a id="synthetic-layout"></a>

<a id="synthetic-layout-synthetic-layout"></a>

## Synthetic Layout

Most public OPF test cases do not include geographic coordinates. tellegen uses
synthetic topology layouts in two places: the explicit pglib dev fallback, and
local files parsed in the browser that the user places on the map. The tellegen
backend API marks fallback coordinates with `synthetic_coords: true`; local
files are labeled in the panel as synthetic layouts.

<a id="synthetic-layout-tree-short-circuit-for-radial-networks"></a>

### Tree Short-Circuit for Radial Networks

Before the force pass, the browser layout counts independent cycles on the
deduplicated graph (open switches are already excluded). When the count is at
most `max(2, ceil(0.02 * n))`, the graph is a tree or nearly one — the shape of
a distribution feeder — and it is drawn as a tidy tree instead: depth grows
along one axis from the root, and each subtree occupies its own contiguous band
of leaf slots on the other, so the drawing is planar and the longest chain
renders as a straight trunk. The root is a source bus when the case identifies
one (multiconductor cases pass their sources as hints), else a BFS diameter
endpoint. Chords of a near-tree draw as plain segments between their placed
endpoints. Meshed networks fall through to the force pass below.

<a id="synthetic-layout-deterministic-seed"></a>

### Deterministic Seed

The layout starts from a golden angle spiral on the unit square. A deterministic
jitter of about `1e-4`, computed from bus index sines, breaks exact ties. No
random number generator is used.

<a id="synthetic-layout-force-refinement"></a>

### Force Refinement

tellegen refines the seed with a Fruchterman–Reingold force pass on the unit
square:

- repulsion `k^2 / d` between each bus pair, with `k = sqrt(1 / n)`;
- attraction `d^2 / k` along branches;
- capped displacement with a linearly cooled temperature.

The force pass is `O(iterations * n^2)`. In the tellegen backend it runs once
at boot and the resulting network payload is cached. In the browser, local
dropped files use the same deterministic force idea with a lighter seed and
iteration count, then scale into a small footprint around the user's chosen map
point. The fit into that footprint uses one uniform scale for both axes, so a
long feeder keeps its aspect ratio instead of stretching to a square. After placement, the browser runs the selected calculation in
WebAssembly and records the layout in the PowerIO module (`Bus.location`, source information
`synthetic`), so saved modules and case exports carry the placement and the
panel can download it as a `.geo.json` layer.

<a id="synthetic-layout-determinism"></a>

### Determinism

The pipeline uses source order, fixed jitter, and fixed iteration counts.
Identical input files produce identical coordinates across boots.

<a id="synthetic-layout-tests"></a>

### Tests

Rust tests check that:

- every coordinate lies inside the bounding box;
- no two buses remain stacked in the test fixture.

<a id="synthetic-layout-references"></a>

### References

- T. M. J. Fruchterman and E. M. Reingold, "Graph drawing by force-directed
  placement," Software: Practice and Experience, 1991.
