import { render } from 'svelte/server';
import { expect, it } from 'vitest';
import IterationChart from '../src/lib/components/IterationChart.svelte';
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
	expect(render(IterationChart, { props: { ...props, iterations: [iterations[0]] } }).body)
		.not.toContain('<svg');
});

it('retains the accepted trace scale and labels', () => {
	const iterations = [1, 1e-9].map((inf_pr, iter) => ({ inf_pr, iter, inf_du: 0, objective: 7 }));
	const chart = render(Sparkline, { props: { iterations } }).body;
	expect(chart).toContain('Error by iteration, 2 iterations');
	expect(chart).toContain('points="46.0,20.0 292.0,82.0"');
	expect(chart).not.toContain('Live infeasibility');
});
