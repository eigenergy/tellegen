import type { Network, NetworkBus } from '../api.js';
import type { Controller } from '../controller.svelte.js';
import { LocalCase, type SolvableCase, type StudyNetwork } from '../state.svelte.js';

type Source = { network: StudyNetwork | null; studyInputJson?: string | null };
type Point = [number, number];
type Equipment = { id: number; uid?: string | null };
type Identities<T extends Equipment> = {
	byId: Map<string | number, T>;
	publicId: Map<number, string>;
};
type Inventory = {
	buses: Network['buses'];
	branches: Network['branches'];
	bus: Identities<NetworkBus>;
	branch: Identities<Network['branches'][number]>;
	geographic: boolean;
	position(bus: NetworkBus): Point | null;
};

/** Strings name canonical source UIDs first. Numeric keys always name the
 * source bus number or branch position used by controller and solver edits. */
function identities<T extends Equipment>(rows: T[], kind: 'bus' | 'branch'): Identities<T> {
	const byId = new Map<string | number, T>();
	const publicId = new Map<number, string>();
	for (const row of rows) {
		byId.set(row.id, row);
		if (row.uid && !byId.has(row.uid)) byId.set(row.uid, row);
	}
	for (const row of rows) {
		const fallback = `${kind}:${row.id}`;
		const number = String(row.id);
		for (const alias of [fallback, number]) {
			if (!byId.has(alias)) byId.set(alias, row);
		}
		// The WebMCP input schema accepts at most 128 characters. Every published
		// ID must be usable for lookup, an edit, or a saved comparison selection.
		// Many sources give each bus its own number as its UID. Keep the same
		// public ID older hosted views published when they omitted these UIDs.
		const preferred = row.uid === number ? fallback : row.uid;
		let id = [preferred, fallback, number].find(
			(key) => key && key.length <= 128 && byId.get(key) === row
		);
		if (!id) {
			let suffix = 0;
			do id = `${fallback}#${++suffix}`;
			while (byId.has(id));
			byId.set(id, row);
		}
		publicId.set(row.id, id);
	}
	return { byId, publicId };
}
const cache = new WeakMap<
	Source,
	{
		network: Network;
		view: LocalCase['view'];
		topology: LocalCase['topology'];
		input?: string;
		inventory: Inventory;
	}
>();

/** A legacy geographic view may need its separate case module. Share the
 * fetch across pages and keep serving the view when an older host has none. */
const legacyInputs = new WeakMap<Network, Promise<string | null>>();
export function legacyCoordinateInput(
	ctrl: Controller,
	c: SolvableCase
): Promise<string | null> | undefined {
	const network = c.network;
	if (
		!network ||
		c.studyInputJson ||
		network.synthetic_coords ||
		network.coordinate_space === 'diagram' ||
		!network.buses.some((bus) => bus.source_position === undefined)
	)
		return;
	let input = legacyInputs.get(network);
	if (!input) {
		input = ctrl.ensureStudyInputJson(c);
		legacyInputs.set(network, input);
	}
	return input;
}

/** Older hosted snapshots omit the marker's original position. Read the retained
 * PowerIO network once and use its source locations when available. */
function retainedPositions(input?: string): Map<number, Point | null> {
	const positions = new Map<number, Point | null>();
	if (!input) return positions;
	try {
		const data = JSON.parse(input).value?.data;
		const network = data?.network ?? data;
		if (!Array.isArray(network?.buses)) return positions;
		for (const { id, location } of network.buses) {
			if (!location) continue;
			const point =
				location.kind !== 'synthetic' && Number.isFinite(location.x) && Number.isFinite(location.y)
					? ([location.x, location.y] as Point)
					: null;
			positions.set(id, point);
		}
	} catch {
		// A legacy host may provide a separate geographic view without a PowerIO module.
	}
	return positions;
}

/** Equipment and geographic positions for electrical operations. The rendering
 * view can omit unplaced equipment or show an entirely separate diagram. */
export function electricalInventory(c: Source): Inventory {
	const network = c.network!;
	const local = c instanceof LocalCase ? c : null;
	const view = local?.view ?? null;
	const topology = local?.topology ?? network.topology;
	const input = c.studyInputJson ?? undefined;
	const cached = cache.get(c);
	if (
		cached?.network === network &&
		cached.view === view &&
		cached.topology === topology &&
		cached.input === input
	)
		return cached.inventory;
	const geographic = local
		? !!view &&
			view.coordinate_space !== 'diagram' &&
			(local.coordsKind === 'file' || local.coordsKind === 'geofile')
		: !network.synthetic_coords && network.coordinate_space !== 'diagram';
	const visible = view ?? network;
	const legacy =
		geographic && visible.buses.some((b) => b.source_position === undefined)
			? retainedPositions(input)
			: null;
	function position(bus: NetworkBus): Point | null {
		if (!geographic) return null;
		if (bus.source_position !== undefined) return bus.source_position;
		if (legacy?.has(bus.id)) return legacy.get(bus.id) ?? null;
		return Number.isFinite(bus.lon) && Number.isFinite(bus.lat) ? [bus.lon, bus.lat] : null;
	}
	let buses = visible.buses;
	let branches = visible.branches;
	if (topology && topology.buses.length !== buses.length) {
		const markers = new Map(buses.map((bus) => [bus.id, bus]));
		buses = topology.buses.map((bus) => markers.get(bus.id) ?? { ...bus, lon: NaN, lat: NaN });
	}
	if (topology && topology.branches.length !== branches.length) {
		const lines = new Map(branches.map((branch) => [branch.id, branch]));
		branches = topology.branches.map((branch) => lines.get(branch.id) ?? { ...branch, path: [] });
	}
	const inventory = {
		buses,
		branches,
		bus: identities(buses, 'bus'),
		branch: identities(branches, 'branch'),
		geographic,
		position
	};
	cache.set(c, { network, topology, view, input, inventory });
	return inventory;
}
