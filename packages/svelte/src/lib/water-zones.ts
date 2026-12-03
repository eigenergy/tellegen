/** Pressure zones of a water network (experimental), and the trace from a
 * junction back to what supplies it.
 *
 * A pressure zone is the junctions joined by open pipes and throttling
 * valves (TCV, GPV): one hydraulic grade, set by the zone's tanks and
 * reservoirs or by the pumps and regulating valves (PRV, PSV, FCV, PBV) that
 * feed it. Pumps, regulating valves and closed links separate zones, as
 * transformers separate a distribution feeder's galvanic zones. Pure, so the
 * rules are tested without a renderer. */

import type { WaterCase as WaterNetwork, WaterLink, WaterNode } from '@tellegen/engine';

export interface PressureZone {
	/** Index into `zones`: largest zone first. */
	index: number;
	/** Junction, reservoir and tank IDs. */
	nodes: string[];
	/** Links inside the zone. */
	links: string[];
	/** Reservoirs and tanks in the zone. */
	sources: string[];
	/** Pumps and regulating valves whose downstream end is in the zone. */
	inlets: string[];
	/** Junctions in the zone (a zone of only a reservoir has none). */
	junctions: number;
}

export interface PressureZones {
	zones: PressureZone[];
	/** Zone index per node ID. */
	nodeZone: Map<string, number>;
	/** Zone index per link ID inside a zone; boundary links are absent. */
	linkZone: Map<string, number>;
}

const REGULATING = new Set(['PRV', 'PSV', 'FCV', 'PBV']);

/** Whether a link separates zones: a pump, a regulating valve, or a link
 * stated closed. */
export function isBoundary(l: Pick<WaterLink, 'kind' | 'valve' | 'closed'>): boolean {
	return (
		l.closed || l.kind === 'pump' || (l.kind === 'valve' && !!l.valve && REGULATING.has(l.valve))
	);
}

function find(parent: Int32Array, i: number): number {
	while (parent[i] !== i) {
		parent[i] = parent[parent[i]!]!;
		i = parent[i]!;
	}
	return i;
}

/** The network's pressure zones as stated (statuses as in the file). */
export function pressureZones(network: WaterNetwork): PressureZones {
	const index = new Map(network.nodes.map((n, i) => [n.id, i]));
	const parent = new Int32Array(network.nodes.length).map((_, i) => i);
	for (const l of network.links) {
		if (isBoundary(l)) continue;
		const a = index.get(l.from);
		const b = index.get(l.to);
		if (a === undefined || b === undefined) continue;
		parent[find(parent, a)] = find(parent, b);
	}
	const byRoot = new Map<number, PressureZone>();
	const zoneOf = (i: number) => {
		const root = find(parent, i);
		let z = byRoot.get(root);
		if (!z) {
			z = { index: -1, nodes: [], links: [], sources: [], inlets: [], junctions: 0 };
			byRoot.set(root, z);
		}
		return z;
	};
	network.nodes.forEach((n, i) => {
		const z = zoneOf(i);
		z.nodes.push(n.id);
		if (n.kind === 'junction') z.junctions++;
		else z.sources.push(n.id);
	});
	for (const l of network.links) {
		const a = index.get(l.from);
		const b = index.get(l.to);
		if (a === undefined || b === undefined) continue;
		if (!isBoundary(l)) zoneOf(a).links.push(l.id);
		else if (!l.closed) zoneOf(b).inlets.push(l.id);
	}
	const zones = [...byRoot.values()].sort(
		(p, q) => q.junctions - p.junctions || q.nodes.length - p.nodes.length
	);
	const nodeZone = new Map<string, number>();
	const linkZone = new Map<string, number>();
	zones.forEach((z, k) => {
		z.index = k;
		for (const id of z.nodes) nodeZone.set(id, k);
		for (const id of z.links) linkZone.set(id, k);
	});
	return { zones, nodeZone, linkZone };
}

/** A zone's name for its label: its number and what supplies it, e.g.
 * `Zone 3 · PRV_12` or `Zone 1 · R1 +3`; `unsupplied` when nothing does. */
export function zoneName(z: PressureZone): string {
	const supply = z.sources.length ? z.sources : z.inlets;
	const shown = supply[0] ?? '';
	const more = supply.length > 1 ? ` +${supply.length - 1}` : '';
	return `Zone ${z.index + 1} · ${supply.length ? shown + more : 'unsupplied'}`;
}

type Adjacent = { link: WaterLink; other: string; out: boolean };
const adjacencies = new WeakMap<
	WaterNetwork,
	{ kind: Map<string, WaterNode['kind']>; at: Map<string, Adjacent[]> }
>();

/** Each node's links, with the neighbour across them, built once per
 * network: a trace follows the pointer while it moves. */
function adjacency(network: WaterNetwork) {
	let cached = adjacencies.get(network);
	if (!cached) {
		const kind = new Map(network.nodes.map((n) => [n.id, n.kind]));
		const at = new Map<string, Adjacent[]>();
		const add = (id: string, entry: Adjacent) => {
			const list = at.get(id);
			if (list) list.push(entry);
			else at.set(id, [entry]);
		};
		for (const l of network.links) {
			add(l.from, { link: l, other: l.to, out: true });
			add(l.to, { link: l, other: l.from, out: false });
		}
		cached = { kind, at };
		adjacencies.set(network, cached);
	}
	return cached;
}

export interface Trace {
	/** Links on the way from the junction to its supply. */
	links: Set<string>;
	/** Nodes on the way, the junction included. */
	nodes: Set<string>;
	/** Where the trace ended: reservoirs, tanks, pumps and regulating valves. */
	supplies: string[];
}

/** The way water reaches `start`. With `flows` (by link ID, positive from
 * `from` to `to`, as at a simulated instant), every link carrying water
 * towards the junction is followed upstream: in a looped network that is
 * all the paths that feed it. Without flows, the shortest paths (by link
 * count) inside the junction's zone to its sources and inlets. Either way
 * the trace stops at a reservoir, a tank, or the pump or regulating valve
 * feeding the zone, which it includes. */
export function traceToSupply(
	network: WaterNetwork,
	zones: PressureZones,
	start: string,
	flows?: (id: string) => number | null,
	noFlow = 1e-9
): Trace {
	const { kind, at } = adjacency(network);
	const links = new Set<string>();
	const nodes = new Set<string>([start]);
	const supplies: string[] = [];
	const isSource = (id: string) => kind.get(id) !== undefined && kind.get(id) !== 'junction';
	if (isSource(start)) return { links, nodes, supplies: [start] };

	if (flows) {
		// Upstream along the flow: across a link whose water comes this way.
		const queue = [start];
		while (queue.length) {
			const id = queue.pop()!;
			for (const { link, other, out } of at.get(id) ?? []) {
				const q = flows(link.id);
				if (q === null || Math.abs(q) < noFlow) continue;
				// Water arrives at `id` when it flows from `other`.
				if ((out && q < 0) || (!out && q > 0)) {
					if (links.has(link.id)) continue;
					links.add(link.id);
					if (isBoundary(link) && link.kind !== 'pipe') {
						supplies.push(link.id);
						continue;
					}
					if (nodes.has(other)) continue;
					nodes.add(other);
					if (isSource(other)) supplies.push(other);
					else queue.push(other);
				}
			}
		}
		return { links, nodes, supplies };
	}

	// No flows: breadth first inside the zone, keeping every shortest path.
	const zone = zones.nodeZone.get(start);
	const depth = new Map<string, number>([[start, 0]]);
	const parents = new Map<string, { link: string; from: string }[]>();
	const ends: { node: string; link?: string }[] = [];
	let frontier = [start];
	let found = false;
	while (frontier.length && !found) {
		const next: string[] = [];
		for (const id of frontier) {
			const d = depth.get(id)!;
			for (const { link, other, out } of at.get(id) ?? []) {
				if (link.closed) continue;
				if (isBoundary(link)) {
					// An inlet: a pump or regulating valve delivering into this node.
					if (!out) {
						ends.push({ node: id, link: link.id });
						found = true;
					}
					continue;
				}
				if (zones.nodeZone.get(other) !== zone) continue;
				const seen = depth.get(other);
				if (seen === undefined) {
					depth.set(other, d + 1);
					parents.set(other, [{ link: link.id, from: id }]);
					next.push(other);
					if (isSource(other)) {
						ends.push({ node: other });
						found = true;
					}
				} else if (seen === d + 1) parents.get(other)!.push({ link: link.id, from: id });
			}
		}
		frontier = next.filter((id) => !isSource(id));
	}
	// Walk back from every end along the recorded shortest paths.
	const stack = ends.map((e) => e.node);
	for (const e of ends) {
		if (e.link) {
			links.add(e.link);
			supplies.push(e.link);
		} else supplies.push(e.node);
	}
	while (stack.length) {
		const id = stack.pop()!;
		if (nodes.has(id) && id !== start && !ends.some((e) => e.node === id)) continue;
		nodes.add(id);
		for (const p of parents.get(id) ?? []) {
			links.add(p.link);
			if (!nodes.has(p.from)) stack.push(p.from);
		}
	}
	return { links, nodes, supplies };
}
