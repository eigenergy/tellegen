import type { LearnNoteSource } from '../types.js';

// The DC OPF as crates/tellegen/src/problem/dc.rs assembles it, and the price as
// `nodal_marginal_values` reads it out. docs/src/formulations.md states the same.
const note: LearnNoteSource = {
	id: 'dcopf',
	title: 'DC optimal power flow and prices',
	summary:
		'Choose how much each generator produces so that demand is met at the lowest cost without overloading any line.',
	sections: [
		{
			heading: 'Lowest cost',
			text: 'Each generator {g} has a cost curve, quadratic here; a piecewise linear curve works the same way. The calculation makes the total as small as it can.',
			equations: [
				String.raw`\min_{\sym{g}{g},\,\sym{theta}{\theta}}\ \sum_{j} \left(\sym{c}{c_{2,j}}\,\sym{g}{g_j}^2 + \sym{c}{c_{1,j}}\,\sym{g}{g_j} + \sym{c}{c_{0,j}}\right)`
			]
		},
		{
			heading: 'Flow on each line',
			text: 'A line carries power from the bus with the larger voltage angle {theta} to the smaller one. The flow is the angle difference times the line’s susceptance {b}.',
			equations: [
				String.raw`\sym{f}{f_\ell} = \sym{b}{b_\ell}\,\bigl(\sym{theta}{\theta_i} - \sym{theta}{\theta_k}\bigr)\quad\text{for line } \ell \text{ from bus } i \text{ to bus } k`
			]
		},
		{
			heading: 'Balance at every bus',
			text: 'Generation at a bus, less the net flow leaving it, equals its demand {d}. One bus in each island holds angle zero.',
			equations: [
				String.raw`\sum_{j \in \sym{Gi}{\mathcal{G}_i}} \sym{g}{g_j} - (\sym{B}{B}\,\sym{theta}{\theta})_i = \sym{d}{d_i}`,
				String.raw`\sym{B}{B} = \sym{A}{A}^{\top} \operatorname{diag}(\sym{b}{b})\, \sym{A}{A}, \qquad \sym{theta}{\theta_{\mathrm{ref}}} = 0`
			]
		},
		{
			heading: 'Limits',
			text: 'No line carries more than its rating {fmax} in either direction. Each generator stays within its range.',
			equations: [
				String.raw`-\sym{fmax}{\bar f_\ell} \le \sym{f}{f_\ell} \le \sym{fmax}{\bar f_\ell}, \qquad \sym{gmin}{\underline{g}_j} \le \sym{g}{g_j} \le \sym{gmax}{\bar g_j}`
			]
		},
		{
			heading: 'Price',
			text: 'The price {lambda} at a bus is what one more MW of demand there adds to the lowest cost {Cstar}. It is the multiplier on that bus’s balance.',
			equations: [
				String.raw`\sym{lambda}{\lambda_i} = \frac{\partial \sym{Cstar}{C^\star}}{\partial \sym{d}{d_i}}`
			]
		},
		{
			heading: 'Why prices differ',
			text: 'With no line at its limit, every bus has the reference price. Each line at its limit moves a bus’s price by its shadow price {mu} times how much an injection there loads it {s}.',
			equations: [
				String.raw`\sym{lambda}{\lambda_i} = \sym{lambda}{\lambda_r} - \sum_{\ell} \sym{mu}{\mu_\ell}\, \sym{s}{s_{\ell i}}`
			]
		},
		{
			heading: 'How the solution moves',
			text: 'At the optimum the optimality conditions {K} hold, so differentiating them gives how the solution {z} moves with a demand or a rating {p}. The result holds while the same limits stay binding.',
			equations: [
				String.raw`\sym{K}{K}(\sym{z}{z}, \sym{p}{p}) = 0 \;\Longrightarrow\; \frac{d\sym{z}{z}}{d\sym{p}{p}} = -\left(\frac{\partial \sym{K}{K}}{\partial \sym{z}{z}}\right)^{-1} \frac{\partial \sym{K}{K}}{\partial \sym{p}{p}}`
			]
		},
		{
			heading: 'What the readout shows',
			text: 'Select a bus and the map shows {dlambda-dd} at every bus i. Select a line and it shows {dlambda-dfmax}.',
			equations: [
				String.raw`\sym{dlambda-dd}{\frac{\partial \lambda_i}{\partial d_k}} = \frac{\partial^2 \sym{Cstar}{C^\star}}{\partial \sym{d}{d_i}\,\partial \sym{d}{d_k}}, \qquad \sym{dlambda-dfmax}{\frac{\partial \lambda_i}{\partial \bar f_\ell}} = -\frac{\partial \sym{mu}{\mu_\ell}}{\partial \sym{d}{d_i}}`
			]
		}
	],
	symbols: [
		{ id: 'g', tex: String.raw`g_j`, meaning: 'Output of generator j', unit: 'MW' },
		{
			id: 'c',
			tex: String.raw`c_{2,j},\ c_{1,j},\ c_{0,j}`,
			meaning: 'Cost curve of generator j: its quadratic, linear and fixed parts',
			unit: '$/MW²h, $/MWh, $/h'
		},
		{ id: 'theta', tex: String.raw`\theta_i`, meaning: 'Voltage angle at bus i', unit: 'rad' },
		{ id: 'f', tex: String.raw`f_\ell`, meaning: 'Flow on line ℓ, from its from bus', unit: 'MW' },
		{ id: 'b', tex: String.raw`b_\ell`, meaning: 'Susceptance of line ℓ', unit: 'MW/rad' },
		{
			id: 'B',
			tex: String.raw`B`,
			meaning: 'Network matrix: entry i of Bθ is the net flow leaving bus i',
			unit: 'MW/rad'
		},
		{ id: 'A', tex: String.raw`A`, meaning: 'Which two buses each line connects' },
		{ id: 'Gi', tex: String.raw`\mathcal{G}_i`, meaning: 'Generators at bus i' },
		{ id: 'd', tex: String.raw`d_i`, meaning: 'Demand at bus i', unit: 'MW' },
		{ id: 'fmax', tex: String.raw`\bar f_\ell`, meaning: 'Rating of line ℓ', unit: 'MW' },
		{
			id: 'gmin',
			tex: String.raw`\underline{g}_j`,
			meaning: 'Lowest output of generator j',
			unit: 'MW'
		},
		{ id: 'gmax', tex: String.raw`\bar g_j`, meaning: 'Highest output of generator j', unit: 'MW' },
		{ id: 'Cstar', tex: String.raw`C^\star`, meaning: 'Lowest total generation cost', unit: '$/h' },
		{ id: 'lambda', tex: String.raw`\lambda_i`, meaning: 'Price at bus i', unit: '$/MWh' },
		{
			id: 'mu',
			tex: String.raw`\mu_\ell`,
			meaning: 'Shadow price of line ℓ: the cost one more MW of rating would save',
			unit: '$/MWh'
		},
		{
			id: 's',
			tex: String.raw`s_{\ell i}`,
			meaning:
				'Change in flow on line ℓ per MW put in at bus i and taken out at the reference bus r'
		},
		{
			id: 'K',
			tex: String.raw`K`,
			meaning: 'Optimality conditions: balance, flows, binding limits, and cost balanced by prices'
		},
		{
			id: 'z',
			tex: String.raw`z`,
			meaning: 'Everything the calculation solves for: outputs, angles, flows and multipliers'
		},
		{ id: 'p', tex: String.raw`p`, meaning: 'What changes: a demand or a line rating', unit: 'MW' }
	],
	sensitivities: [
		{
			id: 'dlambda-dd',
			tex: String.raw`\partial \lambda_i / \partial d_k`,
			meaning: 'Change in the price at bus i when demand at the selected bus k rises by 1 MW',
			unit: '$/MWh per MW'
		},
		{
			id: 'dlambda-dfmax',
			tex: String.raw`\partial \lambda_i / \partial \bar f_\ell`,
			meaning: 'Change in the price at bus i when the selected line’s rating rises by 1 MW',
			unit: '$/MWh per MW'
		}
	]
};

export default note;
