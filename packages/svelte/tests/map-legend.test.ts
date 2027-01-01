import { describe, expect, it } from 'vitest';
import {
	LOADING_AMBER,
	LOADING_ATTENTION,
	LOADING_BASE,
	LOADING_RED,
	branchColor,
	demandColor,
	demandStepColor,
	priceColor,
	ramp,
	scalarGradient,
	scalarStops
} from '../src/lib/colors.js';
import { busColorScale, displayRange, lineLoadingKey } from '../src/lib/map-legend.js';

describe('line loading key', () => {
	it('matches the colours branchColor draws at each step', () => {
		const key = lineLoadingKey('dcopf');
		expect(key.map((step) => step.color)).toEqual([LOADING_BASE, LOADING_AMBER, LOADING_RED]);
		for (const step of key) expect(branchColor(step.from, true)).toEqual(step.color);
		expect(branchColor(LOADING_ATTENTION - 0.01, true)).toEqual(LOADING_BASE);
		expect(key.map((step) => step.label)).toEqual(['Below 90%', 'Near limit', 'At or over limit']);
	});

	it('includes the rating in the red interval for power flow', () => {
		expect(lineLoadingKey('acpf')[2].label).toBe('At or over limit');
		expect(branchColor(1, true)).toEqual(lineLoadingKey('acpf')[2].color);
	});
});

describe('bus colour scale', () => {
	it('places the stops where the map colours buses', () => {
		for (const theme of ['light', 'dark'] as const) {
			const price = scalarStops('price', theme);
			expect(price[0]).toEqual({ offset: 0, color: priceColor(0, theme) });
			expect(price.at(-1)).toEqual({ offset: 1, color: priceColor(1, theme) });
		}
		// Demand is drawn on a square-root scale: each stop sits at the square of
		// its place along the ramp, and has the colour the map gives that value.
		const demand = scalarStops('demand');
		expect(demand[2].offset).toBeCloseTo((2 / (demand.length - 1)) ** 2);
		for (const stop of demand) expect(stop.color).toEqual(demandColor(stop.offset));
		expect(
			ramp(
				demand.map((s) => s.color),
				1
			)
		).toEqual(demandColor(1));
	});

	it('draws the map’s exact demand steps, including the nonpositive swatch', () => {
		const values = [-2, 0, 20, 80, 100, 120, 160, 580].map((value) => ({ value }));
		for (const theme of ['light', 'dark'] as const) {
			const scale = busColorScale({ mode: 'demand', label: 'Demand', unit: 'MW', values }, theme)!;
			expect(scale.gradient).not.toBe(scalarGradient('demand', theme));
			const { edges, colors } = scale.demand!;
			// The no-demand swatch keeps its translucency in the legend.
			const [r, g, b, a] = colors[0];
			expect(a).toBeLessThan(255);
			expect(scale.gradient).toContain(`rgb(${r} ${g} ${b} / ${+(a! / 255).toFixed(3)}) 0%`);
			expect(edges).toEqual([100, 200]);
			expect(colors).toEqual([0, 1, ...edges].map((v) => demandStepColor(v, edges, theme)));
			for (let i = 1; i < colors.length; i++) {
				expect(scale.stops[2 * i - 1].offset).toBe(scale.stops[2 * i].offset);
				expect(scale.stops[2 * i].color).toEqual(colors[i]);
			}
		}
	});

	it('describes the domain, its clamped ends and the theme ramp', () => {
		const values = [...Array.from({ length: 98 }, (_, i) => 20 + i * 0.1), 5, 90];
		const scale = busColorScale(
			{
				mode: 'price',
				label: 'Price',
				unit: '$/MWh',
				values: values.map((value, bus) => ({ bus, value }))
			},
			'dark'
		);
		expect(scale).not.toBeNull();
		expect(scale?.unit).toBe('$/MWh');
		expect(scale?.lo.clamped).toBe(true);
		expect(scale?.hi.clamped).toBe(true);
		expect(scale?.uniform).toBeNull();
		expect(scale?.gradient).toBe(scalarGradient('price', 'dark'));
		expect(scale?.stops).toEqual(scalarStops('price', 'dark'));
	});

	it('distinguishes reported prices from the padded scale, including tiny rounding boundaries', () => {
		expect(displayRange('price', [17.23, 17.52, 17.52])?.uniform).toBeNull();
		expect(displayRange('price', [6.00499, 6.00501])?.uniform).toBeNull();
		expect(displayRange('price', [12, 12, 12])?.uniform).toBe(12);
		expect(displayRange('price', [12.001, 12.004])?.uniform).toBe(12.001);
		const gap = displayRange('price', [12, NaN, 12, Infinity]);
		expect(gap?.uniform).toBeNull();
		expect(gap?.lo.value).toBe(11.5);
		expect(gap?.hi.value).toBe(12.5);
		expect(displayRange('price', [Infinity, -Infinity, NaN])).toBeNull();
	});
	it('reports one value at every bus, and nothing without a finite value', () => {
		expect(displayRange('voltage', [1.02, 1.02, 1.020001])?.uniform).toBe(1.02);
		expect(displayRange('price', [Number.NaN])).toBeNull();
		expect(busColorScale({ mode: 'angle', label: 'Angle', unit: 'rad', values: [] })).toBeNull();
	});
});
