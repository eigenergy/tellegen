import type { LearnNoteSource } from '../types.js';

// The AC OPF as crates/tellegen/src/model/acopf.rs compiles it for POUNCE (`compile_ac_model`,
// `branch_flow`, `compile_soft_ac_opf_model`, `seed_soft_limits`, `apply_start`,
// `validate_primal_with`, `AcOpfSolved::nodal_prices`), the request options
// `ac_opf_program` and `ac_opf_start` in crates/tellegen/src/api.rs read, the accuracy
// levels of crates/tellegen/src/control.rs, and the sensitivities of
// crates/tellegen/src/sens/acopf.rs. The browser runs the same solve in the worker
// crates/tellegen-acopf-wasi builds.
const note: LearnNoteSource = {
	id: 'acopf',
	title: 'AC optimal power flow',
	summary:
		'Choose each generator’s active and reactive output and every bus voltage so that the exact AC power flow balances at the lowest cost within the limits.',
	sections: [
		{
			heading: 'Variables',
			text: 'Each bus has a voltage angle {theta} and magnitude {Vm}, and each generator an active output {pg} and a reactive output {qg}. Magnitudes and outputs stay within their limits.',
			equations: [
				String.raw`\sym{vlim}{\underline v_i} \le \sym{Vm}{|V_i|} \le \sym{vlim}{\bar v_i}, \qquad \sym{glim}{\underline p_j} \le \sym{pg}{p_j} \le \sym{glim}{\bar p_j}, \qquad \sym{glim}{\underline q_j} \le \sym{qg}{q_j} \le \sym{glim}{\bar q_j}`
			]
		},
		{
			heading: 'What it minimizes',
			text: 'Settings choose the generation cost, the network’s losses (generation less demand), or nothing, which accepts any point within the limits. A convex piecewise linear cost enters through one extra variable per generator that lies above every segment.',
			equations: [
				String.raw`\begin{aligned} \text{cost: }& \textstyle\sum_j \left(\sym{c}{c_{2,j}}\,\sym{pg}{p_j}^2 + \sym{c}{c_{1,j}}\,\sym{pg}{p_j} + \sym{c}{c_{0,j}}\right) \\ \text{losses: }& \textstyle\sum_j \sym{pg}{p_j} - \sum_i \sym{pd}{p^d_i} \\ \text{feasibility: }& 0 \end{aligned}`
			]
		},
		{
			heading: 'Flow at each branch end',
			text: 'The power entering a branch at end a, with b the other end, is exact in the voltages, with the conductances {G} and susceptances {B} of the branch’s pi model. Transformer taps and phase shifts are inside these entries.',
			equations: [
				String.raw`\sym{sa}{p^a_\ell} = \sym{G}{G_{aa}}\,\sym{Vm}{|V_a|}^2 + \sym{Vm}{|V_a|}\,\sym{Vm}{|V_b|}\left(\sym{G}{G_{ab}} \cos \sym{theta}{\theta_{ab}} + \sym{B}{B_{ab}} \sin \sym{theta}{\theta_{ab}}\right)`,
				String.raw`\sym{sa}{q^a_\ell} = -\sym{B}{B_{aa}}\,\sym{Vm}{|V_a|}^2 + \sym{Vm}{|V_a|}\,\sym{Vm}{|V_b|}\left(\sym{G}{G_{ab}} \sin \sym{theta}{\theta_{ab}} - \sym{B}{B_{ab}} \cos \sym{theta}{\theta_{ab}}\right)`
			]
		},
		{
			heading: 'Balance at every bus',
			text: 'Generation at a bus, less the power entering its branches, its shunt {gs} and its demand {pd}, is zero, for active and reactive power. Each reference bus holds angle zero.',
			equations: [
				String.raw`\sum_{j \in \sym{Gi}{\mathcal{G}_i}} \sym{pg}{p_j} - \sum_{\ell \text{ at } i} \sym{sa}{p^{(i)}_\ell} - \sym{gs}{g^s_i}\,\sym{Vm}{|V_i|}^2 - \sym{pd}{p^d_i} = 0`,
				String.raw`\sum_{j \in \sym{Gi}{\mathcal{G}_i}} \sym{qg}{q_j} - \sum_{\ell \text{ at } i} \sym{sa}{q^{(i)}_\ell} + \sym{gs}{b^s_i}\,\sym{Vm}{|V_i|}^2 - \sym{pd}{q^d_i} = 0, \qquad \sym{theta}{\theta_{\mathrm{ref}}} = 0`
			]
		},
		{
			heading: 'Line limits',
			text: 'Settings apply the rating {smax} to all lines, to rated lines only, to chosen lines or to none. A branch with no rating has no limit, and a zero rating requires zero power at both ends.',
			equations: [
				String.raw`(\sym{sa}{p^a_\ell})^2 + (\sym{sa}{q^a_\ell})^2 \le \sym{smax}{\bar s_\ell}^2, \qquad a \in \{f, t\}`
			]
		},
		{
			heading: 'Angle limits',
			text: 'With angle limits on, the angle across each branch stays within its band {thetalim}. Settings can switch them off.',
			equations: [
				String.raw`\sym{thetalim}{\underline\theta_\ell} \le \sym{theta}{\theta_f} - \sym{theta}{\theta_t} \le \sym{thetalim}{\bar\theta_\ell}`
			]
		},
		{
			heading: 'Limit violations at a cost',
			text: 'With violations allowed, a nonnegative slack {sigma} widens each rating, voltage band and angle band, and the objective pays {rho} per unit of slack. Each slack starts at the violation the starting point already has.',
			equations: [
				String.raw`\bigl(\sym{smax}{\bar s_\ell} + \sym{sigma}{\sigma_\ell}\bigr)^2 \ge (\sym{sa}{p^a_\ell})^2 + (\sym{sa}{q^a_\ell})^2`,
				String.raw`\sym{vlim}{\underline v_i} - \sym{sigma}{\sigma^-_i} \le \sym{Vm}{|V_i|} \le \sym{vlim}{\bar v_i} + \sym{sigma}{\sigma^+_i}`,
				String.raw`\sym{thetalim}{\underline\theta_\ell} \le \sym{theta}{\theta_f} - \sym{theta}{\theta_t} + \sym{sigma}{\sigma^-_\ell} - \sym{sigma}{\sigma^+_\ell} \le \sym{thetalim}{\bar\theta_\ell}`,
				String.raw`\min\ \text{objective} + \sym{rho}{\rho} \textstyle\sum \sym{sigma}{\sigma}`
			]
		},
		{
			heading: 'Starting point',
			text: 'The solve starts from the case’s stored voltages and dispatch, a flat point, an AC power flow’s voltages, or a DC OPF’s angles and active dispatch at unit magnitudes. Every start is moved inside the bounds, and the flat point puts each generator mid-range.',
			equations: [
				String.raw`\text{flat: } \sym{Vm}{|V_i|} = 1, \quad \sym{theta}{\theta_i} = 0`,
				String.raw`\sym{pg}{p_j} = \tfrac12\bigl(\sym{glim}{\underline p_j} + \sym{glim}{\bar p_j}\bigr), \quad \sym{qg}{q_j} = \tfrac12\bigl(\sym{glim}{\underline q_j} + \sym{glim}{\bar q_j}\bigr)`
			]
		},
		{
			heading: 'Accepting a point',
			text: 'POUNCE, an interior-point solver, finds a local optimum, and when its first solve fails it tries up to four other paths. Tellegen then recomputes every balance and limit from the point, a softened limit widened by its slack, and accepts the point only when the largest residual is at most {eps}.',
			equations: [
				String.raw`\max\bigl(|\text{balance}|,\ \text{bound and limit excess}\bigr) \le \sym{eps}{\varepsilon}`
			]
		},
		{
			heading: 'Price',
			text: 'The price {lambda} at a bus is the multiplier on its active balance at the local optimum found. It appears with the cost objective when the multipliers are finite and the optimality error is at most 1e-6.',
			equations: [
				String.raw`\sym{lambda}{\lambda_i} = \frac{\partial \sym{Cstar}{C^\star}}{\partial \sym{pd}{p^d_i}}`
			]
		},
		{
			heading: 'How the solution moves',
			text: 'Holding the binding limits fixed, differentiating the optimality conditions {K} gives how the solution {z} moves with a demand or a rating {p}. A point where a limit is only just binding, or a solve with violations allowed, gets no derivative.',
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
		{ id: 'theta', tex: String.raw`\theta_i`, meaning: 'Voltage angle at bus i', unit: 'rad' },
		{ id: 'Vm', tex: String.raw`|V_i|`, meaning: 'Voltage magnitude at bus i', unit: 'pu' },
		{ id: 'pg', tex: String.raw`p_j`, meaning: 'Active output of generator j', unit: 'MW' },
		{ id: 'qg', tex: String.raw`q_j`, meaning: 'Reactive output of generator j', unit: 'Mvar' },
		{
			id: 'vlim',
			tex: String.raw`\underline v_i,\ \bar v_i`,
			meaning: 'Voltage band of bus i',
			unit: 'pu'
		},
		{
			id: 'glim',
			tex: String.raw`\underline p_j,\ \bar p_j,\ \underline q_j,\ \bar q_j`,
			meaning: 'Active and reactive output limits of generator j',
			unit: 'MW, Mvar'
		},
		{
			id: 'c',
			tex: String.raw`c_{2,j},\ c_{1,j},\ c_{0,j}`,
			meaning: 'Cost curve of generator j: its quadratic, linear and fixed parts',
			unit: '$/MW²h, $/MWh, $/h'
		},
		{
			id: 'pd',
			tex: String.raw`p^d_i,\ q^d_i`,
			meaning: 'Active and reactive demand at bus i, held constant',
			unit: 'MW, Mvar'
		},
		{
			id: 'G',
			tex: String.raw`G_{aa},\ G_{ab}`,
			meaning: 'Conductances of branch ℓ’s pi model, seen from end a',
			unit: 'pu'
		},
		{
			id: 'B',
			tex: String.raw`B_{aa},\ B_{ab}`,
			meaning: 'Susceptances of branch ℓ’s pi model, seen from end a',
			unit: 'pu'
		},
		{
			id: 'sa',
			tex: String.raw`p^a_\ell,\ q^a_\ell`,
			meaning:
				'Active and reactive power entering branch ℓ at end a, the from end f or the to end t (written (i) for the end at bus i)',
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
			id: 'smax',
			tex: String.raw`\bar s_\ell`,
			meaning: 'Rating of branch ℓ',
			unit: 'MVA'
		},
		{
			id: 'thetalim',
			tex: String.raw`\underline\theta_\ell,\ \bar\theta_\ell`,
			meaning: 'Angle-difference limits of branch ℓ',
			unit: 'rad'
		},
		{
			id: 'sigma',
			tex: String.raw`\sigma`,
			meaning:
				'Slack on a softened limit: MVA over a rating per system base, pu outside a voltage band, or radians outside an angle band'
		},
		{
			id: 'rho',
			tex: String.raw`\rho`,
			meaning: 'Violation penalty per unit of slack, 100,000 by default',
			unit: '$/h per unit'
		},
		{
			id: 'eps',
			tex: String.raw`\varepsilon`,
			meaning: 'Largest residual accepted: 1e-6 at Standard accuracy, 1e-8 at Tight',
			unit: 'pu'
		},
		{
			id: 'Cstar',
			tex: String.raw`C^\star`,
			meaning: 'Lowest total generation cost found',
			unit: '$/h'
		},
		{ id: 'lambda', tex: String.raw`\lambda_i`, meaning: 'Price at bus i', unit: '$/MWh' },
		{
			id: 'K',
			tex: String.raw`K`,
			meaning:
				'Optimality conditions: cost balanced by multipliers, the balances, the binding limits and the variables at a bound'
		},
		{
			id: 'z',
			tex: String.raw`z`,
			meaning: 'Everything the calculation solves for: voltages, outputs and multipliers'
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
