import { describe, expect, it } from 'vitest';
import {
	costPerHour,
	resultStatus,
	solutionLabel,
	duration,
	iterationCount,
	percent,
	resultStats,
	savedVerdict,
	solveVerdict,
	statusWords
} from '../src/lib/diagram/verdict.js';
import { priceText } from '../src/lib/format.js';
import { flowSummary, LOADING_TOLERANCE } from '../src/lib/diagram/transmission-results.js';
import type { SolutionFlow } from '@tellegen/engine';
import { Controller } from '../src/lib/controller.svelte.js';
import { AppState, LocalCase } from '../src/lib/state.svelte.js';

describe('statusWords', () => {
	it('maps raw solver statuses to plain words', () => {
		expect(statusWords('optimal')).toBe('Optimal');
		expect(statusWords('not_converged')).toBe('Did not converge');
		expect(statusWords('Restoration_Failed')).toBe('Stalled');
		expect(statusWords('Solved_To_Acceptable_Level')).toBe('Acceptable');
		expect(statusWords('Maximum_Iterations_Exceeded')).toBe('Iteration limit');
		expect(statusWords(null)).toBe('Not solved');
	});

	it('shows reduced accuracy on live and saved results', () => {
		const status = resultStatus({ status: 'optimal', diagnostics: [{ code: 'reduced_accuracy' }] });
		expect(
			solutionLabel({ status: 'optimal', diagnostics: [{ code: 'reduced_accuracy' }] }, 'dcopf')
		).toBe('Reduced accuracy');
		expect(solutionLabel({ status: 'feasible' }, 'acpf')).toBe('Converged');
		expect(solutionLabel({ status: 'feasible' }, 'socwr')).toBe('Feasible');
		const warning = { text: 'Reduced accuracy', tone: 'warning' };
		expect(solveVerdict({ status, formulation: 'dcopf', solving: false, failed: false })).toEqual(
			warning
		);
		expect(savedVerdict({ status })).toEqual(warning);
		expect(resultStatus({ status: 'optimal', diagnostics: [{ code: 'settings_ignored' }] })).toBe(
			'optimal'
		);
	});

	it('spaces and sentence-cases an unknown status', () => {
		expect(statusWords('USER_REQUESTED_STOP')).toBe('User requested stop');
	});
});

describe('iterationCount', () => {
	it('reads the interior-point trace and the Newton summary', () => {
		const step = { iter: 0, objective: 0, inf_pr: 1, inf_du: 1 };
		expect(iterationCount([step, step, step])).toBe(3);
		expect(iterationCount({ count: 4, residual: 1e-9 })).toBe(4);
		expect(iterationCount([])).toBeNull();
		expect(iterationCount(undefined)).toBeNull();
	});
});

describe('duration', () => {
	it('keeps milliseconds below a second and seconds above', () => {
		expect(duration(38)).toBe('38 ms');
		expect(duration(1436)).toBe('1.4 s');
		expect(duration(12_400)).toBe('12 s');
	});
});

describe('solveVerdict', () => {
	it('says nothing when a solve succeeded cleanly', () => {
		expect(
			solveVerdict({
				formulation: 'acpf',
				solving: false,
				failed: false,
				status: 'feasible'
			})
		).toBeNull();
		expect(
			solveVerdict({
				formulation: 'dcopf',
				solving: false,
				failed: false,
				status: 'optimal'
			})
		).toBeNull();
		expect(solveVerdict({ formulation: 'socwr', solving: false, failed: false })).toBeNull();
	});

	it('flags a result whose solver status is not clean', () => {
		expect(
			solveVerdict({
				formulation: 'acopf',
				solving: false,
				failed: false,
				status: 'Solved_To_Acceptable_Level'
			})
		).toEqual({ text: 'Acceptable', tone: 'warning' });
	});

	it('reports a running solve', () => {
		expect(solveVerdict({ formulation: 'acpf', solving: true, failed: false })).toEqual({
			text: 'Solving…',
			tone: 'pending'
		});
	});

	it('names what failed in a few words', () => {
		expect(
			solveVerdict({
				formulation: 'acpf',
				solving: false,
				failed: true,
				failure: 'AC power flow did not converge: best mismatch 2.0e1'
			})
		).toEqual({
			text: 'AC power flow did not converge',
			tone: 'failure'
		});
		// A failure that is not about convergence does not claim one.
		expect(
			solveVerdict({
				formulation: 'acpf',
				solving: false,
				failed: true,
				failure: 'branch rating edits are not supported by acpf'
			})?.text
		).toBe('AC power flow failed');
		expect(
			solveVerdict({
				formulation: 'dcopf',
				solving: false,
				failed: true,
				failure: 'DC OPF solve infeasible'
			})?.text
		).toBe('DC OPF infeasible');
		expect(solveVerdict({ formulation: 'socwr', solving: false, failed: true })?.text).toBe(
			'Relaxed AC OPF failed'
		);
	});
});

describe('savedVerdict', () => {
	it('says nothing of a clean saved result and names any other status', () => {
		expect(savedVerdict({ status: 'optimal' })).toBeNull();
		expect(savedVerdict({ status: 'infeasible' })).toEqual({
			text: 'Infeasible',
			tone: 'warning'
		});
		expect(savedVerdict({ status: null })).toEqual({
			text: 'Not solved',
			tone: 'pending'
		});
	});
});

describe('flowSummary', () => {
	const rated = (branch: number, loading: number): SolutionFlow => ({
		branch,
		mw: 10,
		loading,
		loading_info: { basis: 'mva', rating: 100, rating_source: 'stated' }
	});

	it('reads both terminal powers, the voltage range and the heaviest rated line', () => {
		const rule = flowSummary(
			'acpf',
			{
				vm: [
					{ bus: 1, value: 0.98 },
					{ bus: 2, value: 1.04 }
				],
				flows: [
					{ ...rated(1, 0.5), mw: 10, pt: -9.5 },
					{ ...rated(2, 0.9), mw: 5, pt: -4.75 }
				]
			},
			[]
		);
		expect(rule.stats).toEqual({
			voltage: { min: 0.98, max: 1.04 },
			maxLoading: 0.9,
			losses: 0.75,
			overloads: 0
		});
		expect(rule.peak?.branch).toBe(2);
		expect(flowSummary('dcopf', { flows: [{ branch: 1, loading: 0.2, mw: 3 }] }, []).stats).toEqual(
			{ voltage: null, maxLoading: null, losses: null, overloads: 0 }
		);
	});

	const energized = [
		{ id: 1, status: 1, from: 1, to: 2 },
		{ id: 2, status: 1, from: 1, to: 3 }
	];
	const zeroFlow = (branch: number) => ({ ...rated(branch, 0), mw: 0, pt: 0 });

	it.each(['acpf', 'dcpf'] as const)(
		'distinguishes a missing branch from measured zeroes in %s',
		(formulation) => {
			const totals = (flows: SolutionFlow[]) => {
				const result = flowSummary(formulation, { flows }, energized);
				return resultStats({
					formulation,
					objective: null,
					binding: result.reportedCount,
					...result.stats
				})
					.slice(0, 2)
					.map((stat) => stat.value);
			};
			expect(totals([zeroFlow(1)])).toEqual(['—', '—']);
			expect(totals([zeroFlow(1), zeroFlow(2)])).toEqual(
				formulation === 'acpf' ? ['0.0 MW', '0.0%'] : ['0.0%', '0']
			);
		}
	);

	it.each(['acpf', 'dcopf'] as const)(
		'does not require a separate flow for a branch folded into a shunt in %s',
		(formulation) => {
			const branches = [
				{ id: 1, status: 1, from: 2, to: 2 },
				{ id: 2, status: 1, from: 1, to: 2 },
				{ id: 3, status: 1, from: 1, to: 3 }
			];
			const flows: SolutionFlow[] =
				formulation === 'acpf'
					? [{ ...rated(2, 1.08), mw: 108, pt: -107 }, zeroFlow(3)]
					: [2, 3].map((branch) => ({
							branch,
							mw: branch === 2 ? 108 : 0,
							loading: branch === 2 ? 1.08 : 0,
							loading_info: { basis: 'mw', rating: 100, rating_source: 'stated' }
						}));
			const result = flowSummary(formulation, { flows }, branches);
			expect(result.peak?.branch).toBe(2);
			expect(result.stats.maxLoading).toBe(1.08);
			expect(result.stats.overloads).toBe(1);
			if (formulation === 'acpf') {
				expect(result.stats.losses).toBe(1);
				expect(result.reportedCount).toBe(1);
			}
			// Missing voltage and a non-editable input cannot prove isolation.
			const unmeasured = { ...branches[0], to: 4, editable: false };
			const partial = flowSummary(formulation, { flows }, [unmeasured, ...branches.slice(1)]);
			expect(partial.peak).toBeNull();
			expect(partial.stats.losses).toBeNull();
			expect(partial.overloaded(flows[0])).toBe(true);
		}
	);

	it.each([Number.NaN, -1])(
		'withholds a peak when a rated line has invalid loading %s',
		(value) => {
			const flows = [zeroFlow(1), { ...zeroFlow(2), loading: value }];
			const result = flowSummary('acpf', { flows }, energized);
			expect(result.stats.losses).toBe(0);
			expect(result.stats.maxLoading).toBeNull();
			expect(result.reportedCount).toBeNull();
		}
	);

	it('requires both active power terminals for all energized AC lines', () => {
		const flows = [{ ...rated(1, 0.2), pt: -9 }, rated(2, 0.5)];
		const { stats } = flowSummary('acpf', { flows }, energized);
		expect(stats.losses).toBeNull();
		expect(stats.maxLoading).toBe(0.5);
		expect(
			flowSummary(
				'acpf',
				{ flows: [flows[0]], diagnostics: [{ code: 'island_deenergized', buses: [3] }] },
				energized
			).stats.losses
		).toBe(1);
		expect(
			flowSummary('acpf', { flows: [flows[0]] }, [energized[0], { ...energized[1], status: 0 }])
				.stats.losses
		).toBe(1);
	});

	it('retains individual violations and solver flags with incomplete flow rows', () => {
		const flow = rated(1, 1.2);
		const partial = flowSummary('dcpf', { flows: [flow] }, energized);
		expect(partial.peak).toBeNull();
		expect(partial.overloaded(flow)).toBe(true);
		expect(partial.binds(flow)).toBe(true);
		expect(partial.reportedCount).toBeNull();
		const opf = flowSummary(
			'dcopf',
			{ flows: [flow], branch_constraints: [{ branch: 2, binding: true, enforced: true }] },
			energized
		);
		expect(opf.reportedCount).toBe(1);
		expect(opf.overloaded(flow)).toBe(true);
	});

	it('keeps a missing rating distinct from a solver reporting no active limit', () => {
		const flows = [{ branch: 1, loading: 1.2, mw: 3 }];
		expect(flowSummary('dcopf', { flows }, []).reportedCount).toBeNull();
		expect(flowSummary('dcopf', { flows, branch_constraints: [] }, []).reportedCount).toBe(0);
	});

	it.each(['acpf', 'dcpf'])('counts only measured overloads for %s', (formulation) => {
		const flows = [0.999, 1, 1 + LOADING_TOLERANCE, 1.00002].map((loading, i) =>
			rated(i + 1, loading)
		);
		const rule = flowSummary(formulation, { flows }, []);
		expect(rule.count).toBe(1);
		expect(rule.label).toBe('Lines over limit');
		expect(flows.filter(rule.binds).map((f) => f.branch)).toEqual([4]);
		expect(rule.stats.overloads).toBe(1);
	});

	it('respects solver flags and reports an unenforced overload separately', () => {
		const flows = [rated(1, 0.999), rated(2, 1), rated(3, 1.2)];
		const rule = flowSummary(
			'dcopf',
			{
				flows,
				branch_constraints: [
					{ branch: 1, enforced: true, binding: true },
					{ branch: 2, enforced: true, binding: false },
					{ branch: 3, enforced: false, binding: false }
				]
			},
			[]
		);
		expect(rule.flagged).toBe(true);
		expect(flows.filter(rule.binds)).toEqual([flows[0]]);
		expect(flows.filter(rule.overloaded)).toEqual([flows[2]]);
		expect(
			resultStats({ formulation: 'dcopf', objective: 500, binding: rule.count, ...rule.stats })
				.slice(1)
				.map((s) => [s.label, s.value])
		).toEqual([
			['Lines at limit', '1'],
			['Lines over limit', '1']
		]);
		const fallback = flowSummary('acopf', { flows }, []);
		expect(fallback.flagged).toBe(false);
		expect(flows.filter(fallback.binds)).toEqual([flows[1]]);
		expect(flows.filter(fallback.overloaded)).toEqual([flows[2]]);
	});

	it('keeps losses from unrated lines, omitting unknown, synthesized and disconnected peaks', () => {
		const flows = [
			{ ...rated(1, 1.2), loading_info: undefined, pt: -9 },
			{
				...rated(2, 1.3),
				loading_info: { basis: 'mw', rating: 3, rating_source: 'synthesized' },
				pt: -8
			},
			{ ...rated(3, 1.4), loading_info: { basis: 'mva' }, pt: -10 },
			rated(4, 1.5),
			rated(5, 1.6),
			{ ...rated(6, 0.8), pt: -10 }
		] satisfies SolutionFlow[];
		const rule = flowSummary(
			'acpf',
			{
				flows,
				diagnostics: [{ code: 'island_deenergized', buses: [4] }],
				vm: [
					{ bus: 4, value: 0 },
					{ bus: 1, value: 1 }
				]
			},
			[
				{ id: 4, status: 0, from: 2, to: 3 },
				{ id: 5, status: 1, from: 3, to: 4 }
			]
		);
		expect(rule.count).toBe(0);
		expect(rule.stats).toEqual({
			voltage: { min: 1, max: 1 },
			maxLoading: 0.8,
			losses: 3,
			overloads: 0
		});
		expect(rule.peak?.branch).toBe(6);
	});
});

it('reads the edited rating from the live solve and the independent saved rating from the study', () => {
	const app = new AppState();
	const ctrl = new Controller(app, { apiBase: null, loadDefaultCases: false });
	const c = new LocalCase({ id: 'two', fileName: 'two.m', label: 'Two buses' });
	const network = {
		id: c.id,
		name: c.label,
		base_mva: 100,
		synthetic_coords: false,
		buses: [1, 2].map((id) => ({ id, lon: id, lat: 0, demand_mw: 0, gen_mw: 0 })),
		branches: [{ id: 1, from: 1, to: 2, status: 1, rate_mw: 100, path: [] }]
	};
	c.network = network;
	c.ratings = { 1: -20 };
	c.solution = {
		formulation: 'dcopf',
		objective: 700,
		prices: [],
		va: [],
		w: [],
		dispatch: [],
		flows: [
			{
				branch: 1,
				mw: 40,
				loading: 0.5,
				loading_info: { basis: 'mw', rating: 80, rating_source: 'stated' }
			}
		]
	};
	app.localCases = [c];
	app.activeLocalId = c.id;
	try {
		expect(ctrl.peakRatedLine).toMatchObject({ rating: 80, loading: 0.5 });
		// The map omits a branch without coordinates, but the solve must still cover it.
		c.topology = {
			buses: [1, 2, 3].map((id) => ({ id, uid: null, demand_mw: 0, gen_mw: 0 })),
			branches: [
				{ ...network.branches[0], uid: null },
				{ id: 2, uid: null, from: 1, to: 3, status: 1, rate_mw: 100 }
			]
		};
		expect(ctrl.bindingRule?.stats.maxLoading).toBeNull();
		expect(ctrl.peakRatedLine).toBeUndefined();
		c.topology = undefined;
		expect(ctrl.peakRatedLine).toMatchObject({ rating: 80, loading: 0.5 });
		c.solving = true;
		expect(ctrl.bindingRule).toBeNull();
		expect(ctrl.peakRatedLine).toBeUndefined();
		c.solving = false;
		app.studyView = {
			id: 'saved',
			studyId: 'study',
			caseId: c.id,
			revision: 1,
			label: 'Saved',
			formulation: 'dcopf',
			network,
			solution: {
				formulation: 'dcopf',
				status: 'optimal',
				flows: [
					{
						branch: 1,
						pf: 40,
						loading: 0.8,
						loading_info: { basis: 'mw', rating_source: 'stated', rating: 50 }
					},
					{
						branch: 2,
						pf: 5,
						loading: 2,
						loading_info: { basis: 'mw', rating_source: 'synthesized', rating: 2.5 }
					}
				]
			}
		};
		const saved = flowSummary('dcopf', ctrl.displayCase!.solution!, network.branches);
		expect(saved.stats.maxLoading).toBe(0.8);
		expect(saved.peak?.loading_info?.rating).toBe(50);
		expect(saved.stats.overloads).toBe(0);
	} finally {
		ctrl.dispose();
	}
});

describe('costPerHour', () => {
	it('drops cents from $100 up and uses a true minus sign', () => {
		expect(costPerHour(70_784.4)).toBe('$70,784/h');
		expect(costPerHour(10)).toBe('$10.00/h');
		expect(costPerHour(-65.5)).toBe('−$65.50/h');
	});
});

describe('resultStats', () => {
	it('gives an OPF its operational cost and the lines at their limit', () => {
		expect(resultStats({ formulation: 'dcopf', objective: 1234.5, binding: 2 })).toEqual([
			{ label: 'Operational cost', value: '$1,235/h', sub: undefined },
			{ label: 'Lines at limit', value: '2', tone: 'failure' }
		]);
		expect(resultStats({ formulation: 'dcopf', objective: 10, binding: 0 })[1].tone).toBe('ok');
	});

	it('names a relaxation cost as a lower bound in its tooltip only', () => {
		const [cost] = resultStats({
			formulation: 'socwr',
			objective: 1300,
			binding: 0
		});
		expect(cost).toMatchObject({
			label: 'Operational cost',
			value: '$1,300/h',
			title: 'Lower bound on the AC OPF cost'
		});
		expect(cost.sub).toBeUndefined();
		expect(
			resultStats({ formulation: 'dcopf', objective: 1300, binding: 0 })[0].title
		).toBeUndefined();
	});

	it('gives AC power flow its losses, heaviest line and lowest and highest voltage', () => {
		expect(
			resultStats({
				formulation: 'acpf',
				objective: 0,
				binding: 0,
				voltage: { min: 0.95, max: 1.05 },
				maxLoading: 1.02,
				losses: 1234.56
			})
		).toEqual([
			{ label: 'Losses', value: '1,234.6 MW' },
			{ label: 'Max loading', value: '102.0%', tone: 'failure' },
			{ label: 'Lowest voltage', value: '0.950 pu' },
			{ label: 'Highest voltage', value: '1.050 pu' }
		]);
		expect(resultStats({ formulation: 'acpf', objective: 0, binding: 0 })[2].value).toBe('—');
	});

	it('keeps the heaviest line for AC power flow with lines over their limit', () => {
		expect(
			resultStats({
				formulation: 'acpf',
				objective: 0,
				binding: 4,
				voltage: { min: 0.95, max: 1.05 },
				maxLoading: 2.229,
				losses: 10
			}).map((s) => [s.label, s.value])
		).toEqual([
			['Losses', '10.0 MW'],
			['Max loading', '222.9%'],
			['Lowest voltage', '0.950 pu'],
			['Highest voltage', '1.050 pu']
		]);
	});

	it('uses the engine feasibility flag and shows its heaviest line', () => {
		expect(
			resultStats({
				formulation: 'dcopf',
				objective: 0,
				objectiveKind: 'feasibility',
				binding: 0,
				maxLoading: 0.75
			})
		).toEqual([{ label: 'Max loading', value: '75.0%', tone: 'ok' }]);
	});
	it('reports a least-losses AC OPF as losses in MW, never as a cost', () => {
		expect(
			resultStats({
				formulation: 'acopf',
				objective: 94.41,
				objectiveKind: 'losses',
				binding: 1
			}).map((s) => [s.label, s.value])
		).toEqual([
			['Losses', '94.4 MW'],
			['Lines at limit', '1']
		]);
	});
	it('keeps a zero-cost economic result distinct from feasibility', () => {
		expect(
			resultStats({ formulation: 'dcopf', objective: 0, objectiveKind: 'cost', binding: 0 })[0]
		).toMatchObject({ label: 'Operational cost', value: '$0.00/h' });
	});

	it('gives DC power flow its heaviest line and the lines over their limit', () => {
		expect(
			resultStats({
				formulation: 'dcpf',
				objective: null,
				binding: 2,
				maxLoading: 1.5
			}).map((s) => [s.label, s.value])
		).toEqual([
			['Max loading', '150.0%'],
			['Lines over limit', '2']
		]);
	});

	it('shows an ellipsis while solving and a dash with no value', () => {
		expect(
			resultStats({
				formulation: 'dcopf',
				solving: true,
				objective: null,
				binding: null
			})[0].value
		).toBe('…');
		expect(resultStats({ formulation: 'dcopf', objective: null, binding: null })[0].value).toBe(
			'—'
		);
	});
});

describe('percent', () => {
	it('keeps enough digits on both sides of the rating', () => {
		expect(percent(0.91)).toBe('91.0%');
		expect(percent(1)).toBe('100.0%');
		expect(percent(1 + LOADING_TOLERANCE)).toBe('100.0%');
		expect(percent(1.00002)).toBe('100.002%');
		expect(percent(0.99998)).toBe('99.998%');
		expect(percent(1.0004)).toBe('100.04%');
		expect(percent(1.012)).toBe('101.2%');
	});
});

describe('priceText', () => {
	it('shows every price to two decimals', () => {
		expect(priceText(22)).toBe('22.00');
		expect(priceText(4.531)).toBe('4.53');
		expect(priceText(-3.2)).toBe('−3.20');
		expect(priceText(1250)).toBe('1,250.00');
	});
});
