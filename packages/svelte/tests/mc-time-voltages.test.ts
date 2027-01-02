import { describe, expect, it } from 'vitest';
import type { DistGraph } from '@tellegen/engine';
import { BusVoltages } from '../src/lib/mc-time-voltages.js';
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
