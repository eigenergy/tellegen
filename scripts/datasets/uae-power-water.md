# Cooling and water demand in the UAE example

In the [power and water example](https://tellegen.dev/water-visible/),
a 100 MW computing load with an evaporative cooling ratio of 1.25 draws
125 MW at the facility. At 1.8 L/kWh it uses **5,400 m³ of cooling water
per day**. The electricity to produce and deliver that water can fall on
other substations. Both ratios are example assumptions.

The [network and day](../../apps/web/static/examples/uae/) and the
[synthetic water network](uae-water-network.md) supply the inputs.
The implementation uses [facility demand](../../apps/web/src/lib/demos/shared/datacenter.ts),
[hourly networks](../../apps/web/src/lib/demos/shared/hour.ts) and
[scenario comparison](../../apps/web/src/lib/demos/shared/scenario.svelte.ts).

## A day of the grid

Solve [DC OPF](../../docs/src/formulations.md) for each hour $t = 0, \dots, 23$
of a typical day ([`day.json`](../../apps/web/static/examples/uae/day.json), Gulf Standard Time). For a bus without its own hourly series, scale demand by the day's shape
$\sigma(t)$, and each solar plant can produce at most its installed capacity
$G_j$ times the available fraction $\rho(t)$.

$$ d_i(t) = \sigma(t)\,d_i, \qquad \bar g_j(t) = \rho(t)\,G_j \ \text{ for solar plants}. $$

$C^\star_t(d)$ is the lowest generation cost in hour $t$, in dollars per hour,
that meets demand $d$ at every substation.

$$ C^\star_t(d) = \min_{g,\,\theta} \sum_j C_j(g_j) $$

subject to the nodal balances, branch limits and generator bounds.

$$ \sum_{j \text{ at } i} g_j - (B\theta)_i = d_i \quad (\text{price } \lambda_i(t)), \qquad |f_\ell| \le \bar f_\ell, \qquad \underline g_j \le g_j \le \bar g_j(t). $$

The price $\lambda_i(t)$, in dollars per MWh, is the multiplier on substation
$i$'s balance. Each technology has a fixed cost coefficient. Changes in
demand, solar availability and binding constraints can still change prices.

## A data center

A data center runs a computing load $P$ (MW) at substation $s$. Its cooling
choice $c$ is air, or evaporative with public water, its own desalination or
recycled water (treated wastewater, which UAE district cooling uses).

| Symbol | Meaning | Unit | Source in the code |
| --- | --- | --- | --- |
| $r(c)$ | electricity drawn per MW of computing, cooling included | MW/MW | `pueDry`, `pueEvaporative` |
| $w(c)$ | cooling water evaporated per kWh at the site, zero for air | L/kWh | `litresPerKwh` |
| $e_{\mathrm{own}}$ | electricity for the site's own reverse osmosis unit per m³ | kWh/m³ | `kwhPerM3` |
| $e_{\mathrm{rec}}$ | electricity to treat and deliver recycled water per m³ | kWh/m³ | `kwhPerM3Recycled` |
| $e_k$ | electricity for water plant $k$ per m³, by its technology | kWh/m³ | `kwh_per_m3` in `plants.json` |
| $Q_k$ | capacity of water plant $k$ | m³/day | `capacity_m3_day` in `plants.json` |

The facility draws the following power in MW.

$$ E_{\mathrm{fac}} = r(c)\,P. $$

A continuous MW uses 24,000 kWh per day. Cooling water in m³/day is

$$ W = 24\,w(c)\,E_{\mathrm{fac}}, \qquad w(\text{air}) = 0. $$

At an intensity of $e$ kWh/m³, the water supply draws a daily average of

$$ E_W(e) = \frac{e\,W}{24\,000} = \frac{w\,e}{1000}\,E_{\mathrm{fac}}. $$

## Allocate demand by bus

Write $a_i$ for the electricity allocated to bus $i$ per cubic metre of
cooling water (kWh/m³). The extra demand, in MW, is

$$ \Delta d_i = \mathbf{1}_{i=s} E_{\mathrm{fac}} + \frac{a_i W}{24\,000}. $$

- **Air cooling** uses no cooling water. Only the facility load remains.
- **Own desalination** and **recycled water** use the site's bus for
  $e_{\mathrm{own}}$ or $e_{\mathrm{rec}}$. The grid has no separate
  model for recycled-water treatment plants.
- **Public supply in the UAE** uses the sustained electricity per m³ at
  each delivery point. The example sums the positive `delivered_by_bus`
  values to get `marginalKwhPerM3` and divides each by that sum to get
  `busShare`. Their product at bus $i$ gives $a_i$, including pumping and
  desalination (`includesProduction`). The first-day series includes the
  effect of water drawn from storage and does not enter this allocation.
- When production is separate, add $\phi_k e_k$ at the bus of each
  connected plant $k$, with $\phi_k=Q_k/\sum_m Q_m$ over connected
  capacity. A treatment intensity override replaces $e_k$ when configured.
  With no delivery point this capacity allocation supplies the whole term.
  For a local supply outside the network, assign the intensity to the
  site's bus, including the capacity-weighted treatment average where
  applicable.

Sum the contributions bus by bus across data centers. Each center adds
the same MW in every hour. The hydraulic day and its delivery intensities
are precomputed. Changing a facility does not optimize pump schedules.

## Cost over the day

The cost of a data center's cooling choice, in dollars per day, is what it
adds to the lowest generation cost in each hour, with the other data centers'
demand $\Delta d^{\mathrm{o}}$ in place.

$$ \Delta C = \sum_{t=0}^{23} \Bigl[ C^\star_t\bigl(d(t) + \Delta d^{\mathrm{o}} + \Delta d\bigr) - C^\star_t\bigl(d(t) + \Delta d^{\mathrm{o}}\bigr) \Bigr]. $$

If a required hourly calculation fails, the daily cost is unavailable.

## Break-even water price

Air cooling uses no public water but more electricity. It is the cheaper
choice once public water costs more than $\pi^\star$ dollars per m³.

$$ \pi^\star = \frac{\Delta C_{\text{air}} - \Delta C_{\text{evap}}}{W_{\text{evap}}}. $$

The demo reports it only when air both costs more to run and saves water.

## One more MW of computing

At a differentiable dispatch point,
$\lambda_i(t)=\partial C^\star_t/\partial d_i$. Hold the cooling choice
and delivery intensities fixed. The chain rule gives

$$
\frac{\partial \Delta C}{\partial P}
 = \sum_{t=0}^{23}\sum_i\lambda_i(t)\frac{\partial\Delta d_i}{\partial P}
 = r\sum_{t=0}^{23}\left(\lambda_s(t)+\frac{w}{1000}\sum_i a_i\lambda_i(t)\right).
$$

The first term prices facility power. The second prices water production
and delivery at the buses where each draws its power. Use prices with all
chosen centers in place. Divide by 24 to express the change in daily cost
in dollars per MWh of computing. An extra MW over the full day might
cross a dispatch breakpoint. Solve the day again to check a finite change.

$$
\frac{\partial W}{\partial P} = 24 w r, \qquad
\frac{\partial \lambda_s(t)}{\partial P} =
\sum_i \frac{\partial \lambda_s(t)}{\partial d_i}
\frac{\partial \Delta d_i}{\partial P}.
$$

The water derivative has units m³/day per MW. The second expression
uses [DC OPF price sensitivities](../../docs/src/sensitivity-interface.md)
and gives a local price response in dollars per MWh per MW. The panel
reports the cost and water derivatives.
