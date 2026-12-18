import { render } from 'svelte/server';
import { expect, it, vi } from 'vitest';
import BusColorLegend from '../src/lib/components/BusColorLegend.svelte';
import { displayRange } from '../src/lib/map-legend.js';

const data = vi.hoisted(() => ({ prices: [] as number[] }));
vi.mock('../src/lib/context.svelte.js', () => ({
	getUiConfig: () => ({ theme: 'light' }),
	getController: () => ({
		displayCase: { network: { buses: [{}, {}, {}] } },
		activeDisplay: {
			mode: 'price',
			label: 'Price',
			copy: 'Price',
			unit: '$/MWh',
			gradient: '',
			values: data.prices.map((value, bus) => ({ bus, value }))
		},
		displayStats: displayRange('price', data.prices)
	})
}));
it('reports the measured prices independently of the percentile scale and its minimum width', () => {
	data.prices = [12.08, 12.05, 12.08];
	const spread = render(BusColorLegend).body;
	expect(spread).toContain('12.05 – 12.08');
	expect(spread).toContain('aria-label="Color scale"');
	// The scale spans a dollar even when the measured spread is three cents.
	expect(spread).toContain('11.57');
	expect(spread).toContain('12.57');
	expect(spread).toContain('12.07');
	expect(spread).not.toContain('at every bus');
	data.prices = [10, 10, 10];
	expect(render(BusColorLegend).body).toContain('10.00 at every bus');
});
it('limits a partial result to priced buses and omits the legend without a valid price', () => {
	for (const prices of [
		[10, 10],
		[10, 10, Infinity]
	]) {
		data.prices = prices;
		const partial = render(BusColorLegend).body;
		expect(partial).toContain('2 of 3 buses with prices');
		expect(partial).not.toContain('at every bus');
	}
	data.prices = [NaN];
	expect(render(BusColorLegend).body).not.toContain('Price');
});
