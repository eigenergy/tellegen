import { describe, expect, it } from 'vitest';
import type { WaterCase as WaterNetwork } from '@tellegen/engine';
import {
	DEFAULT_LIMITS,
	headlossPerKm,
	linkStress,
	pressureBand,
	pressureState,
	readLimits,
	runExtremes,
	tankState,
	velocity
} from '../src/lib/water-views.js';
import type { WaterRun } from '../src/lib/water.svelte.js';

describe('service limits', () => {
	it('classifies pressures against the band', () => {
		expect(pressureState(-1, DEFAULT_LIMITS)).toBe('negative');
		expect(pressureState(10, DEFAULT_LIMITS)).toBe('low');
		expect(pressureState(50, DEFAULT_LIMITS)).toBe('ok');
		expect(pressureState(90, DEFAULT_LIMITS)).toBe('high');
		expect(pressureBand(20, DEFAULT_LIMITS)).toBe(-1);
		expect(pressureBand(50, DEFAULT_LIMITS)).toBe(0);
		expect(pressureBand(80, DEFAULT_LIMITS)).toBe(1);
	});

	it('ranks a pipe too fast before too steep before standing', () => {
		expect(linkStress(2.5, 20, DEFAULT_LIMITS)).toBe('fast');
		expect(linkStress(1, 20, DEFAULT_LIMITS)).toBe('steep');
		expect(linkStress(0.01, 0.1, DEFAULT_LIMITS)).toBe('stagnant');
		expect(linkStress(1, 2, DEFAULT_LIMITS)).toBe('ok');
		expect(linkStress(null, null, DEFAULT_LIMITS)).toBe('ok');
	});

	it('computes velocity and headloss per kilometre', () => {
		// 0.1 m³/s in a 0.3 m main: 1.41 m/s.
		expect(velocity(0.3, -0.1)).toBeCloseTo(1.4147, 4);
		expect(velocity(null, 0.1)).toBeNull();
		expect(headlossPerKm(500, 40, 35)).toBe(10);
		expect(headlossPerKm(null, 40, 35)).toBeNull();
	});

	it('flags tanks within a tenth of empty or full', () => {
		expect(tankState(101, 100, 120)).toBe('empty');
		expect(tankState(110, 100, 120)).toBe('ok');
		expect(tankState(119, 100, 120)).toBe('full');
	});

	it('reads stored limits defensively', () => {
		expect(readLimits(null)).toEqual(DEFAULT_LIMITS);
		expect(readLimits({ minPressure: 15, maxVelocity: -1, other: 3 })).toEqual({
			...DEFAULT_LIMITS,
			minPressure: 15
		});
		// A band that closes on itself falls back to the default band.
		expect(readLimits({ minPressure: 90, maxPressure: 30 })).toEqual(DEFAULT_LIMITS);
	});
});

describe('run extremes', () => {
	const net = {
		nodes: [
			{ id: 'R', kind: 'reservoir', elevation: 0, demand: 0, fixed_head: 60, x: null, y: null },
			{ id: 'J', kind: 'junction', elevation: 10, demand: 0, fixed_head: null, x: null, y: null }
		],
		links: [
			{ id: 'P', kind: 'pipe', from: 'R', to: 'J', length: 1000, diameter: 0.2 },
			{ id: 'S', kind: 'pipe', from: 'R', to: 'J', length: 100, diameter: 0.2 }
		]
	} as unknown as WaterNetwork;
	const step = (time: number, h: number, q: number) => ({
		time,
		heads: [60, h],
		flows: [q, 0],
		emitter_flows: [0, 0],
		solver: 'Gga' as const,
		residuals: {} as never,
		tank_closed: []
	});
	const run = {
		kind: 'simulation',
		nodes: ['R', 'J'],
		links: ['P', 'S'],
		steps: [step(0, 50, 0.02), step(3600, 40, 0.04)],
		events: [],
		duration: 3600,
		status: 'done',
		notes: [],
		detail: null
	} as unknown as WaterRun;

	it('ignores disconnected heads for pressure and headloss but retains measured zero', () => {
		const missing = { ...step(3600, 0, 0.04), undefined_heads: [1] };
		const x = runExtremes(net, { ...run, steps: [run.steps[0]!, missing] });
		expect(x.minPressure[1]).toBe(40);
		expect(x.maxHeadloss[0]).toBe(10);
		const y = runExtremes(net, { ...run, steps: [step(0, 0, 0.04)] });
		expect(y.minPressure[1]).toBe(-10);
		expect(y.maxHeadloss[0]).toBe(60);
	});
	it('keeps each element’s extremes over the steps', () => {
		const x = runExtremes(net, run);
		// J: 40 and 30 m of pressure; R has no elevation of its own here.
		expect([x.minPressure[1], x.maxPressure[1]]).toEqual([30, 40]);
		expect(Number.isNaN(x.minPressure[0]!)).toBe(true);
		expect(x.maxVelocity[0]).toBeCloseTo(0.04 / ((Math.PI * 0.04) / 4), 9);
		expect(x.maxHeadloss[0]).toBe(20);
		expect(x.maxFlow[0]).toBeCloseTo(0.04);
		expect(x.minVelocity[0]).toBeCloseTo(0.02 / ((Math.PI * 0.04) / 4), 9);
		expect(linkStress(1, 0.1, DEFAULT_LIMITS, 0)).toBe('stagnant');
		// S never carries water: its 100 to 200 m/km head difference is no loss.
		expect(Number.isNaN(x.maxHeadloss[1]!)).toBe(true);
	});
});
