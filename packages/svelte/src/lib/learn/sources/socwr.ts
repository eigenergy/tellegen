import type { LearnNoteSource } from '../types.js';

// The SOCWR relaxation as crates/tellegen/src/problem/conic.rs assembles it (`assemble_socwr`,
// `read_socwr`) over the network crates/tellegen/src/model/ac.rs prepares (`from_instance`,
// which has PowerIO synthesize a rating for an unrated branch), the response `socwr_assemble`
// in crates/tellegen/src/api.rs builds, and the price sensitivities crates/tellegen/src/sens/conic.rs
// differentiates from the conic KKT system.
const note: LearnNoteSource = {
	id: 'socwr',
	title: 'Relaxed AC optimal power flow (SOC)',
	summary:
		'Choose each generator’s active and reactive output at the lowest cost, with AC power flow relaxed to a convex program that Clarabel solves to optimality.',
	sections: [
		{
			heading: 'Products of voltages',
			text: 'Voltages enter only through each bus’s squared magnitude {w} and, on each branch, the real and imaginary parts {wr} and {wi} of the product of its end voltages. Power flow is linear in these products.',
			equations: [
				String.raw`\sym{w}{w_i} = |\sym{V}{V_i}|^2, \qquad \sym{wr}{w^R_\ell} + j\,\sym{wi}{w^I_\ell} = \sym{V}{V_f}\,\overline{\sym{V}{V_t}}`
			]
		},
		{
			heading: 'Lowest cost',
			text: 'The calculation minimizes the generators’ cost curves of active output {pg}. A convex piecewise linear curve enters through one extra variable per generator that lies above every segment.',
			equations: [
				String.raw`\min\ \sum_{j} \left(\sym{c}{c_{2,j}}\,\sym{pg}{p_j}^2 + \sym{c}{c_{1,j}}\,\sym{pg}{p_j} + \sym{c}{c_{0,j}}\right)`
			]
		},
		{
			heading: 'Flow at each branch end',
			text: 'The power entering a branch at each end is linear in the products, with the conductances {G} and susceptances {B} of the branch’s pi model. Transformer taps and phase shifts are inside these entries.',
			equations: [
				String.raw`\begin{aligned} \sym{sf}{p^f_\ell} &= \sym{G}{G_{ff}}\,\sym{w}{w_f} + \sym{G}{G_{ft}}\,\sym{wr}{w^R_\ell} + \sym{B}{B_{ft}}\,\sym{wi}{w^I_\ell} \\ \sym{sf}{q^f_\ell} &= -\sym{B}{B_{ff}}\,\sym{w}{w_f} - \sym{B}{B_{ft}}\,\sym{wr}{w^R_\ell} + \sym{G}{G_{ft}}\,\sym{wi}{w^I_\ell} \\ \sym{st}{p^t_\ell} &= \sym{G}{G_{tt}}\,\sym{w}{w_t} + \sym{G}{G_{tf}}\,\sym{wr}{w^R_\ell} - \sym{B}{B_{tf}}\,\sym{wi}{w^I_\ell} \\ \sym{st}{q^t_\ell} &= -\sym{B}{B_{tt}}\,\sym{w}{w_t} - \sym{B}{B_{tf}}\,\sym{wr}{w^R_\ell} - \sym{G}{G_{tf}}\,\sym{wi}{w^I_\ell} \end{aligned}`
			]
		},
		{
			heading: 'Balance at every bus',
			text: 'Generation at a bus, less the power entering its branches and its shunt {gs}, equals its demand {pd}. The same holds for reactive power.',
			equations: [
				String.raw`\sum_{j \in \sym{Gi}{\mathcal{G}_i}} \sym{pg}{p_j} - \sum_{\ell \text{ at } i} \sym{si}{p_\ell^{(i)}} - \sym{gs}{g^s_i}\,\sym{w}{w_i} = \sym{pd}{p^d_i}`,
				String.raw`\sum_{j \in \sym{Gi}{\mathcal{G}_i}} \sym{qg}{q_j} - \sum_{\ell \text{ at } i} \sym{si}{q_\ell^{(i)}} + \sym{gs}{b^s_i}\,\sym{w}{w_i} = \sym{pd}{q^d_i}`
			]
		},
		{
			heading: 'The relaxed constraint',
			text: 'Voltages that exist satisfy this with equality, and the relaxation asks only for the inequality, a second-order cone. The relaxed program therefore admits every AC operating point, so its optimum costs no more than any of them under the same limits.',
			equations: [
				String.raw`(\sym{wr}{w^R_\ell})^2 + (\sym{wi}{w^I_\ell})^2 \le \sym{w}{w_f}\,\sym{w}{w_t}`
			]
		},
		{
			heading: 'Limits',
			text: 'Magnitudes, outputs and the apparent power at each branch end stay within their limits, and an angle limit {thetamax} bounds the ratio of {wi} to {wr}. A branch with no rating gets one that PowerIO derives from its admittance, voltage bands and angle limits.',
			equations: [
				String.raw`\sym{vmax}{\underline v_i}^2 \le \sym{w}{w_i} \le \sym{vmax}{\bar v_i}^2, \qquad \sym{gmax}{\underline p_j} \le \sym{pg}{p_j} \le \sym{gmax}{\bar p_j}, \qquad \sym{gmax}{\underline q_j} \le \sym{qg}{q_j} \le \sym{gmax}{\bar q_j}`,
				String.raw`(\sym{sf}{p^f_\ell})^2 + (\sym{sf}{q^f_\ell})^2 \le \sym{smax}{\bar s_\ell}^2, \qquad (\sym{st}{p^t_\ell})^2 + (\sym{st}{q^t_\ell})^2 \le \sym{smax}{\bar s_\ell}^2`,
				String.raw`\tan \sym{thetamax}{\underline\theta_\ell}\;\sym{wr}{w^R_\ell} \le \sym{wi}{w^I_\ell} \le \tan \sym{thetamax}{\bar\theta_\ell}\;\sym{wr}{w^R_\ell}`
			]
		},
		{
			heading: 'What the result holds',
			text: 'The result reports each magnitude as the square root of {w}, and no angles. On a branch where the cone is not tight, no voltages give the relaxed products, so that part of the point is not an AC operating point.',
			equations: [String.raw`\sym{Vm}{|V_i|} = \sqrt{\sym{w}{w_i}}`]
		},
		{
			heading: 'Price',
			text: 'The price {lambda} at a bus is the multiplier on its active balance: what one more MW of demand there adds to the lowest cost {Cstar}. Prices appear when the objective is the generation cost.',
			equations: [
				String.raw`\sym{lambda}{\lambda_i} = \frac{\partial \sym{Cstar}{C^\star}}{\partial \sym{pd}{p^d_i}}`
			]
		},
		{
			heading: 'How the solution moves',
			text: 'At the optimum the conic optimality conditions {K} hold, so differentiating them gives how the solution {z} moves with a demand or a rating {p}. The result holds while the same limits stay binding.',
			equations: [
				String.raw`\sym{K}{K}(\sym{z}{z}, \sym{p}{p}) = 0 \;\Longrightarrow\; \frac{d\sym{z}{z}}{d\sym{p}{p}} = -\left(\frac{\partial \sym{K}{K}}{\partial \sym{z}{z}}\right)^{-1} \frac{\partial \sym{K}{K}}{\partial \sym{p}{p}}`
			]
		},
		{
			heading: 'What the readout shows',
			text: 'Select a bus and the map shows {dlambda-dd} at every bus i. Select a line and it shows {dlambda-dfmax}.',
			equations: [
				String.raw`\sym{dlambda-dd}{\frac{\partial \lambda_i}{\partial p^d_k}} = \frac{\partial^2 \sym{Cstar}{C^\star}}{\partial \sym{pd}{p^d_i}\,\partial \sym{pd}{p^d_k}}, \qquad \sym{dlambda-dfmax}{\frac{\partial \lambda_i}{\partial \bar s_\ell}} = \frac{\partial^2 \sym{Cstar}{C^\star}}{\partial \sym{pd}{p^d_i}\,\partial \sym{smax}{\bar s_\ell}}`
			]
		}
	],
	symbols: [
		{ id: 'V', tex: String.raw`V_i`, meaning: 'Complex voltage at bus i', unit: 'pu' },
		{ id: 'w', tex: String.raw`w_i`, meaning: 'Squared voltage magnitude at bus i', unit: 'pu²' },
		{
			id: 'wr',
			tex: String.raw`w^R_\ell`,
			meaning: 'Real part of the product of branch ℓ’s end voltages, from bus f to bus t',
			unit: 'pu²'
		},
		{
			id: 'wi',
			tex: String.raw`w^I_\ell`,
			meaning: 'Imaginary part of the product of branch ℓ’s end voltages',
			unit: 'pu²'
		},
		{
			id: 'pg',
			tex: String.raw`p_j`,
			meaning: 'Active output of generator j',
			unit: 'MW'
		},
		{
			id: 'qg',
			tex: String.raw`q_j`,
			meaning: 'Reactive output of generator j',
			unit: 'Mvar'
		},
		{
			id: 'c',
			tex: String.raw`c_{2,j},\ c_{1,j},\ c_{0,j}`,
			meaning: 'Cost curve of generator j: its quadratic, linear and fixed parts',
			unit: '$/MW²h, $/MWh, $/h'
		},
		{
			id: 'G',
			tex: String.raw`G_{ff},\ G_{ft},\ G_{tf},\ G_{tt}`,
			meaning: 'Conductances of branch ℓ’s pi model, from end f and to end t',
			unit: 'pu'
		},
		{
			id: 'B',
			tex: String.raw`B_{ff},\ B_{ft},\ B_{tf},\ B_{tt}`,
			meaning: 'Susceptances of branch ℓ’s pi model, from end f and to end t',
			unit: 'pu'
		},
		{
			id: 'sf',
			tex: String.raw`p^f_\ell,\ q^f_\ell`,
			meaning: 'Active and reactive power entering branch ℓ at its from end',
			unit: 'MW, Mvar'
		},
		{
			id: 'st',
			tex: String.raw`p^t_\ell,\ q^t_\ell`,
			meaning: 'Active and reactive power entering branch ℓ at its to end',
			unit: 'MW, Mvar'
		},
		{
			id: 'si',
			tex: String.raw`p^{(i)}_\ell,\ q^{(i)}_\ell`,
			meaning: 'Active and reactive power entering branch ℓ at its end at bus i',
			unit: 'MW, Mvar'
		},
		{ id: 'Gi', tex: String.raw`\mathcal{G}_i`, meaning: 'Generators at bus i' },
		{
			id: 'gs',
			tex: String.raw`g^s_i,\ b^s_i`,
			meaning: 'Shunt conductance and susceptance at bus i',
			unit: 'pu'
		},
		{
			id: 'pd',
			tex: String.raw`p^d_i,\ q^d_i`,
			meaning: 'Active and reactive demand at bus i, held constant',
			unit: 'MW, Mvar'
		},
		{
			id: 'vmax',
			tex: String.raw`\underline v_i,\ \bar v_i`,
			meaning: 'Voltage band of bus i',
			unit: 'pu'
		},
		{
			id: 'gmax',
			tex: String.raw`\underline p_j,\ \bar p_j,\ \underline q_j,\ \bar q_j`,
			meaning: 'Active and reactive output limits of generator j',
			unit: 'MW, Mvar'
		},
		{
			id: 'smax',
			tex: String.raw`\bar s_\ell`,
			meaning: 'Rating of branch ℓ, stated or synthesized',
			unit: 'MVA'
		},
		{
			id: 'thetamax',
			tex: String.raw`\underline\theta_\ell,\ \bar\theta_\ell`,
			meaning: 'Angle-difference limits of branch ℓ, within ±90°',
			unit: 'rad'
		},
		{
			id: 'Vm',
			tex: String.raw`|V_i|`,
			meaning: 'Reported voltage magnitude at bus i',
			unit: 'pu'
		},
		{ id: 'Cstar', tex: String.raw`C^\star`, meaning: 'Lowest total generation cost', unit: '$/h' },
		{ id: 'lambda', tex: String.raw`\lambda_i`, meaning: 'Price at bus i', unit: '$/MWh' },
		{
			id: 'K',
			tex: String.raw`K`,
			meaning:
				'Optimality conditions: stationarity, the equalities and complementarity on every bound and cone'
		},
		{
			id: 'z',
			tex: String.raw`z`,
			meaning: 'Everything the calculation solves for: the variables and the multipliers'
		},
		{
			id: 'p',
			tex: String.raw`p`,
			meaning: 'What changes: a demand or a branch rating',
			unit: 'MW or MVA'
		}
	],
	sensitivities: [
		{
			id: 'dlambda-dd',
			tex: String.raw`\partial \lambda_i / \partial p^d_k`,
			meaning:
				'Change in the price at bus i when active demand at the selected bus k rises by 1 MW',
			unit: '$/MWh per MW'
		},
		{
			id: 'dlambda-dfmax',
			tex: String.raw`\partial \lambda_i / \partial \bar s_\ell`,
			meaning: 'Change in the price at bus i when the selected line’s rating rises by 1 MVA',
			unit: '$/MWh per MVA'
		}
	]
};

export default note;
