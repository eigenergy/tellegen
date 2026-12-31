import { render } from 'svelte/server';
import { expect, it } from 'vitest';
import { appendIteration } from '../src/lib/iteration-trace.js';
import IterationChart from '../src/lib/components/IterationChart.svelte';
import IterationInspector from '../src/lib/components/IterationInspector.svelte';
import Sparkline from '../src/lib/Sparkline.svelte';

it('positions reports at the iterations they represent and clips at the solver tolerance', () => {
	const iterations = [
		{ iter: 10, inf_pr: 100 },
		{ iter: 12, inf_pr: 1e-4 },
		{ iter: 18, inf_pr: 0 }
	];
	const props = { iterations, constraintTolerance: 1e-10 };
	const chart = render(IterationChart, { props }).body;
	expect(chart).toContain('Live infeasibility from iteration 10 to 18, solver tolerance 1e-10');
	expect(chart).toContain('points="46.0,20.0 107.5,51.0 292.0,82.0"');
	expect(
		render(IterationChart, { props: { ...props, iterations: [iterations[0]] } }).body
	).not.toContain('<svg');
});

it('retains the accepted trace scale and labels', () => {
	const iterations = [1, 1e-9].map((inf_pr, iter) => ({ inf_pr, iter, inf_du: 0, objective: 7 }));
	const chart = render(Sparkline, { props: { iterations } }).body;
	expect(chart).toContain('Error by iteration, 2 iterations');
	expect(chart).toContain('points="46.0,20.0 292.0,82.0"');
	expect(chart).not.toContain('Live infeasibility');
});

it('marks restoration and return without joining different subproblems', () => {
	const iterations = ['Regular', 'Regular', 'Restoration', 'Regular', 'Regular'].map(
		(phase, iter) => ({ iter, phase, inf_pr: 1 })
	);
	const chart = render(IterationChart, { props: { iterations, constraintTolerance: 1e-8 } }).body;
	expect(chart).toContain('Restoration at iteration 2, Regular at iteration 3');
	expect(chart.match(/<polyline/g)).toHaveLength(2);
	expect(chart).toContain('<circle');
	expect(chart.match(/<line class="transition/g)).toHaveLength(2);
});

it('keeps restarted and duplicate reports in arrival order and accepts custom phases', () => {
	const iterations = [5, 5, 0].map((iter, i) => ({
		iter,
		phase: i ? 'Refit' : 'Fit',
		inf_pr: 1,
		inf_du: 10 ** -i
	}));
	const chart = render(IterationChart, { props: { iterations, metric: 'inf_du' } }).body;
	expect(chart).toContain(
		'Dual infeasibility by report, 3 reports, Fit at report 1, Refit at report 2'
	);
	expect(chart).toContain('points="169.0,26.9 292.0,33.8"');
});

it('leaves gaps for invalid values and never plots them at the tolerance', () => {
	const iterations = [1, 0, NaN, -1, Infinity, 1, 0].map((inf_pr, iter) => ({ iter, inf_pr }));
	const chart = render(IterationChart, { props: { iterations, constraintTolerance: 1 } }).body;
	expect(chart.match(/<polyline/g)).toHaveLength(2);
	expect(chart).not.toMatch(/NaN|Infinity/);
	expect(render(IterationChart, { props: { iterations, metric: 'inf_du' } }).body).not.toContain(
		'<svg'
	);
});

it('bounds independent snapshots and preserves formulation-specific fields', () => {
	const first = appendIteration([], { iter: 2, inf_pr: 0.1, gap: 5 });
	const next = appendIteration(first, { iter: 4, inf_pr: 0, gap: 0 }, 1);
	expect(first[0].gap).toBe(5);
	expect(next.map((s) => s.gap)).toEqual([0]);
	expect(() => appendIteration(first, first[0], 0)).toThrow(RangeError);
});

it('opens a bounded view of the last report and identifies the terminal outcome', () => {
	const samples = Array.from({ length: 10000 }, (_, iter) => ({
		iter,
		inf_pr: 1,
		objective: -iter
	}));
	const trace = { samples, outcome: 'cancelled' as const, constraintTolerance: 1e-8 };
	const html = render(IterationInspector, { props: { trace } }).body;
	expect(html).toContain('cancelled');
	expect(html).toContain('from iteration 9904 to 9999');
	expect(html).toContain('-9999');
	expect(html).not.toContain('Live infeasibility');
	expect(html).toContain('Download trace');
	expect(html.length).toBeLessThan(10000);
});

it('separates attempts even if the solver phase is unchanged', () => {
	const iterations = ['base solve', 'retry'].map((attempt, iter) => ({ iter, attempt, inf_pr: 1 }));
	const html = render(IterationChart, { props: { iterations } }).body;
	expect(html).toContain('retry · Regular');
	expect(html.match(/<circle/g)).toHaveLength(2);
	expect(html).not.toContain('<polyline');
});

it('reports a shortfall when a legacy solve has a higher iteration total', () => {
	const trace = {
		samples: [{ iter: 1, inf_pr: 1 }],
		outcome: 'solved' as const,
		constraintTolerance: 1e-8,
		totalIterations: 15
	};
	const html = render(IterationInspector, { props: { trace } }).body;
	expect(html).toContain('15 iterations');
	expect(html).toMatch(/1\s+report received/);
});
