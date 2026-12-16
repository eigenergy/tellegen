# UAE power and water

The UAE demo (`/water-visible/`) adds data centers to the UAE grid, works out
the electricity and water their cooling needs, and solves a day of the grid
again to see what it costs. This page states the model as `footprint()` and
`centersDeltas()` in `apps/web/src/lib/demos/shared/datacenter.ts`, `hourModule()` in
`apps/web/src/lib/demos/shared/hour.ts` and `Scenario.compare()` in
`apps/web/src/lib/demos/shared/scenario.svelte.ts` compute it. The demo's Learn more
panel shows the same equations.

## A day of the grid

The grid is a [DC OPF](formulations.md), solved for each hour $t = 0, \dots, 23$
of a typical day (`examples/uae/day.json`, Gulf Standard Time). The case holds
the peak hour. In hour $t$ every demand is scaled by the day's shape
$\sigma(t)$, and each solar plant can produce at most its installed capacity
$G_j$ times the sun's share $\rho(t)$:

$$ d_i(t) = \sigma(t)\,d_i, \qquad \bar g_j(t) = \rho(t)\,G_j \ \text{ for solar plants}. $$

$C^\star_t(d)$ is the lowest generation cost in hour $t$, in dollars per hour,
that meets demand $d$ at every substation:

$$ C^\star_t(d) = \min_{g,\,\theta} \sum_j C_j(g_j) $$

subject to

$$ \sum_{j \text{ at } i} g_j - (B\theta)_i = d_i \quad (\text{price } \lambda_i(t)), \qquad |f_\ell| \le \bar f_\ell, \qquad \underline g_j \le g_j \le \bar g_j(t). $$

The price $\lambda_i(t)$, in dollars per MWh, is the multiplier on substation
$i$'s balance. In this dataset each technology has one fixed cost, and the
prices do not change from hour to hour.

## A data center

A data center runs a computing load $P$ (MW) at substation $s$. Its cooling
choice $c$ is air, or evaporative with public water, its own desalination or
recycled water (treated wastewater, which UAE district cooling uses).

| Symbol | Meaning | Unit | Source in the code |
| --- | --- | --- | --- |
| $r(c)$ | electricity drawn per MW of computing, cooling included | MW/MW | `pueDry`, `pueEvaporative` |
| $w(c)$ | cooling water evaporated per kWh the site uses; 0 for air | L/kWh | `litresPerKwh` |
| $e_{\mathrm{own}}$ | electricity for the site's own reverse osmosis unit per m³ | kWh/m³ | `kwhPerM3` |
| $e_{\mathrm{rec}}$ | electricity to treat and deliver recycled water per m³ | kWh/m³ | `kwhPerM3Recycled` |
| $e_k$ | electricity for water plant $k$ per m³, by its technology | kWh/m³ | `kwh_per_m3` in `plants.json` |
| $Q_k$ | capacity of water plant $k$ | m³/day | `capacity_m3_day` in `plants.json` |

Electricity for computing and cooling, MW:

$$ E_{\mathrm{fac}} = r(c)\,P. $$

Cooling water, m³/day, since a MW running all day is 24,000 kWh:

$$ W = 24\,w(c)\,E_{\mathrm{fac}}, \qquad w(\text{air}) = 0. $$

Electricity to make that water at intensity $e$, MW, spread over the day:

$$ E_W(e) = \frac{e\,W}{24\,000} = \frac{w\,e}{1000}\,E_{\mathrm{fac}}. $$

## Where the demand lands

Its own desalination runs at its own substation. The plants that treat
recycled water are not in the grid model, so the electricity to treat and
deliver it is drawn at the data center's substation as well. Public water comes
from the water plants on the grid, each making its capacity share $\phi_k$ at
its own intensity:

$$ \Delta d_s = E_{\mathrm{fac}} + \mathbf{1}_{\mathrm{own}}\,E_W(e_{\mathrm{own}}) + \mathbf{1}_{\mathrm{rec}}\,E_W(e_{\mathrm{rec}}), \qquad
\Delta d_k = \mathbf{1}_{\mathrm{public}}\,E_W(e_k)\,\phi_k, \qquad
\phi_k = \frac{Q_k}{\sum_m Q_m}, $$

where the sum runs over the plants with a substation on the grid. Air cooling
adds only $E_{\mathrm{fac}}$. Several data centers add their demand substation
by substation, $\Delta d = \sum_n \Delta d^{(n)}$, and the added demand is the
same in every hour.

## Cost over the day

The cost of a data center's cooling choice, in dollars per day, is what it
adds to the lowest generation cost in each hour, with the other data centers'
demand $\Delta d^{\mathrm{o}}$ in place:

$$ \Delta C = \sum_{t=0}^{23} \Bigl[ C^\star_t\bigl(d(t) + \Delta d^{\mathrm{o}} + \Delta d\bigr) - C^\star_t\bigl(d(t) + \Delta d^{\mathrm{o}}\bigr) \Bigr]. $$

A choice the grid cannot serve in some hour has no cost and is reported as not
solving.

## Break-even water price

Air cooling uses no public water but more electricity. It is the cheaper
choice once public water costs more than $\pi^\star$ dollars per m³:

$$ \pi^\star = \frac{\Delta C_{\text{air}} - \Delta C_{\text{evap}}}{W_{\text{evap}}}. $$

The demo reports it only when air both costs more to run and saves water.

## One more MW of computing

While the same limits bind, $\lambda_i(t) = \partial C^\star_t/\partial d_i$,
so an added MW of computing costs the price at every substation its demand
lands on, in every hour:

$$ \frac{\partial \Delta C}{\partial P} = \sum_t \sum_i \lambda_i(t) \frac{\partial \Delta d_i}{\partial P}
= r \sum_t \Bigl[ \lambda_s(t)\Bigl(1 + \frac{w}{1000}\bigl(\mathbf{1}_{\mathrm{own}}\,e_{\mathrm{own}} + \mathbf{1}_{\mathrm{rec}}\,e_{\mathrm{rec}}\bigr)\Bigr) + \mathbf{1}_{\mathrm{public}}\frac{w}{1000} \sum_k \phi_k\,e_k\,\lambda_k(t) \Bigr], $$

$$ \frac{\partial W}{\partial P} = 24\,w\,r, \qquad
\frac{\partial \lambda_s(t)}{\partial P} = \sum_i \frac{\partial \lambda_s(t)}{\partial d_i}\,\frac{\partial \Delta d_i}{\partial P}. $$

The prices are those with every data center in place. The price derivatives
$\partial \lambda_s/\partial d_i$ are the DC OPF sensitivities of
[the sensitivity interface](sensitivity-interface.md). The Water panel shows
the first divided by 24, as the cost of one more MW of computing in dollars per
MWh, and the second, in m³/day per MW; its tests check the first against
solving the day again with one more MW. It does not show the change in the
local price yet.
