import type { LearnNoteSource, LearnSection } from '@tellegen/svelte';

// The model as `footprint()` and `centersDeltas()` in ../../../shared/datacenter.ts, `hourModule()`
// in ../../../shared/hour.ts and `Scenario.compare()` in ../../../shared/scenario.svelte.ts compute it.
// See shared/water.ts for the allocation and scripts/datasets/uae-power-water.md for the model.

const grid: LearnSection[] = [
	{
		heading: 'Hourly demand and solar output',
		text: 'The grid is solved for each hour {t} of a typical day. Every demand follows the day’s shape {sigma}, and solar plants produce at most their capacity {G} times the sun’s share {rho}.',
		equations: [
			String.raw`\sym{d}{d_i}(\sym{t}{t}) = \sym{sigma}{\sigma(t)}\,\sym{d}{d_i}, \qquad \sym{gmax}{\bar g_j}(\sym{t}{t}) = \sym{rho}{\rho(t)}\,\sym{G}{G_j}\ \text{ for solar plants}`
		]
	},
	{
		heading: 'DC optimal power flow',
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
		text: 'At substation {s}, the cooling choice {c} sets the power usage effectiveness {r}. Multiplying by the computing load {P} gives the facility demand.',
		equations: [String.raw`\sym{Efac}{E_{\mathrm{fac}}} = \sym{r}{r}(\sym{c}{c})\,\sym{P}{P}`]
	},
	{
		heading: 'Cooling water',
		text: 'Daily cooling water {W} depends on the facility demand and the water use {w} per kWh. Air cooling uses no water.',
		equations: [
			String.raw`\sym{W}{W} = 24\,\sym{w}{w}(\sym{c}{c})\,\sym{Efac}{E_{\mathrm{fac}}}, \qquad \sym{w}{w}(\text{air}) = 0`
		]
	},
	{
		heading: 'Desalination and pumping',
		text: 'The hydraulic model assigns the energy {e} for each cubic meter of public water to the buses supplying the plants and pumps. The allocation {ei} includes desalination. Without a modeled delivery point the plants share production in proportion to capacity.',
		equations: [
			String.raw`\sym{e}{e} = \sum_i \sym{ei}{e_{i,s}}, \qquad \sym{EW}{E_W} = \frac{\sym{e}{e}\,\sym{W}{W}}{24\,000}`
		]
	},
	{
		heading: 'Additional demand at each bus',
		text: 'The facility draws power at its own bus. For on-site desalination or recycled water the model also assigns all treatment and delivery energy to that bus. Air cooling uses no water.',
		equations: [
			String.raw`\sym{Dd}{\Delta d_i} = \sym{site}{\mathbf{1}_{i=s}}\,\sym{Efac}{E_{\mathrm{fac}}} + \frac{\sym{ei}{e_{i,s}}\,\sym{W}{W}}{24\,000}`
		]
	},
	{
		heading: 'Several data centers',
		text: 'Each data center adds its demand this way, and the additions sum substation by substation. The added demand is the same in every hour.',
		equations: [String.raw`\sym{Dd}{\Delta d} = \sum_{n} \sym{Dd}{\Delta d^{(n)}}`]
	}
];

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
		text: 'With the same binding limits, the marginal cost is the sum of each nodal price {lambda} times the added demand there. The Water panel averages the hourly costs over 24 hours to give dollars per MWh of computing.',
		equations: [
			String.raw`\frac{\partial \sym{Dd}{\Delta d_i}}{\partial \sym{P}{P}} = \sym{r}{r}\left(\sym{site}{\mathbf{1}_{i=s}} + \frac{\sym{w}{w}\,\sym{ei}{e_{i,s}}}{1000}\right)`,
			String.raw`\sym{dCdP}{\frac{\partial \Delta C}{\partial P}} = \sum_{\sym{t}{t}=0}^{23} \sum_i \sym{lambda}{\lambda_i(t)}\,\frac{\partial \sym{Dd}{\Delta d_i}}{\partial \sym{P}{P}}`,
			String.raw`\sym{dWdP}{\frac{\partial W}{\partial P}} = 24\,\sym{w}{w}\,\sym{r}{r}, \qquad \sym{dlambdadP}{\frac{\partial \lambda_s(t)}{\partial P}} = \sum_i \frac{\partial \sym{lambda}{\lambda_s(t)}}{\partial \sym{d}{d_i}}\,\frac{\partial \sym{Dd}{\Delta d_i}}{\partial \sym{P}{P}}`
		]
	}
];

const note: LearnNoteSource = {
	id: 'uae-power-water',
	title: 'Power and water for a data center',
	summary:
		'Compare cooling systems by adding their demand to the UAE grid and solving for each hour of a typical day.',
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
			meaning: 'Power usage effectiveness, including cooling',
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
			meaning: 'Electricity to produce and deliver one cubic meter of cooling water',
			unit: 'kWh/m³'
		},
		{
			id: 'ei',
			tex: 'e_{i,s}',
			meaning:
				'Electricity at bus i per cubic meter of cooling water delivered to the data center at bus s',
			unit: 'kWh/m³'
		},
		{
			id: 'EW',
			tex: 'E_W',
			meaning: 'Electricity to make the cooling water and deliver it, averaged over the day',
			unit: 'MW'
		},
		{
			id: 'site',
			tex: String.raw`\mathbf{1}_{i=s}`,
			meaning: '1 at the bus that supplies the data center, 0 elsewhere'
		},
		{
			id: 'Dd',
			tex: String.raw`\Delta d_i`,
			meaning: 'Demand added at bus i for computing, cooling, water production and pumping',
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
