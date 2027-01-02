import type { DistGraph } from '@tellegen/engine';
import type { McChannel } from '@tellegen/engine/simulation';

export const bus = (
	id: string,
	terminals: string[],
	nominal_voltage?: number,
	xy?: [number, number]
) => ({
	id,
	terminals,
	grounded: [],
	load_kw: 0,
	gen_kw: 0,
	has_source: false,
	nominal_voltage,
	xy
});
export const line = (id: string, from: string, to: string) => ({
	kind: 'line',
	id,
	from,
	to,
	conductors: [],
	closed: true,
	n_phases: 1
});
/** An 11 kV bus and, behind a transformer, a 400 V bus with a neutral. */
export const graph = {
	buses: [bus('mv', ['1'], 11_000), bus('lv', ['1', '4'], 400)],
	edges: [{ ...line('t', 'mv', 'lv'), kind: 'transformer' }]
} as unknown as DistGraph;

const channel = (busId: string, terminal: string, quantity: McChannel['quantity']): McChannel => ({
	quantity,
	element: null,
	bus: busId,
	terminal,
	port: null
});
export const channels = ['MV.1', 'LV.1', 'LV.4'].flatMap((at) => {
	const [b, t] = at.split('.');
	return [channel(b, t, 'voltage_v'), channel(b, t, 'voltage_deg')];
});
export const MV = 11_000 / Math.sqrt(3);
export const LV = 400 / Math.sqrt(3);
// The neutral of the second step stands 10 V opposite the phase.
export const rows = [
	[MV, 0, LV, 0, 0, 0],
	[MV * 1.01, 0, LV * 0.9, 0, 10, 180],
	[MV, 0, LV, 0, 0, 0]
].map((row) => Float64Array.from(row));

export const info = {
	step_count: 3,
	step_s: 3600,
	step_columns: ['time_s'],
	channels,
	warnings: []
};
