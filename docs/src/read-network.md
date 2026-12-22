# Read the network

Start in **Network**. Check the case, calculation and solution status.
Then choose **Peak loading** or a line in the results to locate it on the
network. A geographic view uses coordinates. A
[single-line diagram](transmission-diagrams.md) can also lay out a
network from connectivity alone.

## Follow the power

Select a branch and check both bus numbers. On parallel circuits, check
the circuit identifier. An arrow gives the **direction of active power**
in MW. If a short line has no arrow, zoom in or inspect the numerical
reading. Missing direction alone tells you nothing about the magnitude.

On the map, arrows travel in the direction of flow. Their speed does
not measure MW. Select a line to read its transfer. Use **Pause flow
arrows** beside **MW** to hold the arrows still. They also stay still
when your device requests reduced motion. **Hide map scales** frees up
map space and keeps the current bus color variable selected.

The pale track widens with the rating. Its fill widens with loading.
**Amber** starts at 90%. **Red** starts at the rating, within numerical
tolerance, and continues above it. At 100% the fill spans the track.
Above 100% it extends past the edges. Widths have limits so that small
flows remain visible. Use the selection inspector for the exact reading.

| Measurement | Example | Interpretation |
| --- | ---: | --- |
| Active flow | 98 MW | Power transferred in the indicated direction |
| DC rating | 100 MW | Limit used to calculate loading |
| Loading | 98% | Magnitude of the flow divided by the rating |
| Margin | 2 MW | Rating minus the magnitude of the flow |

For an AC apparent-power rating, compare **MVA** at the limiting
terminal with the MVA rating. An arrow still indicates active power in
MW. An AC line can draw reactive power and incur losses, so the two
terminals need not have the same magnitude. An open line carries no
transfer. An unrated line can carry power without a loading percentage.

Red alone cannot tell you whether a limit is **binding**. A power flow
can exceed a rating. In an OPF, check the enforced limits, binding
constraints and [shadow prices](formulations.md#linear-constraints).
A binding limit can have a zero shadow price. Congestion can separate
nodal prices. Losses can also affect AC prices.

## Inspect a bus

Select the bus or press **/**, enter its name or number, and press
**Enter**. Read its ID and nominal kV before making an edit. Switch the
**Bus color** variable to change the map without recalculating. Look
for the scales above the map or in **Network** when space is tight.

| Variable | Quantity |
| --- | --- |
| Price | Locational marginal price, the change in the objective per additional MW of demand at that bus. Dollar costs per hour give dollars per MWh |
| Angle | Bus voltage phase angle in radians relative to the reference for its island |
| Voltage | Voltage magnitude in per unit of the base voltage. At a 230 kV bus, 0.98 pu corresponds to 225.4 kV |
| Demand | Active demand in MW including accepted edits |

Only available variables appear. Check how many buses have prices before
assuming a single price applies everywhere. When bus size varies with
power, it uses the larger of demand and generation in the network data.
Uniform size removes this encoding. Read the value in the inspector to
distinguish a large generator from a large load.

## Change demand

In the [Michigan example](first-study.md), select **Lansing**, bus 7.
Enter **1** in **Exact change (MW)** and choose **Set demand**.
Demand rises from 28 MW to 29 MW. Wait for the solve to finish. Entering
**2** now sets a total increase of 2 MW from the original case, for a
new demand of 30 MW.

With a **linear estimate**, rings mark buses where generation responds.
Read **Generation change** for the net MW at each listed bus. Several
units at a bus can respond, in either direction. If some buses are omitted, a
final row gives their net change. Drag to preview the change and release to solve.
At a limit or cost breakpoint a different generator can supply the
next MW. If no estimate is available, use **Set demand** to solve.

With **Price** selected, check the scale title. When **Price change**
appears, colors show the effect on each bus price per MW of added
demand, per MW of DC rating or per MVA of AC rating, depending on the
selection. During a drag the scale shows the estimated change in price
for the proposed step, in dollars per MWh when costs are in dollars.
Clear the selection to read prices at the solved operating point.

Use **Reset demand** to remove the edit. **Clear** dismisses the selection.
Use [Compare](studies.md#compare-scenarios) to try alternatives
from the same starting point without changing the live case.
