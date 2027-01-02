import { describe, expect, it } from 'vitest';
import type { DistGraph } from '@tellegen/engine';
import { BusVoltages, durationCurve } from '../src/lib/mc-time-voltages.js';
import { buildDiagramView } from '../src/lib/multiconductor.js';
import { bus, graph, info, line, LV, MV, rows } from './mc-time-fixture.js';

describe('bus voltages over time', () => {
	it('reads phases against their neutral and rates each voltage level', () => {
		const voltages = new BusVoltages({ info: info, channelsAt: (k) => rows[k] } as never, graph);
		voltages.extend(3);
		expect(voltages.ratedVolts('mv')).toBeCloseTo(MV);
		expect(voltages.ratedVolts('lv')).toBeCloseTo(LV);
		const expected = (LV * 0.9 + 10) / LV;
		expect(voltages.at(1).get('lv')).toBeCloseTo(expected);
		expect(voltages.spread).toBeCloseTo(1 - expected);
		const [phase] = voltages.traces('lv', 2);
		expect(phase.label).toBe('A');
		expect([...phase.volts]).toEqual([LV, expect.closeTo(LV * 0.9 + 10)]);
		expect(voltages.traces('elsewhere', 2)).toEqual([]);
	});

	it('takes a single-phase winding rating as the phase voltage', () => {
		const single = { buses: [bus('lv', ['1', '4'], 230)], edges: [] } as unknown as DistGraph;
		const voltages = new BusVoltages({ info: info, channelsAt: (k) => rows[k] } as never, single);
		voltages.extend(1);
		expect(voltages.ratedVolts('lv')).toBe(230);
		expect(voltages.feeder(1)).toBeNull();
	});

	it('sums up the whole run, and counts on as steps arrive', () => {
		const voltages = new BusVoltages({ info, channelsAt: (k) => rows[k] } as never, graph);
		const dip = (LV * 0.9 + 10) / LV;
		voltages.extend(2);
		const limits = { low: 0.95, high: 1.005 };
		expect([...voltages.outside(limits)]).toEqual([
			['mv', 1],
			['lv', 1]
		]);
		voltages.extend(3);
		expect(voltages.extremes.get('lv')).toMatchObject({ lowestStep: 1, highestStep: 0 });
		expect(voltages.extremes.get('lv')!.lowest).toBeCloseTo(dip);
		expect(voltages.extremes.get('mv')).toMatchObject({ highestStep: 1 });
		const bands = voltages.feeder(3)!;
		expect([...bands.lowest]).toEqual([1, expect.closeTo(dip), 1]);
		expect([...bands.highest]).toEqual([1, expect.closeTo(1.01), 1]);

		expect(voltages.outside(limits).get('lv')).toBe(1);
		expect([0, 1, 2].map((k) => voltages.isOutside(k, limits))).toEqual([false, true, false]);
		expect(voltages.furthestOutside(1, limits)).toBe('lv');
		expect(voltages.furthestOutside(0, limits)).toBeNull();
		expect([...voltages.outside({ low: 0.5, high: 1.005 })]).toEqual([['mv', 1]]);
	});

	it('measures changes from another run or one step, by phase', () => {
		const run = (values: Float64Array[]) => {
			const voltages = new BusVoltages({ info, channelsAt: (k) => values[k] } as never, graph);
			voltages.extend(3);
			return voltages;
		};
		const dip = (LV * 0.9 + 10) / LV;
		const voltages = run(rows);
		const flat = run([rows[0], rows[0], rows[0]]);
		expect(voltages.change(1, { voltages: flat, step: null }).get('lv')).toBeCloseTo(dip - 1);
		const largest = voltages.largestChange({ voltages: flat, step: null })!;
		expect(largest).toMatchObject({ bus: 'lv', step: 1 });
		const own = { voltages, step: 1 };
		expect(voltages.change(1, own).get('mv')).toBe(0);
		expect(voltages.change(2, own).get('mv')).toBeCloseTo(-0.01);
		expect(voltages.largestChange(own)).toMatchObject({ bus: 'lv', step: 0 });
		expect(voltages.find('LV')).toBe('lv');

		const elsewhere = new BusVoltages(
			{ info, channelsAt: () => rows[0] } as never,
			{
				buses: [bus('far', ['1'], 400)],
				edges: []
			} as unknown as DistGraph
		);
		elsewhere.extend(3);
		expect(voltages.largestChange({ voltages: elsewhere, step: null })).toBeNull();
	});

	it('sorts a run into a duration curve, and stretches a shorter one', () => {
		expect([...durationCurve([1, 3, 2])]).toEqual([3, 2, 1]);
		expect([...durationCurve([1, 2], 4)]).toEqual([2, 2, 1, 1]);
	});

	it('finds the phase outside the limits, not the one furthest from rated', () => {
		const two = { buses: [bus('mv', ['1'], 11_000), bus('lv', ['1', '2'], 400)], edges: [] };
		const channels = [
			info.channels[0],
			...info.channels.slice(2, 3),
			{ ...info.channels[2], terminal: '2' }
		];
		const row = Float64Array.from([MV, LV * 0.985, LV * 1.05]);
		const voltages = new BusVoltages(
			{ info: { ...info, channels }, channelsAt: () => row } as never,
			two as unknown as DistGraph
		);
		voltages.extend(1);
		expect(voltages.at(0).get('lv')).toBeCloseTo(1.05);
		expect(voltages.furthestOutside(0, { low: 0.99, high: 1.1 })).toBe('lv');
	});
});

it('draws the bus behind a source on the bus it feeds', () => {
	const emf = '_pio_vsource_source_emf';
	const view = buildDiagramView({
		buses: [bus('sourcebus', ['1'], 1, [4.9, 52.3]), bus(emf, ['1'])],
		edges: [line('z', emf, 'sourcebus')]
	} as unknown as DistGraph);
	expect(view.buses.find((b) => b.id === emf)).toMatchObject({ lon: 4.9, lat: 52.3 });
});
