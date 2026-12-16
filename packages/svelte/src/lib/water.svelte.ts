/** Water networks (experimental): EPANET `.inp` cases parsed in the water
 * worker, placed on the map like the other network kinds.
 *
 * Coordinates decide placement. EPANET files carry no coordinate system; the
 * `[BACKDROP]` units are their only hint. A network is geographic, and drawn
 * where it is, when its coordinates were converted from a coordinate system
 * the user named, when the backdrop states `DEGREES`, or, with no units
 * stated, when every node lies in longitude and latitude range and the whole
 * network spans at most {@link GEOGRAPHIC_SPAN} degrees. Other coordinates
 * are planar (EPANET's usual case): the network waits for a click and is
 * fitted at that point with the planar fit the multiconductor cases use,
 * until the user names their coordinate system. A network with too few
 * coordinates is laid out synthetically at the click. */

import type {
	InstantMethod,
	SimulationEvent,
	SimulationStep,
	Topology,
	WaterCase as WaterNetwork,
	WaterLink,
	WaterNode
} from '@tellegen/engine';
import type { WaterScheduleForm } from './controller/water-actions.svelte.js';
import { WaterToolAccess } from './water-tools.svelte.js';
import { planarFit } from './multiconductor.js';
import { placeSyntheticTopology, type PlacementCenter } from './synthetic-layout.js';

/** How a water case is placed. */
export type WaterCoordsKind = 'geographic' | 'planar' | 'synthetic';

/** Largest extent, in degrees, of coordinates read as longitude and latitude.
 * A real network spans well under a degree; EPANET's planar drawings (feet,
 * metres, or arbitrary units) almost always exceed this. */
export const GEOGRAPHIC_SPAN = 2;

export interface PlacedWaterNode extends WaterNode {
	lon: number;
	lat: number;
}

export interface PlacedWaterLink extends WaterLink {
	/** From node, interior vertices, to node, as longitude and latitude. */
	path: [number, number][];
}

/** The placed network the map renders. */
export interface WaterView {
	nodes: PlacedWaterNode[];
	links: PlacedWaterLink[];
}

/** Nodes with both coordinates. */
function located(network: WaterNetwork): (WaterNode & { x: number; y: number })[] {
	return network.nodes.filter(
		(n): n is WaterNode & { x: number; y: number } => n.x !== null && n.y !== null
	);
}

/** The extent of the located nodes: `[x0, y0, x1, y1]`. */
function extent(points: { x: number; y: number }[]): [number, number, number, number] {
	let [x0, y0, x1, y1] = [Infinity, Infinity, -Infinity, -Infinity];
	for (const p of points) {
		x0 = Math.min(x0, p.x);
		y0 = Math.min(y0, p.y);
		x1 = Math.max(x1, p.x);
		y1 = Math.max(y1, p.y);
	}
	return [x0, y0, x1, y1];
}

/** How a network's coordinates place it (see the module notes). */
export function waterCoordsKind(network: WaterNetwork): WaterCoordsKind {
	const points = located(network);
	if (points.length < 2) return 'synthetic';
	if (network.crs) return 'geographic';
	const [x0, y0, x1, y1] = extent(points);
	const inRange =
		Math.abs(x0) <= 180 && Math.abs(x1) <= 180 && Math.abs(y0) <= 90 && Math.abs(y1) <= 90;
	if (network.map_units === 'degrees' && inRange) return 'geographic';
	if (network.map_units === 'feet' || network.map_units === 'meters') return 'planar';
	return inRange && Math.max(x1 - x0, y1 - y0) <= GEOGRAPHIC_SPAN ? 'geographic' : 'planar';
}

/** Whether a planar network's coordinates look like UTM or a national grid
 * in metres (eastings within a zone's 100 to 900 km, northings within 0 to
 * 10 000 km): a hint to name the coordinate system, never a guess at it. */
export function looksProjected(network: WaterNetwork): boolean {
	const points = located(network);
	if (points.length < 2 || network.crs) return false;
	const [x0, y0, x1, y1] = extent(points);
	return x0 >= 1e5 && x1 <= 9e5 && y0 >= 0 && y1 <= 1e7 && Math.max(x1 - x0, y1 - y0) < 5e5;
}

/** Build the view from a position for every node (by ID) and a transform for
 * link vertices. Links whose ends are not placed are left out. */
function viewFrom(
	network: WaterNetwork,
	at: Map<string, [number, number]>,
	vertex: ((x: number, y: number) => [number, number]) | null
): WaterView {
	const nodes: PlacedWaterNode[] = network.nodes.flatMap((n) => {
		const p = at.get(n.id);
		return p ? [{ ...n, lon: p[0], lat: p[1] }] : [];
	});
	const links: PlacedWaterLink[] = network.links.flatMap((l) => {
		const a = at.get(l.from);
		const b = at.get(l.to);
		if (!a || !b) return [];
		const interior = vertex ? l.vertices.map(([x, y]) => vertex(x, y)) : [];
		return [{ ...l, path: [a, ...interior, b] }];
	});
	return { nodes, links };
}

/** A synthetic layout at `center`, roots at the sources. */
function synthetic(network: WaterNetwork, center: PlacementCenter): WaterView {
	const index = new Map(network.nodes.map((n, i) => [n.id, i]));
	const topology: Topology = {
		buses: network.nodes.map((n, i) => ({
			id: i,
			uid: n.id,
			demand_mw: Math.max(n.demand, 0),
			gen_mw: n.kind === 'junction' ? 0 : 1
		})),
		branches: network.links.flatMap((l, i) => {
			const from = index.get(l.from);
			const to = index.get(l.to);
			return from === undefined || to === undefined
				? []
				: [{ id: i, uid: l.id, from, to, rate_mw: 0, status: l.closed ? 0 : 1 }];
		})
	};
	const roots = network.nodes.flatMap((n, i) => (n.kind === 'junction' ? [] : [i]));
	const placed = placeSyntheticTopology(topology, center, { roots });
	const at = new Map<string, [number, number]>();
	for (const bus of placed.buses) {
		const id = network.nodes[bus.id]?.id;
		if (id !== undefined) at.set(id, [bus.lon, bus.lat]);
	}
	return viewFrom(network, at, null);
}

/** The view of a network: as given when geographic, otherwise fitted or laid
 * out at `center`. */
export function placeWaterView(
	network: WaterNetwork,
	kind: WaterCoordsKind,
	center: PlacementCenter
): WaterView {
	if (kind === 'synthetic') return synthetic(network, center);
	const points = located(network);
	const fit: (x: number, y: number) => [number, number] =
		kind === 'geographic'
			? (x, y) => [x, y]
			: planarFit(
					points.map((p) => [p.x, p.y] as [number, number]),
					center
				);
	const at = new Map<string, [number, number]>(points.map((p) => [p.id, fit(p.x, p.y)]));
	// Nodes without coordinates in a located network have nowhere to go.
	return viewFrom(network, at, fit);
}

/** One shown instant: a simulation step, or a schedule period with its
 * pump decisions. */
export interface WaterStep extends SimulationStep {
	/** Relative speed of each variable-speed pump (schedules). */
	speeds?: [string, number][];
	/** Power of every pump, W (schedules). */
	pump_power?: [string, number][];
}

/** Keep genuine zero heads while excluding disconnected nodes. Indices refer
 * to the run's node order, which need not match the drawing's. */
export function waterHead(step: WaterStep, i: number): number | null {
	const missing = step.undefined_heads;
	if (missing?.length) {
		let lo = 0;
		let hi = missing.length - 1;
		while (lo <= hi) {
			const mid = (lo + hi) >>> 1;
			const index = missing[mid]!;
			if (index === i) return null;
			if (index < i) lo = mid + 1;
			else hi = mid - 1;
		}
	}
	const h = step.heads[i];
	return Number.isFinite(h) ? h : null;
}

/** The last reported instant at or before a time, clamped to the first
 * available instant. A hydraulic event can split a regular time step. */
export function waterStepAt(steps: readonly WaterStep[], time: number): number {
	let lo = 0;
	let hi = steps.length - 1;
	while (lo < hi) {
		const mid = (lo + hi + 1) >>> 1;
		if (steps[mid]!.time <= time) lo = mid;
		else hi = mid - 1;
	}
	return lo;
}

/** What an optimised schedule adds to its periods. */
export interface WaterScheduleSummary {
	formulation: 'Nc' | 'Ncd';
	energy_kwh: number;
	/** Energy cost plus water cost. */
	cost: number;
	water_cost: number;
	/** Whether the cost is in kWh (unit prices) or the file's tariff. */
	prices: 'Unit' | 'Network';
	/** The convex relaxation's lower bound on the cost, when asked for:
	 * a number, `running`, or a failure message. */
	bound: number | 'running' | { error: string } | null;
	tanks: { tank: string; heads: number[] }[];
	fit_errors: [string, number][];
	refits: number;
	iterations: number;
}

export type WaterRunKind = 'simulation' | 'schedule';

/** A simulation or schedule, finished or still running. */
export interface WaterRun {
	kind: WaterRunKind;
	/** Settings captured at the start of this run. */
	method?: InstantMethod;
	options?: WaterScheduleForm;
	/** Node and link order of every step. */
	nodes: string[];
	links: string[];
	steps: WaterStep[];
	/** Known once the run finishes. */
	events: SimulationEvent[];
	/** Seconds the run covers. */
	duration: number;
	/** `running`, `done` (the engine's result arrived), `stopped` (by the
	 * user or a limit, keeping completed instants), or `failed`. */
	status: 'running' | 'done' | 'stopped' | 'failed';
	notes: string[];
	/** Engine phase or solver detail of the instant in progress. */
	detail: string | null;
	/** Schedules only. */
	schedule?: WaterScheduleSummary;
}

/** Ranges over every step of a run, so colours hold still while scrubbing. */
export interface WaterRunScale {
	/** Junction pressure, m, or null when no junction has a defined head. */
	minPressure: number | null;
	maxPressure: number | null;
	/** Largest |flow| on any link, m³/s. */
	maxFlow: number;
}

/** Elapsed simulation time (days counted from 1), including nonzero seconds. */
export function elapsedLabel(seconds: number): string {
	const day = Math.floor(seconds / 86_400) + 1;
	const rest = seconds % 86_400;
	const h = Math.floor(rest / 3600);
	const m = Math.floor((rest % 3600) / 60);
	const s = rest % 60;
	const clock = `${String(h).padStart(2, '0')}:${String(m).padStart(2, '0')}`;
	return `Day ${day} ${clock}${s ? `:${String(s).padStart(2, '0')}` : ''}`;
}

/** A span of simulation time, exact to the second. */
export function durationLabel(seconds: number): string {
	if (seconds < 60) return `${seconds} s`;
	if (seconds >= 2 * 86_400 && seconds % 86_400 === 0) return `${seconds / 86_400} days`;
	const h = Math.floor(seconds / 3600);
	const m = Math.floor((seconds % 3600) / 60);
	const s = seconds % 60;
	return [h && `${h.toLocaleString('en-US')} h`, m && `${m} min`, s && `${s} s`]
		.filter(Boolean)
		.join(' ');
}

/** A link with less flow than this, m³/s, counts as carrying none. */
export const NO_FLOW = 1e-6;

export function waterRunScale(run: WaterRun, network: WaterNetwork): WaterRunScale {
	return new RunScale(run, network).extend(run).scale;
}

/** The ranges of {@link waterRunScale}, folded step by step: a run that
 * grows by an instant folds that instant only, so following a long run
 * costs time linear in its length, not quadratic. */
class RunScale {
	readonly nodes: string[];
	readonly network: WaterNetwork;
	/** Steps folded so far, and the last of them (to tell an extension of the
	 * same run from a new one). */
	count = 0;
	last: SimulationStep | null = null;
	#junctionAt: Int32Array;
	#elevation: Float64Array;
	#min = Infinity;
	#max = -Infinity;
	#flow = 0;

	constructor(run: WaterRun, network: WaterNetwork) {
		this.nodes = run.nodes;
		this.network = network;
		const byId = new Map(network.nodes.map((n) => [n.id, n]));
		const at: number[] = [];
		const z: number[] = [];
		run.nodes.forEach((id, i) => {
			const n = byId.get(id);
			if (n?.kind === 'junction') {
				at.push(i);
				z.push(n.elevation);
			}
		});
		this.#junctionAt = Int32Array.from(at);
		this.#elevation = Float64Array.from(z);
	}

	/** Whether `run` is this run, extended. */
	continues(run: WaterRun, network: WaterNetwork): boolean {
		return (
			run.nodes === this.nodes &&
			network === this.network &&
			run.steps.length >= this.count &&
			(this.count === 0 || run.steps[this.count - 1] === this.last)
		);
	}

	extend(run: WaterRun): this {
		const at = this.#junctionAt;
		const z = this.#elevation;
		for (let k = this.count; k < run.steps.length; k++) {
			const s = run.steps[k]!;
			for (let j = 0; j < at.length; j++) {
				const head = waterHead(s, at[j]!);
				if (head === null) continue;
				const p = head - z[j]!;
				if (p < this.#min) this.#min = p;
				if (p > this.#max) this.#max = p;
			}
			for (const q of s.flows) {
				const a = Math.abs(q);
				if (a > this.#flow) this.#flow = a;
			}
		}
		this.count = run.steps.length;
		this.last = run.steps.at(-1) ?? null;
		return this;
	}

	get scale(): WaterRunScale {
		const empty = !Number.isFinite(this.#min);
		return {
			minPressure: empty ? null : this.#min,
			maxPressure: empty ? null : this.#max,
			maxFlow: this.#flow
		};
	}
}

/** Each ID list's positions, built once per list: a run keeps the same
 * lists while it grows. */
const positionsOf = new WeakMap<string[], Map<string, number>>();
function positions(ids: string[]): Map<string, number> {
	let m = positionsOf.get(ids);
	if (!m) {
		m = new Map(ids.map((id, i) => [id, i]));
		positionsOf.set(ids, m);
	}
	return m;
}

/** An EPANET network open in the app. */
export class WaterCase {
	readonly tools = new WaterToolAccess();
	runSequence = 0;
	get toolBusy() {
		return this.running || this.schedule?.schedule?.bound === 'running';
	}
	readonly id: string;
	readonly label: string;
	readonly fileName: string;
	/** The `.inp` text every calculation starts from. */
	readonly text: string;
	/** The parsed network; replaced when its coordinate system is named. */
	network: WaterNetwork = $state.raw<WaterNetwork>(undefined as unknown as WaterNetwork);
	coordsKind = $state<WaterCoordsKind>('synthetic');
	/** The map positions; null until a planar or synthetic case is placed. */
	view: WaterView | null = $state.raw<WaterView | null>(null);
	/** Where a planar or synthetic case was placed. */
	center: PlacementCenter | null = $state.raw<PlacementCenter | null>(null);
	/** The selected node or link (mutually exclusive), by ID. */
	selectedNodeId = $state<string | null>(null);
	selectedLinkId = $state<string | null>(null);
	/** The latest simulation and schedule. Replaced (not mutated) on each
	 * report; the map and the dock show one of them. */
	simulation: WaterRun | null = $state.raw<WaterRun | null>(null);
	schedule: WaterRun | null = $state.raw<WaterRun | null>(null);
	shown = $state<WaterRunKind>('simulation');
	/** Show the diagram in place of the map. */
	diagram = $state(false);
	/** The coordinate system the user named for the file's coordinates. */
	namedCrs = $state<string | null>(null);
	/** Geographic files joined onto the network: their names and canonical
	 * layers, kept so every later read joins them again. */
	geo: { names: string[]; layers: string[] } | null = $state.raw(null);
	/** The schedule options last chosen in the panel: every pump at a
	 * variable speed by default, minimising energy. */
	scheduleForm = $state<{
		speeds: { pump: string; min: number; max: number; on: boolean }[];
		prices: 'Unit' | 'Network';
		minPressure: number;
		tanksRecover: boolean;
		formulation: 'nc' | 'ncd';
		bound: boolean;
	}>({
		speeds: [],
		prices: 'Unit',
		minPressure: 0,
		tanksRecover: true,
		formulation: 'nc',
		bound: true
	});
	/** Wall time per simulation or schedule. Empty means unlimited. */
	timeLimit = $state<number>();
	get timeLimitError(): string | null {
		const seconds = this.timeLimit;
		// A browser timer uses a signed 32-bit delay in milliseconds.
		if (seconds == null) return null;
		if (!(seconds >= 1e-9))
			return 'Enter a positive time limit of at least one nanosecond, or leave it blank.';
		return seconds * 1000 > 2_147_483_647
			? 'The browser time limit cannot exceed 2,147,483.647 seconds.'
			: null;
	}

	/** The global gradient method alone by default: the fastest. */
	simulationMethod = $state<InstantMethod>('Gga');
	/** The step the map and the readouts show. */
	stepIndex = $state(0);
	/** While running, the dock follows the newest step until it is moved. */
	followLatest = $state(true);

	constructor(init: {
		id: string;
		label: string;
		fileName: string;
		text: string;
		network: WaterNetwork;
	}) {
		this.id = init.id;
		this.label = init.label;
		this.fileName = init.fileName;
		this.text = init.text;
		this.network = init.network;
		this.coordsKind = waterCoordsKind(init.network);
		this.scheduleForm.speeds = init.network.pumps.map((pump) => ({
			pump,
			min: 0.5,
			max: 1.2,
			on: true
		}));
		if (this.coordsKind === 'geographic') {
			this.view = placeWaterView(init.network, 'geographic', { lon: 0, lat: 0 });
		}
	}

	/** Swap in the same network parsed with its coordinate system named
	 * (coordinates in longitude and latitude), or without one again. Runs,
	 * selection, and schedule options carry over: the elements are the
	 * same. */
	reproject(network: WaterNetwork) {
		this.tools.revoke();
		this.network = network;
		this.coordsKind = waterCoordsKind(network);
		if (this.coordsKind === 'geographic') {
			this.center = null;
			this.view = placeWaterView(network, 'geographic', { lon: 0, lat: 0 });
		} else {
			this.view = this.center ? placeWaterView(network, this.coordsKind, this.center) : null;
		}
	}

	/** Whether the case has map positions. */
	get placed(): boolean {
		return this.view !== null;
	}

	/** Place (or move) a planar or synthetic case at `center`. */
	place(center: PlacementCenter) {
		if (this.coordsKind === 'geographic') return;
		this.center = center;
		this.view = placeWaterView(this.network, this.coordsKind, center);
	}

	/** The run the map and the dock show. */
	get run(): WaterRun | null {
		return this.shown === 'simulation' ? this.simulation : this.schedule;
	}

	/** Store `run` as the latest of its kind; `show` also shows it. */
	setRun(run: WaterRun, show = true) {
		if (run.kind === 'simulation') this.simulation = run;
		else this.schedule = run;
		if (show) this.shown = run.kind;
	}

	/** Show the latest run of `kind`, keeping the instant where it can. */
	show(kind: WaterRunKind) {
		if (this.shown === kind) return;
		const t = this.step?.time ?? 0;
		this.shown = kind;
		this.stepIndex = waterStepAt(this.run?.steps ?? [], t);
		this.followLatest = false;
	}

	get running(): boolean {
		return this.simulation?.status === 'running' || this.schedule?.status === 'running';
	}

	/** The shown step, or null before a run reports one. */
	get step(): WaterStep | null {
		const steps = this.run?.steps;
		if (!steps?.length) return null;
		return steps[Math.min(this.stepIndex, steps.length - 1)] ?? null;
	}

	/** Position of each node and link ID in the run's steps. */
	readonly runIndex = $derived.by(() => {
		const run = this.run;
		if (!run) return null;
		return { nodes: positions(run.nodes), links: positions(run.links) };
	});

	/** Ranges over the run's steps for the map's colours. */
	get runScale(): WaterRunScale | null {
		return this.#scale;
	}
	readonly #scale = $derived.by(() => {
		const run = this.run;
		if (!run) return null;
		const network = this.network;
		// Not reactive state: a fold cache the derivation keeps between runs.
		let acc = this.#scaleCache;
		if (!acc || !acc.continues(run, network)) acc = new RunScale(run, network);
		this.#scaleCache = acc.extend(run);
		return acc.scale;
	});
	#scaleCache: RunScale | null = null;

	/** The selected node, from the network: a case shown only as its
	 * diagram has no map positions. */
	get selectedNode(): WaterNode | null {
		const id = this.selectedNodeId;
		return id === null ? null : (this.nodeById.get(id) ?? null);
	}

	get selectedLink(): WaterLink | null {
		const id = this.selectedLinkId;
		return id === null ? null : (this.linkById.get(id) ?? null);
	}

	/** Nodes and links by ID, once per network read. */
	readonly nodeById = $derived(new Map(this.network.nodes.map((n) => [n.id, n])));
	readonly linkById = $derived(new Map(this.network.links.map((l) => [l.id, l])));
}
