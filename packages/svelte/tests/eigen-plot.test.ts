import { render } from 'svelte/server';
import { expect, it } from 'vitest';
import type { RmsMode } from '@tellegen/engine';
import EigenPlot from '../src/lib/components/dynamics/EigenPlot.svelte';

function mode(re: number, hz = 0): RmsMode {
	const im = 2 * Math.PI * hz;
	return {
		re,
		im,
		freq_hz: Math.abs(hz),
		damping: -re / Math.hypot(re, im),
		participation: []
	};
}

function plot(modes: RmsMode[]) {
	const chart = render(EigenPlot, { props: { result: { modes, states: [], bode: [] } } }).body;
	return { chart, text: chart.replace(/<[^>]*>/g, ' ').replace(/\s+/g, ' ') };
}

it('counts unstable real and slow modes and counts each conjugate pair once', () => {
	const { chart, text } = plot([
		mode(0.1),
		mode(-0.1),
		mode(1e-6),
		mode(0.2, -0.05),
		mode(0.2, 0.05),
		mode(0.1, 1),
		mode(0.1, -1),
		mode(-0.1, 2),
		mode(-0.1, -2)
	]);
	expect(text).toContain('Unstable modes 3 1 plotted');
	expect(text).toContain('Lowest damping -1.6% plotted modes');
	expect(chart).toContain('Oscillatory modes above 0.05 Hz (2 plotted, 1 unstable)');
	expect(chart.match(/<circle\b/g)).toHaveLength(2);
});

it('reports instability even if there are no oscillatory modes to plot', () => {
	const { chart, text } = plot([mode(0.1)]);
	expect(text).toContain('Unstable modes 1');
	expect(text).toContain('Lowest damping —');
	expect(text).toContain('No oscillatory modes above 0.05 Hz');
	expect(chart).not.toContain('<svg');
});
