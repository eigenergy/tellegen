import type { LearnNoteSource, LearnSection } from '@tellegen/svelte';

// The model as `footprint()` and `centersDeltas()` in ../../../shared/datacenter.ts, `hourModule()`
// in ../../../shared/hour.ts and `Scenario.compare()` in ../../../shared/scenario.svelte.ts compute it.
// docs/src/uae-power-water.md states the same.

const grid: LearnSection[] = [
	{
		heading: 'A day of the grid',
		text: 'The grid is solved for each hour {t} of a typical day. Every demand follows the day’s shape {sigma}, and solar plants produce at most their capacity {G} times the sun’s share {rho}.',
		equations: [
			String.raw`\sym{d}{d_i}(\sym{t}{t}) = \sym{sigma}{\sigma(t)}\,\sym{d}{d_i}, \qquad \sym{gmax}{\bar g_j}(\sym{t}{t}) = \sym{rho}{\rho(t)}\,\sym{G}{G_j}\ \text{ for solar plants}`
		]
	},
	{
		heading: 'Each hour',
		text: 'Each hour finds the lowest generation cost {Cstar} that meets the demand at every substation. The price {lambda} at a substation is the multiplier on its balance.',
		equations: [
			String.raw`\sym{Cstar}{C^\star_t}(\sym{d}{d}) = \min_{\sym{g}{g},\,\sym{theta}{\theta}}\ \sum_j \sym{Cj}{C_j}(\sym{g}{g_j})`,
			String.raw`\begin{aligned} \textstyle\sum_{j \text{ at } i} \sym{g}{g_j} - (\sym{B}{B}\,\sym{theta}{\theta})_i &= \sym{d}{d_i} &&\text{price } \sym{lambda}{\lambda_i(t)} \\ |\sym{f}{f_\ell}| &\le \sym{fmax}{\bar f_\ell} \\ \sym{gmin}{\underline g_j} \le \sym{g}{g_j} &\le \sym{gmax}{\bar g_j}(\sym{t}{t}) \end{aligned}`
		]
	}
];

const dataCenter: LearnSection[] = [
	{
		heading: 'Electricity for computing and cooling',
		text: 'A data center runs a computing load {P} at substation {s}. Its cooling choice {c} sets the power ratio {r}: electricity drawn per MW of computing.',
		equations: [String.raw`\sym{Efac}{E_{\mathrm{fac}}} = \sym{r}{r}(\sym{c}{c})\,\sym{P}{P}`]
	},
	{
		heading: 'Cooling water',
		text: 'Evaporative cooling evaporates {w} for every kWh the site uses, and air cooling uses none. A MW running all day is 24,000 kWh.',
		equations: [
			String.raw`\sym{W}{W} = 24\,\sym{w}{w}(\sym{c}{c})\,\sym{Efac}{E_{\mathrm{fac}}}, \qquad \sym{w}{w}(\text{air}) = 0`
		]
	},
	{
		heading: 'Electricity to make the water',
		text: 'Making a cubic metre takes {e}, which depends on who makes it and how. Spread over the day, making the water {W} takes',
		equations: [
			String.raw`\sym{EW}{E_W}(\sym{e}{e}) = \frac{\sym{e}{e}\,\sym{W}{W}}{24\,000} = \frac{\sym{w}{w}\,\sym{e}{e}}{1000}\,\sym{Efac}{E_{\mathrm{fac}}}`
		]
	},
	{
		heading: 'Where the demand lands',
		text: 'Its own desalination runs at its substation with intensity {eown}. Recycled water takes {erec} to treat and deliver; the treatment plants are not in the grid model, so that electricity is drawn at the data center’s substation too. Public water comes from the plants on the grid, each making its capacity share {phi} at its own intensity {ek}.',
		equations: [
			String.raw`\sym{Dd}{\Delta d_s} = \sym{Efac}{E_{\mathrm{fac}}} + \sym{own}{\mathbf{1}_{\mathrm{own}}}\,\sym{EW}{E_W}(\sym{eown}{e_{\mathrm{own}}}) + \sym{rec}{\mathbf{1}_{\mathrm{rec}}}\,\sym{EW}{E_W}(\sym{erec}{e_{\mathrm{rec}}})`,
			String.raw`\sym{Dd}{\Delta d_k} = \sym{public}{\mathbf{1}_{\mathrm{public}}}\,\sym{EW}{E_W}(\sym{ek}{e_k})\,\sym{phi}{\phi_k}, \qquad \sym{phi}{\phi_k} = \frac{\sym{Q}{Q_k}}{\sum_m \sym{Q}{Q_m}}`
		]
	},
	{
		heading: 'Several data centers',
		text: 'Each data center adds its demand this way, and the additions sum substation by substation. The added demand is the same in every hour.',
		equations: [String.raw`\sym{Dd}{\Delta d} = \sum_{n} \sym{Dd}{\Delta d^{(n)}}`]
	}
];

// A water network (mass balance at junctions, head loss along pipes, pumps scheduled
// against hourly prices) would add its sections here, before the results.

const results: LearnSection[] = [
	{
		heading: 'Cost over the day',
		text: 'The cost of a data center’s cooling choice is what it adds to the lowest generation cost, hour by hour, with the other data centers {Dother} in place.',
		equations: [
			String.raw`\sym{DC}{\Delta C} = \sum_{\sym{t}{t}=0}^{23} \Bigl[\sym{Cstar}{C^\star_t}\bigl(\sym{d}{d}(\sym{t}{t}) + \sym{Dother}{\Delta d^{\mathrm{o}}} + \sym{Dd}{\Delta d}\bigr) - \sym{Cstar}{C^\star_t}\bigl(\sym{d}{d}(\sym{t}{t}) + \sym{Dother}{\Delta d^{\mathrm{o}}}\bigr)\Bigr]`
		]
	},
	{
		heading: 'Break-even water price',
		text: 'Air cooling uses no public water but more electricity. It is the cheaper choice once public water costs more than {pistar}.',
		equations: [
			String.raw`\sym{pistar}{\pi^\star} = \frac{\sym{DC}{\Delta C}_{\text{air}} - \sym{DC}{\Delta C}_{\text{evap}}}{\sym{W}{W}_{\text{evap}}}`
		]
	},
	{
		heading: 'One more MW of computing',
		text: 'While the same limits bind, each added MW costs the price {lambda} at every substation its demand lands on, in every hour. The water and the local price follow from the same shares. The Water panel shows the first divided by 24, as a cost per MWh, and the second; the change in the local price is not shown yet.',
		equations: [
			String.raw`\begin{aligned} \sym{dCdP}{\frac{\partial \Delta C}{\partial P}} &= \sum_{\sym{t}{t}} \sum_i \sym{lambda}{\lambda_i(t)}\,\frac{\partial \sym{Dd}{\Delta d_i}}{\partial \sym{P}{P}} \\ &= \sym{r}{r} \sum_{\sym{t}{t}} \Bigl[\sym{lambda}{\lambda_s(t)}\bigl(1 + \tfrac{\sym{w}{w}}{1000}(\sym{own}{\mathbf{1}_{\mathrm{own}}}\sym{eown}{e_{\mathrm{own}}} + \sym{rec}{\mathbf{1}_{\mathrm{rec}}}\sym{erec}{e_{\mathrm{rec}}})\bigr) \\ &\qquad + \sym{public}{\mathbf{1}_{\mathrm{public}}}\tfrac{\sym{w}{w}}{1000} \sum_k \sym{phi}{\phi_k}\,\sym{ek}{e_k}\,\sym{lambda}{\lambda_k(t)}\Bigr] \end{aligned}`,
			String.raw`\sym{dWdP}{\frac{\partial W}{\partial P}} = 24\,\sym{w}{w}\,\sym{r}{r}, \qquad \sym{dlambdadP}{\frac{\partial \lambda_s(t)}{\partial P}} = \sum_i \frac{\partial \sym{lambda}{\lambda_s(t)}}{\partial \sym{d}{d_i}}\,\frac{\partial \sym{Dd}{\Delta d_i}}{\partial \sym{P}{P}}`
		]
	}
];

const note: LearnNoteSource = {
	id: 'uae-power-water',
	title: 'Power and water for a data center',
	summary:
		'Add data centers to the UAE grid, work out the electricity and water their cooling needs, and solve a day of the grid again to see what it costs.',
	sections: [...grid, ...dataCenter, ...results],
	symbols: [
		{ id: 't', tex: 't', meaning: 'Hour of the day, 0 to 23, Gulf Standard Time' },
		{
			id: 'sigma',
			tex: String.raw`\sigma(t)`,
			meaning: 'Demand in hour t as a share of the peak hour the case holds'
		},
		{
			id: 'rho',
			tex: String.raw`\rho(t)`,
			meaning: 'Solar output in hour t per MW of installed solar'
		},
		{ id: 'G', tex: 'G_j', meaning: 'Installed capacity of solar plant j', unit: 'MW' },
		{ id: 'P', tex: 'P', meaning: 'Computing load of the data center', unit: 'MW' },
		{ id: 's', tex: 's', meaning: 'Substation the data center connects to' },
		{
			id: 'c',
			tex: 'c',
			meaning:
				'Cooling choice: air, or evaporative with public water, its own desalination or recycled water'
		},
		{
			id: 'r',
			tex: 'r(c)',
			meaning: 'Power ratio: electricity drawn per MW of computing, cooling included',
			unit: 'MW/MW'
		},
		{
			id: 'Efac',
			tex: String.raw`E_{\mathrm{fac}}`,
			meaning: 'Electricity the site draws for computing and cooling',
			unit: 'MW'
		},
		{
			id: 'w',
			tex: 'w(c)',
			meaning: 'Cooling water evaporated per kWh the site uses',
			unit: 'L/kWh'
		},
		{ id: 'W', tex: 'W', meaning: 'Cooling water used', unit: 'm³/day' },
		{
			id: 'e',
			tex: 'e',
			meaning: 'Electricity to make one cubic metre of water',
			unit: 'kWh/m³'
		},
		{
			id: 'eown',
			tex: String.raw`e_{\mathrm{own}}`,
			meaning: 'Electricity for the site’s own reverse osmosis unit to make one cubic metre',
			unit: 'kWh/m³'
		},
		{
			id: 'erec',
			tex: String.raw`e_{\mathrm{rec}}`,
			meaning: 'Electricity to treat one cubic metre of wastewater for reuse and deliver it',
			unit: 'kWh/m³'
		},
		{
			id: 'ek',
			tex: 'e_k',
			meaning: 'Electricity for water plant k to make one cubic metre, by its technology',
			unit: 'kWh/m³'
		},
		{ id: 'EW', tex: 'E_W(e)', meaning: 'Electricity to make the cooling water', unit: 'MW' },
		{ id: 'Q', tex: 'Q_k', meaning: 'Capacity of water plant k on the grid', unit: 'm³/day' },
		{
			id: 'phi',
			tex: String.raw`\phi_k`,
			meaning: 'Share of the public water that plant k makes, by capacity'
		},
		{
			id: 'own',
			tex: String.raw`\mathbf{1}_{\mathrm{own}}`,
			meaning: '1 when the data center makes its own water, otherwise 0'
		},
		{
			id: 'rec',
			tex: String.raw`\mathbf{1}_{\mathrm{rec}}`,
			meaning: '1 when it cools with recycled water, otherwise 0'
		},
		{
			id: 'public',
			tex: String.raw`\mathbf{1}_{\mathrm{public}}`,
			meaning: '1 when it takes public water, otherwise 0'
		},
		{
			id: 'Dd',
			tex: String.raw`\Delta d_i`,
			meaning:
				'Demand added at substation i: the data center’s own substation s, or the substation of water plant k',
			unit: 'MW'
		},
		{
			id: 'Dother',
			tex: String.raw`\Delta d^{\mathrm{o}}`,
			meaning: 'Demand the other data centers add with their chosen cooling',
			unit: 'MW'
		},
		{
			id: 'd',
			tex: 'd_i',
			meaning: 'Demand at substation i in the peak hour, before any data center',
			unit: 'MW'
		},
		{ id: 'g', tex: 'g_j', meaning: 'Output of generator j', unit: 'MW' },
		{
			id: 'Cj',
			tex: String.raw`C_j(g_j)`,
			meaning: 'Cost of running generator j at that output',
			unit: '$/h'
		},
		{
			id: 'theta',
			tex: String.raw`\theta_i`,
			meaning: 'Voltage angle at substation i',
			unit: 'rad'
		},
		{
			id: 'B',
			tex: 'B',
			meaning: 'Network matrix: entry i of Bθ is the net flow leaving substation i',
			unit: 'MW/rad'
		},
		{ id: 'f', tex: String.raw`f_\ell`, meaning: 'Flow on line ℓ', unit: 'MW' },
		{ id: 'fmax', tex: String.raw`\bar f_\ell`, meaning: 'Rating of line ℓ', unit: 'MW' },
		{
			id: 'gmin',
			tex: String.raw`\underline g_j`,
			meaning: 'Lowest output of generator j',
			unit: 'MW'
		},
		{
			id: 'gmax',
			tex: String.raw`\bar g_j`,
			meaning: 'Highest output of generator j; for a solar plant, in hour t',
			unit: 'MW'
		},
		{
			id: 'Cstar',
			tex: String.raw`C^\star_t(d)`,
			meaning: 'Lowest generation cost in hour t for demand d',
			unit: '$/h'
		},
		{
			id: 'lambda',
			tex: String.raw`\lambda_i(t)`,
			meaning: 'Price at substation i in hour t',
			unit: '$/MWh'
		},
		{
			id: 'DC',
			tex: String.raw`\Delta C`,
			meaning: 'Generation cost the data center adds over the day',
			unit: '$/day'
		},
		{
			id: 'pistar',
			tex: String.raw`\pi^\star`,
			meaning:
				'Public water price above which air cooling costs less overall; none when air costs no more or saves no water',
			unit: '$/m³'
		}
	],
	sensitivities: [
		{
			id: 'dCdP',
			tex: String.raw`\partial \Delta C / \partial P`,
			meaning: 'Cost of one more MW of computing over the day',
			unit: '$/day per MW'
		},
		{
			id: 'dWdP',
			tex: String.raw`\partial W / \partial P`,
			meaning: 'Cooling water for one more MW of computing',
			unit: 'm³/day per MW'
		},
		{
			id: 'dlambdadP',
			tex: String.raw`\partial \lambda_s(t) / \partial P`,
			meaning: 'Change in the price at the data center’s substation in hour t for one more MW',
			unit: '$/MWh per MW'
		}
	]
};

export default note;
