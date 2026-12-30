import type { LearnNoteSource } from '../types.js';

// The AC power flow as crates/tellegen/src/problem/pf_ac.rs solves it (`ac_pf_controlled`,
// `solve_qlim`, `newton`), with the bus typing and reactive limits of
// crates/tellegen/src/model/ac.rs (`from_pf_instance`, `apply_pf_q_limits`), the flat-start
// magnitudes of PowerIO's `calc_banded_vm_setpoints`, the island check
// `require_island_references` in crates/tellegen/src/model/islands.rs and the defaults of
// `AcPfOptions::default()` in crates/tellegen/src/api.rs.
const note: LearnNoteSource = {
	id: 'acpf',
	title: 'AC power flow',
	summary:
		'Find the voltage at every bus that balances the scheduled generation and demand, with the network’s losses and reactive power included.',
	sections: [
		{
			heading: 'Power at each bus',
			text: 'The power entering the network at a bus follows from the complex voltages {V} and the admittance matrix {Y}. Each voltage has a magnitude {Vm} and an angle {theta}.',
			equations: [
				String.raw`\sym{P}{P_i} + j\,\sym{Q}{Q_i} = \sym{V}{V_i}\,\overline{(\sym{Y}{Y}\,\sym{V}{V})_i}, \qquad \sym{V}{V_i} = \sym{Vm}{|V_i|}\,e^{j\sym{theta}{\theta_i}}`
			]
		},
		{
			heading: 'Three kinds of bus',
			text: 'A reference bus, in {S}, holds its magnitude and angle, and a bus with an in-service generator holds its magnitude at the setpoint {Vset}. Every other bus is in {PQ}, with both unknown.',
			equations: [
				String.raw`\sym{x}{x} = \bigl(\sym{theta}{\theta_i},\ i \notin \sym{S}{\mathcal{S}};\ \ \sym{Vm}{|V_i|},\ i \in \sym{PQ}{\mathcal{Q}}\bigr)`,
				String.raw`\sym{Vm}{|V_i|} = \sym{Vset}{V^{\mathrm{set}}_i}\ \text{ at a generator bus outside } \sym{PQ}{\mathcal{Q}}`
			]
		},
		{
			heading: 'Mismatch',
			text: 'The scheduled injection is generation {pg} less demand {pd}, and a voltage-dependent load makes demand a function of the magnitude. The solve drives the active mismatch at every bus outside {S} and the reactive mismatch at every bus in {PQ} to zero.',
			equations: [
				String.raw`\sym{r}{r^P_i} = \sym{pg}{p^g_i} - \sym{pd}{p^d_i}(\sym{Vm}{|V_i|}) - \sym{P}{P_i}, \quad i \notin \sym{S}{\mathcal{S}}`,
				String.raw`\sym{r}{r^Q_i} = \sym{pg}{q^g_i} - \sym{pd}{q^d_i}(\sym{Vm}{|V_i|}) - \sym{Q}{Q_i}, \quad i \in \sym{PQ}{\mathcal{Q}}`
			]
		},
		{
			heading: 'Newton step',
			text: 'Each step solves the Jacobian system for a direction, then takes the largest of the steps 1, 1/2, 1/4, … (twelve at most) that lowers the largest mismatch and keeps every magnitude positive. The solve has converged when the largest mismatch is below {eps}.',
			equations: [
				String.raw`\sym{J}{J}\,\Delta \sym{x}{x} = \sym{r}{r}, \qquad \sym{J}{J} = \frac{\partial\,(\sym{P}{P} + \sym{pd}{p^d},\ \sym{Q}{Q} + \sym{pd}{q^d})}{\partial \sym{x}{x}}`,
				String.raw`\sym{x}{x} \leftarrow \sym{x}{x} + \sym{alpha}{\alpha}\,\Delta \sym{x}{x}, \quad \sym{alpha}{\alpha} \in \{1, 2^{-1}, \dots, 2^{-11}\}, \qquad \lVert \sym{r}{r} \rVert_\infty < \sym{eps}{\varepsilon}`
			]
		},
		{
			heading: 'Reactive limits',
			text: 'After Newton converges, a generator bus whose reactive output {qg} passes its limits by more than {delta} joins {PQ} with its output fixed at the limit. A bus fixed at its upper limit leaves {PQ} once if its magnitude rises above {Vset} (at its lower limit, if it falls below), and the solve allows 12 rounds.',
			equations: [
				String.raw`\sym{qg}{q^{\mathrm{gen}}_i} = \sym{Q}{Q_i} + \sym{pd}{q^d_i}`,
				String.raw`\sym{qg}{q^{\mathrm{gen}}_i} > \sym{qmax}{\bar q_i} + \sym{delta}{\delta} \;\Rightarrow\; \sym{pg}{q^g_i} = \sym{qmax}{\bar q_i}, \qquad \sym{qg}{q^{\mathrm{gen}}_i} < \sym{qmax}{\underline q_i} - \sym{delta}{\delta} \;\Rightarrow\; \sym{pg}{q^g_i} = \sym{qmax}{\underline q_i}`
			]
		},
		{
			heading: 'Starts',
			text: 'The solve tries the stored voltages when asked, then the flat start {Vflat}, then up to four flat starts shifted by a fixed pseudo-random {u}. The first that converges is the answer, unless it leaves a voltage-dependent load below 1/1000 of its nominal voltage.',
			equations: [
				String.raw`\sym{theta}{\theta_i} = \sym{thetaref}{\theta^{\mathrm{ref}}} + 0.10\,\sym{u}{u_{ik}}, \qquad \sym{Vm}{|V_i|} = \bigl(1 + 0.03\,\sym{u}{u'_{ik}}\bigr)\,\sym{Vflat}{V^{0}_i}`
			]
		},
		{
			heading: 'Islands and references',
			text: 'Every energized island {I} needs a reference bus with an in-service generator and a bus that is not a reference; otherwise the solve stops with the error island_reference. An island may have several references, and each holds its own magnitude and angle.',
			equations: [
				String.raw`\bigl|\sym{I}{\mathcal{I}} \cap \sym{S}{\mathcal{S}}\bigr| \ge 1, \qquad \bigl|\sym{I}{\mathcal{I}} \setminus \sym{S}{\mathcal{S}}\bigr| \ge 1`
			]
		},
		{
			heading: 'What the result holds',
			text: 'A reference bus’s output, and a generator bus’s reactive output, are what balance the bus at the solved voltages. The power flow has no costs and no line limits, so it reports no prices.',
			equations: [
				String.raw`\sym{pg}{p^g_i} = \sym{P}{P_i} + \sym{pd}{p^d_i}, \quad \sym{pg}{q^g_i} = \sym{Q}{Q_i} + \sym{pd}{q^d_i} \qquad \text{for } i \in \sym{S}{\mathcal{S}}`
			]
		}
	],
	symbols: [
		{
			id: 'V',
			tex: String.raw`V_i`,
			meaning: 'Complex voltage at bus i',
			unit: 'pu'
		},
		{ id: 'Vm', tex: String.raw`|V_i|`, meaning: 'Voltage magnitude at bus i', unit: 'pu' },
		{ id: 'theta', tex: String.raw`\theta_i`, meaning: 'Voltage angle at bus i', unit: 'rad' },
		{
			id: 'Y',
			tex: String.raw`Y`,
			meaning: 'Bus admittance matrix: lines, transformers and shunts',
			unit: 'pu'
		},
		{
			id: 'P',
			tex: String.raw`P_i`,
			meaning: 'Active power the voltages send into the network at bus i',
			unit: 'pu'
		},
		{
			id: 'Q',
			tex: String.raw`Q_i`,
			meaning: 'Reactive power the voltages send into the network at bus i',
			unit: 'pu'
		},
		{
			id: 'S',
			tex: String.raw`\mathcal{S}`,
			meaning: 'Reference (slack) buses: each holds its stated magnitude and angle'
		},
		{
			id: 'PQ',
			tex: String.raw`\mathcal{Q}`,
			meaning:
				'Buses whose magnitude is unknown: buses without a generator, and generator buses held at a reactive limit'
		},
		{
			id: 'Vset',
			tex: String.raw`V^{\mathrm{set}}_i`,
			meaning: 'Voltage setpoint of the generators at bus i, held inside the bus’s voltage band',
			unit: 'pu'
		},
		{
			id: 'x',
			tex: String.raw`x`,
			meaning: 'Unknowns: angles outside the reference buses, magnitudes in the set Q'
		},
		{
			id: 'pg',
			tex: String.raw`p^g_i,\ q^g_i`,
			meaning: 'Scheduled active and reactive generation at bus i',
			unit: 'pu'
		},
		{
			id: 'pd',
			tex: String.raw`p^d_i,\ q^d_i`,
			meaning:
				'Active and reactive demand at bus i, which a voltage-dependent load makes a function of the magnitude',
			unit: 'pu'
		},
		{
			id: 'r',
			tex: String.raw`r = (r^P, r^Q)`,
			meaning:
				'Mismatch: scheduled injection less the injection the voltages give, active and reactive',
			unit: 'pu'
		},
		{
			id: 'J',
			tex: String.raw`J`,
			meaning:
				'Jacobian of the injections and voltage-dependent demand with respect to the unknowns'
		},
		{
			id: 'alpha',
			tex: String.raw`\alpha`,
			meaning: 'Step length: halved until the largest mismatch falls'
		},
		{
			id: 'eps',
			tex: String.raw`\varepsilon`,
			meaning:
				'Convergence tolerance on the largest mismatch, 1e-8 by default; at most 50 steps per round',
			unit: 'pu'
		},
		{
			id: 'qg',
			tex: String.raw`q^{\mathrm{gen}}_i`,
			meaning: 'Reactive output of the generators at bus i at the solved voltages',
			unit: 'pu'
		},
		{
			id: 'qmax',
			tex: String.raw`\underline q_i,\ \bar q_i`,
			meaning:
				'Sum of the reactive limits of the generators at bus i; a generator that does not regulate voltage counts its scheduled output as both limits',
			unit: 'pu'
		},
		{
			id: 'delta',
			tex: String.raw`\delta`,
			meaning: 'Reactive limit tolerance, 1e-6 by default',
			unit: 'pu'
		},
		{
			id: 'Vflat',
			tex: String.raw`V^{0}_i`,
			meaning:
				'Flat-start magnitude: the generator setpoint at a generator bus, the stored magnitude elsewhere (1 pu when none is stored)',
			unit: 'pu'
		},
		{
			id: 'thetaref',
			tex: String.raw`\theta^{\mathrm{ref}}`,
			meaning: 'Stated angle of the island’s reference bus',
			unit: 'rad'
		},
		{
			id: 'u',
			tex: String.raw`u_{ik},\ u'_{ik}`,
			meaning:
				'Fixed pseudo-random numbers in [−1, 1] for bus i and restart k; reference buses are not shifted'
		},
		{ id: 'I', tex: String.raw`\mathcal{I}`, meaning: 'Buses of one energized island' }
	],
	sensitivities: []
};

export default note;
