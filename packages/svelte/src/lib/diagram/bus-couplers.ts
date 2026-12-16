import type { NodeBreakerDrawing } from '@tellegen/engine';

/** A bus coupler joins two sections at one voltage level. Trace physical
 * terminals even when the switch is open or both sections share a solved bus. */
export function busCouplers(data?: NodeBreakerDrawing): Set<string> {
	const result = new Set<string>();
	if (!data || data.busbars.length < 2) return result;
	const nodes = new Map(data.nodes.map((n) => [n.id, n]));
	const bars = new Set(data.busbars.map((b) => b.node));

	// A coupler bay may have a series disconnector on either side of the
	// breaker. Stop at a branch, another piece of equipment or a level boundary.
	const links = new Map<string, (string | null)[]>();
	function add(node: string, next: string | null) {
		const edges = links.get(node) ?? [];
		edges.push(next);
		links.set(node, edges);
	}
	const switches = new Set(data.switches.map((s) => s.id));
	for (const s of data.switches) {
		add(s.from, s.kind === 'disconnector' ? s.to : null);
		add(s.to, s.kind === 'disconnector' ? s.from : null);
	}
	for (const c of data.connections) {
		add(c.from, c.to);
		add(c.to, c.from);
	}
	for (const t of data.terminals) if (!switches.has(t.equipment)) add(t.node, null);

	function section(start: string) {
		const origin = nodes.get(start);
		if (!origin) return;
		let node = start;
		let previous: string | null = null;
		while (!bars.has(node)) {
			const edges = links.get(node);
			if (edges?.length !== 2) return;
			const next = edges[0] === previous ? edges[1] : edges[0];
			if (!next) return;
			const n = nodes.get(next);
			if (n?.voltage_level !== origin.voltage_level || n.station !== origin.station) return;
			previous = node;
			node = next;
		}
		return nodes.get(node);
	}
	for (const s of data.switches) {
		if (s.kind !== 'breaker') continue;
		const a = section(s.from);
		const b = section(s.to);
		if (a && b && a.id !== b.id && a.station === b.station && a.voltage_level === b.voltage_level)
			result.add(s.id);
	}
	return result;
}
