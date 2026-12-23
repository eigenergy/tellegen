/** Water networks (experimental): opening, activating, selecting, placing,
 * and removing EPANET cases. The water engine is an optional WASI asset like
 * the AC OPF solver: configured by URL, loaded on the first water file, and
 * never inferred or bundled. */

import {
	parseWaterInp,
	probeWaterWorker,
	releaseWaterWorker,
	scheduleWaterPumps,
	simulateWater,
	waterScheduleBound,
	type PumpScheduleProblem,
	type SimulationStep,
	type WaterFormulation,
	type WaterSolveEvent,
	type WaterStopped
} from '@tellegen/engine';
import type { Controller } from '../controller.svelte.js';
import type { GeoLayerFile } from './case-imports.js';
import type { WaterCase as WaterNetwork } from '@tellegen/engine';
import type { FallbackTarget } from '../state.svelte.js';
import {
	WaterCase,
	looksProjected,
	type WaterRun,
	type WaterScheduleSummary
} from '../water.svelte.js';
import { caseLabel } from './messages.js';

/** A water network the host bundles, offered in the case menu and opened
 * when chosen. The file may be gzipped. */
export interface WaterExample {
	/** Stable ID, also the `?example=` value a host may accept. */
	id: string;
	/** Name in the case menu, e.g. `Townsville`. */
	label: string;
	/** Second line in the case menu, e.g. `Water, Queensland`. */
	region: string;
	/** Where the `.inp` (or `.inp.gz`) is served. */
	url: string;
	/** The file name the case gets, e.g. `townsville.inp`. */
	fileName: string;
}

// The example catalog accepts plain files and static servers that expand
// gzip before delivery. Bound both the wire body and the expanded contents.
function iterationLabel(it: Extract<WaterSolveEvent, { event: 'iteration' }>): string {
	return `Iteration ${it.iteration}${it.restoration ? ' (restoration)' : ''}, objective ${it.objective.toPrecision(5)}, infeasibility ${it.primal_infeasibility.toExponential(1)}`;
}

function stopNote(point: WaterStopped): string {
	const reason =
		point.reason === 'time_limit'
			? 'Time limit reached'
			: point.reason === 'iteration_limit'
				? 'Iteration limit reached'
				: 'Stopped on request';
	const elapsed = point.elapsed_s < 0.01 ? 'less than 0.01' : point.elapsed_s.toFixed(2);
	const count =
		point.iterations > 0
			? ', ' + point.iterations + (point.iterations === 1 ? ' iteration' : ' iterations')
			: '';
	return reason + ' after ' + elapsed + ' s (' + point.phase + count + ').';
}

const exampleLimit = 32 * 1024 * 1024;

function bounded(body: ReadableStream<Uint8Array>, signal: AbortSignal) {
	let size = 0;
	return body.pipeThrough(
		new TransformStream<Uint8Array, Uint8Array>({
			transform(chunk, controller) {
				size += chunk.byteLength;
				if (size > exampleLimit) throw new Error('water example exceeds 32 MiB');
				controller.enqueue(chunk);
			}
		}),
		{ signal }
	);
}

async function textOf(response: Response, signal: AbortSignal): Promise<string> {
	if (!response.body) throw new Error('empty water example');
	const blob = await new Response(bounded(response.body, signal)).blob();
	const head = new Uint8Array(await blob.slice(0, 2).arrayBuffer());
	const bytes =
		head[0] === 0x1f && head[1] === 0x8b
			? await new Response(
					bounded(blob.stream().pipeThrough(new DecompressionStream('gzip')), signal)
				).arrayBuffer()
			: await blob.arrayBuffer();
	return new TextDecoder('utf-8', { fatal: true }).decode(bytes);
}

/** The schedule options the panel offers. */
export interface WaterScheduleForm {
	/** Variable-speed pumps and their relative speed ranges. */
	speeds: { pump: string; min: number; max: number }[];
	/** `Unit` minimises kWh; `Network` the file's `[ENERGY]` tariff. */
	prices: 'Unit' | 'Network';
	/** Pressure floor at every junction drawing water, m. */
	minPressure: number;
	tanksRecover: boolean;
	formulation: WaterFormulation;
	/** Also compute the convex relaxation's lower bound. */
	bound: boolean;
}

/** The exact controls sent to the engine, independent of future panel edits. */
export function scheduleOptions(c: WaterCase): WaterScheduleForm {
	const f = c.scheduleForm;
	return {
		speeds: f.speeds.filter((p) => p.on).map(({ pump, min, max }) => ({ pump, min, max })),
		prices: f.prices,
		minPressure: f.minPressure,
		tanksRecover: f.tanksRecover,
		formulation: f.formulation,
		bound: f.bound
	};
}

export function sameOptions(a: WaterScheduleForm, b: WaterScheduleForm) {
	return (
		a.minPressure === b.minPressure &&
		a.prices === b.prices &&
		a.tanksRecover === b.tanksRecover &&
		a.formulation === b.formulation &&
		a.bound === b.bound &&
		a.speeds.length === b.speeds.length &&
		a.speeds.every(({ pump, min, max }, i) => {
			const p = b.speeds[i];
			return p && p.pump === pump && p.min === min && p.max === max;
		})
	);
}

export function scheduleError(f: WaterScheduleForm): string | null {
	if (!Number.isFinite(f.minPressure)) return 'Enter a pressure floor in metres.';
	const bad = f.speeds.find(
		(p) => !Number.isFinite(p.min) || !Number.isFinite(p.max) || p.min <= 0 || p.min > p.max
	);
	return bad
		? 'Check the speed range for ' +
				bad.pump +
				'. Both speeds must be positive and the minimum cannot exceed the maximum.'
		: null;
}

export const scheduleControlNote =
	'Schedules sample demand, prices and timed controls at each period start. They skip pressure and tank-level switches and [RULES].';

export function scheduleProblem(form: WaterScheduleForm): PumpScheduleProblem {
	return {
		energy: {
			efficiency: 'Network',
			min_pressure: form.minPressure,
			// Pump suctions and other junctions without demand serve no customer.
			floor_at_demand_only: true,
			speeds: form.speeds
		},
		prices: form.prices,
		tanks_recover: form.tanksRecover
	};
}

const CRS_KEY = 'tellegen.water.crs';

/** The coordinate system last named for a water network in this browser:
 * the panel offers it first. */
export function rememberedCrs(): string | null {
	try {
		return globalThis.localStorage?.getItem(CRS_KEY) ?? null;
	} catch {
		return null;
	}
}

function rememberCrs(code: string) {
	try {
		globalThis.localStorage?.setItem(CRS_KEY, code);
	} catch {
		// A private window or blocked storage: nothing to remember.
	}
}

/** The import log's account of a join. */
function geoReportNotes(network: WaterNetwork, names: string[]): string[] {
	const r = network.geo;
	if (!r) return [];
	const notes = [
		`${names.join(' + ')}: placed ${r.matched_nodes} node(s) and ${r.matched_links} link route(s)` +
			(r.unmatched_features ? `; ${r.unmatched_features} feature(s) matched nothing` : '')
	];
	if (r.crs_adopted)
		notes.push(
			`the file's own coordinates are read in ${r.crs_adopted}, the geographic file's coordinate system`
		);
	if (r.unlocated_nodes)
		notes.push(`${r.unlocated_nodes} node(s) have no position; their links are not drawn`);
	notes.push(...r.notes);
	return notes;
}

function errorText(e: unknown): string {
	return e instanceof Error ? e.message : String(e);
}

type WaterHost = Pick<Controller, 'app' | 'clearSelection' | 'localSeq'>;

type WaterDependencies = {
	readonly disposed: boolean;
	readonly wasmUrl: string | null;
	hydrateFallback: (t: FallbackTarget) => Promise<void>;
	logImport: (fileName: string, summary: { warnings?: string[] }) => void;
	openFailed: (name: string, cause: unknown) => void;
	/** Leave the multiconductor view (the water view excludes it). */
	leaveMulti: () => void;
};

export class WaterActions {
	/** The water asset loads (probed on the first water file). */
	available = $state(false);
	loading = $state(false);
	/** The asset was probed and did not load. */
	failed = $state(false);
	readonly #coordinateReads = new WeakMap<WaterCase, AbortController>();
	/** The bundled example being fetched and opened, by ID. */
	loadingExample = $state<string | null>(null);
	readonly #source = new WeakMap<WaterCase, WaterExample>();
	#opening: AbortController | null = null;
	#probe: Promise<boolean> | null = null;
	#session = new AbortController();
	/** The running simulation of each case. */
	readonly #runs = new Map<string, AbortController>();

	constructor(
		private host: WaterHost,
		private deps: WaterDependencies
	) {}

	/** Whether this host supplied the water asset's URL. */
	get configured(): boolean {
		return Boolean(this.deps.wasmUrl);
	}

	/** Probe the asset once, sharing the probe across callers. */
	load = (): Promise<boolean> => {
		const url = this.deps.wasmUrl;
		if (this.deps.disposed || !url) return Promise.resolve(false);
		if (this.available) return Promise.resolve(true);
		if (this.#probe) return this.#probe;
		this.loading = true;
		const { signal } = this.#session;
		this.#probe = probeWaterWorker(url, { control: true, signal })
			.then((ok) => {
				if (signal.aborted || this.deps.disposed) return false;
				this.available = ok;
				this.failed = !ok;
				return ok;
			})
			.catch(() => {
				if (!signal.aborted && !this.deps.disposed) this.failed = true;
				return false;
			})
			.finally(() => {
				if (signal.aborted) return;
				this.loading = false;
				if (!this.available) this.#probe = null;
			});
		return this.#probe;
	};

	/** Stop the pending reads, simulations and bounds owned by this controller. */
	pause() {
		this.#cancelExample();
		for (const c of this.host.app.waterCases) c.tools.revoke();
		this.#session.abort();
		this.#session = new AbortController();
		this.#probe = null;
		this.loading = false;
		for (const a of this.#runs.values()) a.abort();
	}

	dispose() {
		this.pause();
		this.#runs.clear();
		releaseWaterWorker();
	}

	#cancelExample() {
		this.#opening?.abort();
		this.#opening = null;
		this.loadingExample = null;
	}

	/** A dropped file may share a name with an example. Only reuse cases
	 * that this controller actually opened from the catalog. */
	openedExample(example: WaterExample) {
		return this.host.app.waterCases.find((c) => {
			const source = this.#source.get(c);
			return source?.id === example.id && source.url === example.url;
		});
	}

	openExample = async (example: WaterExample, cancel?: AbortSignal): Promise<boolean> => {
		if (cancel?.aborted || this.deps.disposed || !this.configured || !this.host.app.waterEnabled)
			return false;
		const open = this.openedExample(example);
		if (open) {
			this.activate(open);
			return true;
		}
		if (this.#opening) return false;
		const source = { ...example };
		const request = new AbortController();
		const signal = cancel ? AbortSignal.any([cancel, request.signal]) : request.signal;
		this.#opening = request;
		this.loadingExample = source.id;
		try {
			const response = await fetch(source.url, { signal, referrerPolicy: 'no-referrer' });
			signal.throwIfAborted();
			if (!response.ok) throw new Error(`could not load it (HTTP ${response.status})`);
			const text = await textOf(response, signal);
			signal.throwIfAborted();
			return await this.#ingest(new File([text], source.fileName), [], signal, source);
		} catch (e) {
			if (!signal.aborted && !this.deps.disposed) this.deps.openFailed(source.fileName, e);
			return false;
		} finally {
			if (this.#opening === request) this.#cancelExample();
		}
	};

	/** Open a dropped EPANET file and any accompanying geographic layers. */
	ingest = (file: File, layers: GeoLayerFile[] = []): Promise<boolean> => {
		this.#cancelExample();
		return this.#ingest(file, layers, this.#session.signal);
	};

	async #ingest(
		file: File,
		layers: GeoLayerFile[],
		signal: AbortSignal,
		source?: WaterExample
	): Promise<boolean> {
		const app = this.host.app;
		const url = this.deps.wasmUrl;
		if (!url) {
			this.deps.openFailed(
				file.name,
				new Error('this build has no water engine (build it with `npm run wasm:water`)')
			);
			return false;
		}
		if (!source) app.parsingFile = true;
		try {
			if (!(await this.load())) throw new Error('the water engine did not load');
			const text = await file.text();
			const names = layers.map((l) => l.name);
			if (signal.aborted) return false;
			const network = await parseWaterInp(url, text, {
				signal,
				layers: layers.map((l) => l.layer)
			});
			if (signal.aborted || this.deps.disposed) return false;
			const c = new WaterCase({
				id: `water-${++this.host.localSeq}`,
				label: source?.label || caseLabel(network.title[0], file.name),
				fileName: file.name,
				text,
				network
			});
			if (layers.length) c.geo = { names, layers: layers.map((l) => l.layer) };
			const notes = [
				...network.diagnostics.map((d) => d.message),
				...geoReportNotes(network, names)
			];
			if (network.unsupported) notes.push(`cannot be simulated: ${network.unsupported}`);
			if (network.rules) notes.push('[RULES] are present and are not applied');
			if (c.coordsKind !== 'geographic') {
				notes.push(
					c.coordsKind === 'planar'
						? looksProjected(network) || network.map_units !== 'none'
							? 'coordinates look projected (UTM or a national grid); name their coordinate system in the water panel to draw the network where it is, or click the map to place it'
							: 'coordinates are planar; click the map to place the network'
						: 'too few coordinates; click the map to place a synthetic layout'
				);
			}
			if (source) {
				if (!app.waterEnabled) return false;
				this.#source.set(c, source);
			}
			this.deps.logImport(file.name, { warnings: notes });
			this.activate(c, true);
			app.error = null;
			return true;
		} catch (e) {
			if (!signal.aborted)
				this.deps.openFailed([file.name, ...layers.map((l) => l.name)].join(' + '), e);
			return false;
		} finally {
			if (!source) app.parsingFile = false;
		}
	}

	/** Drop the water view's active and pending ids (another kind activates). */
	leave = () => {
		this.#cancelExample();
		this.host.app.activeWaterId = null;
		this.host.app.placingWaterId = null;
	};

	/** Make a water case active (adding it when `add`), framing it when placed. */
	activate = (c: WaterCase, add = false) => {
		this.#cancelExample();
		const app = this.host.app;
		app.studyView = null;
		this.host.clearSelection();
		this.deps.leaveMulti();
		if (add) app.addWater(c);
		else {
			app.activeCaseId = null;
			app.activeLocalId = null;
			app.placingLocalId = null;
			app.activeWaterId = c.id;
			app.placingWaterId = c.placed ? null : c.id;
		}
		if (c.placed) app.requestFrame(c.id);
	};

	/** Select a node (toggling), clearing any link selection. */
	selectNode = (caseId: string, nodeId: string) => {
		const c = this.#case(caseId);
		if (!c) return;
		if (this.host.app.activeWaterId !== caseId) this.activate(c);
		c.selectedLinkId = null;
		c.selectedNodeId = c.selectedNodeId === nodeId ? null : nodeId;
	};

	/** Select a link (toggling), clearing any node selection. */
	selectLink = (caseId: string, linkId: string) => {
		const c = this.#case(caseId);
		if (!c) return;
		if (this.host.app.activeWaterId !== caseId) this.activate(c);
		c.selectedNodeId = null;
		c.selectedLinkId = c.selectedLinkId === linkId ? null : linkId;
	};

	/** Place the pending water case at a map click. */
	place = (lon: number, lat: number) => {
		const app = this.host.app;
		const c = app.placingWaterId ? this.#case(app.placingWaterId) : null;
		if (!c) return;
		c.place({ lon, lat });
		app.placingWaterId = null;
		app.activeWaterId = c.id;
		app.requestFrame(c.id);
	};

	/** Name `c`'s coordinate system by EPSG code (`null` to drop it): the
	 * network is read again with its coordinates converted to longitude and
	 * latitude, and drawn where they are. Returns an error message, or null
	 * when the conversion took. */
	setCrs = async (c: WaterCase, code: string | null): Promise<string | null> => {
		const error = await this.#reread(c, { namedCrs: code, geo: c.geo });
		if (!error && code) rememberCrs(code);
		return error;
	};

	/** Join geographic files onto `c` in place of any joined before. Logs
	 * what matched; returns an error message, or null. */
	applyGeo = async (c: WaterCase, layers: GeoLayerFile[]): Promise<string | null> => {
		if (!layers.length) return null;
		const names = layers.map((l) => l.name);
		const geo = { names, layers: layers.map((l) => l.layer) };
		const error = await this.#reread(c, { namedCrs: c.namedCrs, geo });
		if (error) {
			this.deps.openFailed(names.join(' + '), new Error(error));
			return error;
		}
		this.deps.logImport(names.join(' + '), { warnings: geoReportNotes(c.network, names) });
		return null;
	};

	/** Drop `c`'s geographic files: the file's own coordinates again. */
	removeGeo = async (c: WaterCase): Promise<string | null> =>
		this.#reread(c, { namedCrs: c.namedCrs, geo: null });

	/** Read `c` again with `next`'s coordinate system and geographic files;
	 * on success, keep them, swap the network in, and place it: framed when
	 * it has map positions, awaiting a click when it is active and has none.
	 * On failure `c` stays as it was. */
	async #reread(
		c: WaterCase,
		next: { namedCrs: string | null; geo: WaterCase['geo'] }
	): Promise<string | null> {
		const url = this.deps.wasmUrl;
		if (!url) return 'this build has no water engine';
		const app = this.host.app;
		// Drops and the panel can request coordinate changes concurrently.
		this.#coordinateReads.get(c)?.abort();
		const read = new AbortController();
		this.#coordinateReads.set(c, read);
		const signal = AbortSignal.any([this.#session.signal, read.signal]);
		try {
			const network = await parseWaterInp(url, c.text, {
				signal,
				crs: next.namedCrs ?? undefined,
				layers: next.geo?.layers
			});
			signal.throwIfAborted();
			if (this.deps.disposed || this.#case(c.id) !== c) return 'The water case is no longer open.';
			c.namedCrs = next.namedCrs;
			c.geo = next.geo;
			c.reproject(network);
			if (c.placed) {
				if (app.placingWaterId === c.id) app.placingWaterId = null;
				app.requestFrame(c.id);
			} else if (app.activeWaterId === c.id) {
				app.placingWaterId = c.id;
			}
			return null;
		} catch (e) {
			return signal.aborted ? 'The coordinate change was cancelled.' : errorText(e);
		} finally {
			if (this.#coordinateReads.get(c) === read) this.#coordinateReads.delete(c);
		}
	}

	/** Re-enter placement to move a planar or synthetic case. */
	move = (c: WaterCase) => {
		if (c.coordsKind === 'geographic') return;
		this.activate(c);
		this.host.app.placingWaterId = c.id;
	};

	#start(c: WaterCase) {
		if (c.timeLimitError) throw new Error(c.timeLimitError);
		const abort = new AbortController();
		// A schedule's lower bound can still be solving after its run shows
		// as done; the new run replaces it, so stop it rather than orphan it.
		this.#runs.get(c.id)?.abort();
		this.#runs.set(c.id, abort);
		c.runSequence++;
		const seconds = c.timeLimit;
		const control = seconds == null ? {} : { time_limit_s: seconds };
		// Include startup and the concurrent lower bound. The worker also
		// polls its own deadline between hydraulic adjustments.
		const timer =
			seconds == null
				? null
				: setTimeout(
						() => abort.abort(new DOMException('Time limit reached', 'TimeoutError')),
						Math.ceil(1000 * seconds)
					);
		const finish = () => {
			if (timer !== null) clearTimeout(timer);
			if (this.#runs.get(c.id) === abort) this.#runs.delete(c.id);
		};
		return { abort, control, finish };
	}

	/** Follow each instant and keep the ones reported before a stop. */
	simulate = async (c: WaterCase) => {
		const url = this.deps.wasmUrl;
		if (!url || c.running) return;
		// The method as the run starts: the panel may change it meanwhile.
		const method = c.simulationMethod;
		const { abort, control, finish } = this.#start(c);
		let nodes: string[] = [];
		let links: string[] = [];
		const steps: SimulationStep[] = [];
		c.setRun({
			kind: 'simulation',
			method,
			nodes,
			links,
			steps,
			events: [],
			duration: c.network.duration,
			status: 'running',
			notes: [],
			detail: null
		});
		c.stepIndex = 0;
		c.followLatest = true;
		const live = () => this.#runs.get(c.id) === abort;
		// Patches leave what is shown alone: the user may switch to a schedule.
		const update = (patch: Partial<WaterRun>) => {
			if (c.simulation && live()) c.setRun({ ...c.simulation, ...patch }, false);
		};
		let latest: { duration: number; solver: string } | null = null;
		let pending: ReturnType<typeof setTimeout> | null = null;
		const flush = () => {
			pending = null;
			if (!latest) return;
			update({
				steps: steps.slice(),
				duration: latest.duration,
				detail: latest.solver === 'Nc' ? 'Solving with POUNCE (NC)' : null
			});
			if (c.followLatest && c.shown === 'simulation') c.stepIndex = steps.length - 1;
		};
		const onProgress = (r: WaterSolveEvent) => {
			if ('Layout' in r) {
				nodes = r.Layout.nodes;
				links = r.Layout.links;
				update({ nodes, links });
			} else if ('Instant' in r) {
				const i = r.Instant;
				steps.push(i.step);
				latest = i;
				// Instants can arrive by the hundred per second: refresh the
				// panel at most every 50 ms, each refresh one copy of the steps
				// (a new array, so what derives from them sees the change).
				pending ??= setTimeout(flush, 50);
			} else if ('event' in r && r.event === 'phase') {
				update({ detail: r.label });
			} else if ('event' in r && r.event === 'iteration') {
				update({ detail: iterationLabel(r) });
			}
		};
		try {
			const outcome = await simulateWater(
				url,
				c.text,
				{ method },
				{ control, onProgress, signal: abort.signal }
			);
			if (pending) clearTimeout(pending);
			pending = null;
			if (!live()) return;
			const stopped = outcome.kind === 'stopped' ? outcome.stopped : null;
			const sim = outcome.kind === 'solved' ? outcome.result : outcome.partial;
			const notes = stopped ? [stopNote(stopped)] : [];
			if (!sim || (abort.signal.aborted && !stopped)) {
				flush();
				update({ status: 'stopped', detail: null, notes });
				return;
			}
			const kept = stopped && steps.length > sim.steps.length ? steps.slice() : sim.steps;
			update({
				nodes: sim.nodes,
				links: sim.links,
				steps: kept,
				events: sim.events,
				status: stopped || sim.stopped ? 'stopped' : 'done',
				notes: [...notes, ...sim.notes],
				detail: null
			});
			if (c.followLatest && c.shown === 'simulation') c.stepIndex = Math.max(0, kept.length - 1);
		} catch (e) {
			if (!live()) return;
			// A stopped run keeps every instant it reported, the last 50 ms too.
			if (pending) {
				clearTimeout(pending);
				flush();
			}
			update(
				abort.signal.aborted
					? { status: 'stopped', detail: null }
					: {
							status: 'failed',
							detail: null,
							notes: [
								errorText(e),
								// The gradient method alone stops at an instant it cannot
								// solve; the slower fallbacks may still solve it.
								...(method === 'Gga'
									? [
											'Try “Global gradient, with fallbacks”: the content model and NC take over where the gradient method does not converge.'
										]
									: [])
							]
						}
			);
		} finally {
			finish();
		}
	};

	/** Optimise `c`'s pump schedule over its horizon, and its lower bound
	 * when `form.bound`. The solve reports POUNCE's iterations; stopping it
	 * keeps nothing, since a schedule is only meaningful once solved. */
	schedule = async (c: WaterCase, requested: WaterScheduleForm) => {
		const url = this.deps.wasmUrl;
		if (!url || c.running) return;
		const { abort, control, finish } = this.#start(c);
		const form = {
			...requested,
			speeds: requested.speeds.map(({ pump, min, max }) => ({ pump, min, max }))
		};
		const problem = scheduleProblem(form);
		c.setRun({
			kind: 'schedule',
			options: form,
			nodes: [],
			links: [],
			steps: [],
			events: [],
			duration: c.network.duration,
			status: 'running',
			notes: [],
			detail: 'Starting'
		});
		c.stepIndex = 0;
		c.followLatest = false;
		const live = () => this.#runs.get(c.id) === abort;
		const update = (patch: Partial<WaterRun>) => {
			if (c.schedule && live()) c.setRun({ ...c.schedule, ...patch }, false);
		};
		const onProgress = (r: WaterSolveEvent) => {
			if ('event' in r && r.event === 'phase') {
				update({ detail: r.label });
			} else if ('Refit' in r) {
				const phase = `Refit ${r.Refit.refit} of the pump power curves`;
				update({ detail: phase });
			} else if ('event' in r && r.event === 'iteration') {
				update({ detail: iterationLabel(r) });
			}
		};
		// The bound runs beside the schedule (a busy worker gets a sibling).
		const bound = form.bound
			? waterScheduleBound(url, c.text, problem, { signal: abort.signal }).then(
					(b) => b.lower_bound,
					// Stopped (a newer run replaced it) is not a failure: no bound.
					(e: unknown) =>
						abort.signal.reason?.name === 'TimeoutError'
							? { error: 'Time limit reached.' }
							: abort.signal.aborted
								? null
								: { error: errorText(e) }
				)
			: null;
		try {
			const outcome = await scheduleWaterPumps(
				url,
				c.text,
				problem,
				form.formulation,
				{},
				{
					control,
					onProgress,
					signal: abort.signal
				}
			);
			if (!live()) return;
			if (outcome.kind === 'stopped') {
				update({ status: 'stopped', detail: null, notes: [stopNote(outcome.stopped)] });
				abort.abort();
				if (c.simulation) c.show('simulation');
				return;
			}
			abort.signal.throwIfAborted();
			const sol = outcome.result;
			const summary: WaterScheduleSummary = {
				formulation: sol.formulation,
				energy_kwh: sol.energy_kwh,
				cost: sol.cost,
				water_cost: sol.water_cost,
				prices: form.prices,
				bound: bound ? 'running' : null,
				tanks: sol.tanks,
				fit_errors: sol.fit_errors,
				refits: sol.refits,
				iterations: sol.iterations
			};
			update({
				nodes: sol.nodes,
				links: sol.links,
				steps: sol.periods.map((p) => ({
					time: p.time,
					flows: p.flows,
					heads: p.heads,
					emitter_flows: p.emitter_flows,
					solver: 'Nc' as const,
					residuals: p.residuals,
					tank_closed: [],
					speeds: p.speeds,
					pump_power: p.pump_power
				})),
				duration: sol.duration || sol.periods.length * sol.step,
				status: 'done',
				detail: null,
				schedule: summary
			});
			c.show('schedule');
			c.stepIndex = 0;
			if (bound) {
				const b = await bound;
				// Unless a newer schedule replaced this one meanwhile.
				if (c.schedule?.schedule === summary)
					c.setRun({ ...c.schedule, schedule: { ...summary, bound: b } }, false);
			}
		} catch (e) {
			if (!live()) return;
			update(
				abort.signal.aborted
					? { status: 'stopped', detail: null }
					: { status: 'failed', detail: null, notes: [errorText(e)] }
			);
			// A failed schedule has no use for its bound: free that worker.
			abort.abort();
			// Nothing to show from the schedule: back to the simulation.
			if (c.simulation) c.show('simulation');
		} finally {
			finish();
		}
	};

	/** Stop `c`'s running simulation or schedule. */
	stop = (c: WaterCase) => {
		this.#runs.get(c.id)?.abort();
	};

	/** A stop for the run of `c` registered now (none if none is): it stops
	 * that run only, never one started after it. A run registers when its
	 * action is called, before the action's first await. */
	stopper = (c: WaterCase): (() => void) => {
		const run = this.#runs.get(c.id);
		return () => run?.abort();
	};

	/** Show step `index` of `c`'s run; moving off the newest step stops the
	 * dock following a running simulation. */
	seek = (c: WaterCase, index: number) => {
		const n = c.run?.steps.length ?? 0;
		if (!n) return;
		c.stepIndex = Math.max(0, Math.min(n - 1, Math.round(index)));
		c.followLatest = c.stepIndex === n - 1;
	};

	remove = async (c: WaterCase, event?: MouseEvent) => {
		event?.stopPropagation();
		this.#coordinateReads.get(c)?.abort();
		this.stop(c);
		c.selectedNodeId = null;
		c.selectedLinkId = null;
		await this.deps.hydrateFallback(this.host.app.removeWater(c.id));
	};

	#case(id: string): WaterCase | null {
		return this.host.app.waterCases.find((c) => c.id === id) ?? null;
	}
}
