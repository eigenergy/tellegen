import { describe, expect, it } from 'vitest';
import type { McChannel } from '@tellegen/engine/simulation';
import { plainNumber, timeSimulationCsv } from '../src/lib/mc-time-export.js';

describe('the CSV of a time simulation', () => {
	it('writes numbers as the command line does, without exponents', () => {
		const cases: [number, string][] = [
			[25200, '25200'],
			[-0.006528453622930353, '-0.006528453622930353'],
			[1.5e-7, '0.00000015'],
			[-3e-12, '-0.000000000003'],
			[1.25e21, '1250000000000000000000'],
			[-0, '-0'],
			[NaN, '']
		];
		for (const [value, text] of cases) expect(plainNumber(value)).toBe(text);
		expect(cases.slice(0, 5).every(([value, text]) => Number(text) === value)).toBe(true);
	});

	it('has a row per completed step and names every column', async () => {
		const at = { quantity: 'voltage_v', element: null, bus: 'b1', terminal: '2', port: null };
		const channels = [at, { ...at, quantity: 'p_w', element: 'line.a,b', port: 1 }] as McChannel[];
		const columns: Record<string, number[]> = {
			time_s: [300, 600],
			retried: [0, 1],
			min_load_voltage_pu: [0.98, NaN]
		};
		const run = {
			info: {
				step_count: 3,
				step_s: 300,
				step_columns: Object.keys(columns) as never,
				channels,
				warnings: []
			},
			completedSteps: 2,
			series: (name: string | number) => Float64Array.from(columns[name]),
			channelsAt: (step: number) => Float64Array.from([230 + step, 1e-7])
		};
		expect(await (await timeSimulationCsv(run)).text()).toBe(
			'step,time_s,status,min_load_voltage_pu,voltage_v[b1.2],"p_w[line.a,b:b1.2#1]"\n' +
				'0,300,converged,0.98,230,0.0000001\n' +
				'1,600,converged_with_lower_damping,,231,0.0000001\n'
		);
	});
});
