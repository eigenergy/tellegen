import {
	createStudy,
	errorCode,
	errorText,
	engineFailureContext,
	type EngineFailureContext,
	diagnoseLoadService,
	acScenarioMetrics,
	type Formulation,
	type ScenarioMetrics,
	type SavedComparisonData,
	type ResolvedSettings,
	type LoadServiceReport,
	type LoadServicePolicy
} from '@tellegen/engine';
import { TellegenToolError } from '@tellegen/webmcp';
import { electricalInventory, legacyCoordinateInput } from './controller/electrical-network.js';
import { diagnoseLiveCase } from './controller/diagnose.js';
import type { Controller } from './controller.svelte.js';
import type { SolvableCase } from './state.svelte.js';

export type { ScenarioMetrics, LoadServiceReport } from '@tellegen/engine';
export type Scenario<Id extends string | number = string> = {
	id: string;
	demand?: { bus_id: Id; delta_mw: number }[];
	ratings?: { branch_id: Id; delta_mw: number }[];
};
type Trial = Scenario<string | number>;
export type Polygon = number[][][];
export type ComparisonSpec = {
	scenarios?: Scenario[];
	sweep?: {
		kind: 'bus' | 'branch';
		delta_mw: number;
		ids?: string[];
		area?: number;
		polygon?: number[][];
		region?: string;
	};
	max_lmp_stddev_ratio?: number;
	rank_by?: 'generation_cost' | 'min_voltage' | 'max_loading';
};
type Edits = {
	demand: Record<number, number>;
	ratings: Record<number, number>;
};
type FailureDetails = {
	operation: string;
	stage: string;
	kind: EngineFailureContext['kind'] | 'comparison';
	evidence?: EngineFailureContext['evidence'];
	equipment?: { bus_ids: string[]; branch_ids: string[] };
};
function failureDetails(error: unknown, stage: string, scenario?: Trial): FailureDetails {
	const context = engineFailureContext(error) ?? {
		kind: 'comparison' as const,
		operation: 'compare_scenarios',
		stage
	};
	return {
		...context,
		...(scenario && {
			equipment: {
				bus_ids: (scenario.demand ?? []).map((d) =>
					typeof d.bus_id === 'number' ? scenario.id : d.bus_id
				),
				branch_ids: (scenario.ratings ?? []).map((r) =>
					typeof r.branch_id === 'number' ? scenario.id : r.branch_id
				)
			}
		})
	};
}
export type ComparisonRow = {
	id: string;
	status: 'solved' | 'infeasible' | 'failed';
	eligible: boolean;
	ineligible_reason?:
		'unserved_demand' | 'missing_rank_metric' | 'missing_bus_prices' | 'price_dispersion_limit';
	can_diagnose?: boolean;
	metrics?: ScenarioMetrics;
	error?: string;
	code?: string;
	failure?: FailureDetails;
	duration_ms?: number;
};
type Item = Edits & { id: string; scenario: Trial };
type Counts = {
	total: number;
	completed: number;
	successful: number;
	infeasible: number;
	failed: number;
	unfinished: number;
	qualified: number;
	missing_coordinates: number;
};
export type ComparisonPage = Counts & {
	id: string;
	case_id: string;
	formulation: Formulation;
	can_apply: boolean;
	status: Job['status'];
	baseline: ScenarioMetrics | null;
	rows: ComparisonRow[];
	units: {
		generation_cost_per_hour: string;
		lmp_stddev: string;
		max_loading: string;
		min_voltage: string;
	};
	can_undo: boolean;
	error?: string;
	failure?: FailureDetails & { code?: string };
};
type Job = {
	id: string;
	source: SolvableCase;
	revision: string;
	formulation: Formulation;
	started_at: string;
	spec: ComparisonSpec;
	status: 'running' | 'cancelled' | 'failed' | 'complete';
	abort: AbortController;
	input: string | null;
	settings: ResolvedSettings | null;
	initial: Edits;
	baseline: ScenarioMetrics | null;
	items: Map<string, Item>;
	results: ComparisonRow[];
	total: number;
	missing: number;
	diagnoses: Map<string, { scenario_id: string; report: LoadServiceReport }>;
	history: NonNullable<SavedComparisonData['history']>;
	undoRevision: string | null;
	error?: string;
	failure?: ComparisonPage['failure'];
};
type Host = {
	revision(c: SolvableCase): string;
	settings(c: SolvableCase, formulation?: Formulation): Promise<ResolvedSettings>;
	edits(c: SolvableCase, s: Trial): Edits;
	apply(c: SolvableCase, revision: string, edits: Edits, signal: AbortSignal, formulation?: Formulation): Promise<string>;
};

function invalid(message: string): never {
	throw new TellegenToolError('INVALID_INPUT', message);
}
function pointInRing(x: number, y: number, ring: number[][]): 'inside' | 'outside' | 'edge' {
	let inside = false;
	for (let i = 0, j = ring.length - 1; i < ring.length; j = i++) {
		const [ax, ay] = ring[j],
			[bx, by] = ring[i];
		if (
			x >= Math.min(ax, bx) &&
			x <= Math.max(ax, bx) &&
			y >= Math.min(ay, by) &&
			y <= Math.max(ay, by)
		) {
			const dx = bx - ax;
			const dy = by - ay;
			// Decimal coordinates can round an on-edge point to either side.
			// Scale the cross-product tolerance by coordinate precision and edge length.
			const precision =
				2 * Number.EPSILON * Math.max(1, Math.abs(ax), Math.abs(ay), Math.abs(bx), Math.abs(by));
			if (Math.abs((x - ax) * dy - (y - ay) * dx) <= precision * (Math.abs(dx) + Math.abs(dy)))
				return 'edge';
		}
		if (ay > y !== by > y && x < ((bx - ax) * (y - ay)) / (by - ay) + ax) inside = !inside;
	}
	return inside ? 'inside' : 'outside';
}
export function inPolygon(x: number, y: number, polygon: Polygon): boolean {
	const exterior = pointInRing(x, y, polygon[0]);
	if (exterior === 'edge') return true;
	return exterior === 'inside' && !polygon.slice(1).some((r) => pointInRing(x, y, r) === 'inside');
}

function selectable(element: { editable?: boolean; rate_mw?: number }) {
	return element.editable !== false && !(element.rate_mw !== undefined && element.rate_mw <= 0);
}

function sweepCases(
	c: SolvableCase,
	s: NonNullable<ComparisonSpec['sweep']>,
	regions: Record<string, Polygon[]>
) {
	if (s.kind === 'branch' && c.formulation === 'acpf')
		invalid('AC power flow does not support branch rating changes. Choose a bus demand sweep.');
	if (!Number.isFinite(s.delta_mw) || !['bus', 'branch'].includes(s.kind))
		invalid('Choose a bus or branch sweep and a finite MW change.');
	if (
		s.polygon &&
		(s.polygon.length < 3 ||
			s.polygon.some(
				(p) =>
					!Array.isArray(p) ||
					p.length !== 2 ||
					!p.every(Number.isFinite) ||
					Math.abs(p[0]) > 180 ||
					Math.abs(p[1]) > 90
			))
	)
		invalid('Use at least three geographic longitude/latitude pairs.');
	const region = s.region && Object.hasOwn(regions, s.region) ? regions[s.region] : undefined;
	if (s.region && !region)
		invalid('Unknown region for this case. Available regions: ' + Object.keys(regions).join(', '));
	const spatial = !!(region || s.polygon),
		network = electricalInventory(c);
	if (spatial && !network.geographic)
		invalid('Geographic selection needs source geographic coordinates.');
	const identity = network[s.kind];
	const requested =
		s.ids &&
		new Set(
			s.ids.map((id) => {
				const element = identity.byId.get(id);
				if (!element) invalid('A requested sweep ID does not exist in the selected case.');
				return element.id;
			})
		);
	const scenarios: Scenario<number>[] = [];
	let missing = 0;
	for (const element of s.kind === 'bus' ? network.buses : network.branches) {
		if (requested && !requested.has(element.id)) continue;
		if (!selectable(element)) continue;
		const sites =
			'from' in element
				? [network.bus.byId.get(element.from), network.bus.byId.get(element.to)]
				: [element];
		if (s.area !== undefined && !sites.some((b) => b?.area === s.area)) continue;
		if (spatial) {
			const points = sites.map((bus) => bus && network.position(bus));
			if (points.some((point) => !point)) {
				missing++;
				continue;
			}
			if (
				!points.every(
					(point) =>
						point &&
						(!region || region.some((p) => inPolygon(point[0], point[1], p))) &&
						(!s.polygon || inPolygon(point[0], point[1], [s.polygon]))
				)
			)
				continue;
		}
		const id = identity.publicId.get(element.id)!;
		scenarios.push(
			s.kind === 'bus'
				? { id, demand: [{ bus_id: element.id, delta_mw: s.delta_mw }] }
				: { id, ratings: [{ branch_id: element.id, delta_mw: s.delta_mw }] }
		);
	}
	return { scenarios, missing };
}
function rank(m: ScenarioMetrics | undefined, metric: ComparisonSpec['rank_by']): number | null {
	if (!m) return null;
	if (metric === 'min_voltage') return m.min_voltage === null ? null : -m.min_voltage;
	return metric === 'max_loading' ? m.max_loading : m.generation_cost_per_hour;
}

function rankedBy(metric: ComparisonSpec['rank_by']) {
	return (a: ComparisonRow, b: ComparisonRow) =>
		Number(b.eligible) - Number(a.eligible) ||
		(rank(a.metrics, metric) ?? Infinity) - (rank(b.metrics, metric) ?? Infinity) ||
		a.id.localeCompare(b.id);
}

function ineligibleReason(
	metrics: ScenarioMetrics,
	spec: ComparisonSpec,
	baseline: ScenarioMetrics
): ComparisonRow['ineligible_reason'] {
	if (!metrics.fully_served) return 'unserved_demand';
	if (rank(metrics, spec.rank_by) === null) return 'missing_rank_metric';
	if (spec.max_lmp_stddev_ratio !== undefined) {
		if (metrics.lmp_stddev === null || baseline.lmp_stddev === null) return 'missing_bus_prices';
		if (metrics.lmp_stddev > spec.max_lmp_stddev_ratio * baseline.lmp_stddev)
			return 'price_dispersion_limit';
	}
}

const historyLimit = 4;

export class ScenarioComparisons {
	#jobs = new Map<string, Job>();
	#manualRuns = new WeakMap<SolvableCase, number>();
	#applied = new Map<string, { source: SolvableCase; revision: string; initial: Edits; formulation: Formulation }>();
	#listeners = new Set<() => void>();
	#geography = new Map<string, { regions: Record<string, Polygon[]>; currency?: string }>();
	current: string | null = null;

	constructor(
		private ctrl: Controller,
		private host: Host
	) {}
	#operationSignal(signal?: AbortSignal) {
		return signal ? AbortSignal.any([signal, this.ctrl.disposalSignal]) : this.ctrl.disposalSignal;
	}
	configureCase(caseId: string, data: { regions: Record<string, Polygon[]>; currency?: string }) {
		this.#geography.set(caseId, data);
	}
	regions(caseId: string) {
		return Object.keys(this.#geography.get(caseId)?.regions ?? {});
	}
	/** Editable electrical sites, including rows absent from the map. Resolve
	 * numeric map selections to the same public IDs used for a sweep. */
	sites(kind: 'bus' | 'branch') {
		const c = this.ctrl.activeSolvable;
		if (
			!c?.network ||
			this.ctrl.app.studyView ||
			this.ctrl.app.activeMulti ||
			(kind === 'branch' && c.formulation === 'acpf')
		)
			return [];
		const network = electricalInventory(c);
		const rows = kind === 'bus' ? network.buses : network.branches;
		return rows.filter(selectable).map((row) => ({
			id: network[kind].publicId.get(row.id)!,
			number: row.id,
			name: 'from' in row ? row.from + ' to ' + row.to : (row.name ?? ''),
			current:
				'from' in row
					? row.rate_mw + (c.ratings[row.id] ?? 0)
					: row.demand_mw + (c.deltas[row.id] ?? 0)
		}));
	}
	/** Describe a run independently of later edits to the form or the live case.
	 * Keep the paged tool response and its output budget unchanged. */
	description(id: string, trialId?: string) {
		const job = this.#job(id);
		const spec = job.spec;
		const trial =
			trialId === undefined
				? undefined
				: (spec.scenarios?.find((s) => s.id === trialId) ?? job.items.get(trialId)?.scenario);
		const key = (target: string | number) => (typeof target === 'number' ? trialId! : target);
		// Only a sweep ID names one site. An authored scenario label can look
		// like an ID without identifying that equipment.
		const site =
			spec.sweep && trial && trialId && job.source.network
				? electricalInventory(job.source)[spec.sweep.kind].byId.get(trialId)
				: undefined;
		return {
			siteName: site && ('from' in site ? site.from + ' to ' + site.to : site.name?.trim()),
			name: job.source.network?.name ?? job.source.id,
			rankBy: spec.rank_by ?? 'generation_cost',
			priceRatio: spec.max_lmp_stddev_ratio,
			changes: [
				...(trial?.demand ?? []).map((d) => ({
					kind: 'bus' as const,
					id: key(d.bus_id),
					delta: d.delta_mw
				})),
				...(trial?.ratings ?? []).map((r) => ({
					kind: 'branch' as const,
					id: key(r.branch_id),
					delta: r.delta_mw
				}))
			]
		};
	}
	/** User-authored trials are private input, even on a hosted example. */
	manualRuns(c: SolvableCase) {
		return this.#manualRuns.get(c) ?? 0;
	}
	/** Check ownership before reading any cached rows, diagnoses or Undo receipts. */
	belongsToActiveCase(id: string, undo = false): boolean {
		const current = this.ctrl.activeSolvable;
		if (!current || this.ctrl.app.studyView) return false;
		const revision = this.host.revision(current);
		const job = this.#jobs.get(id);
		if (job?.source === current)
			return (undo ? job.undoRevision : job.revision) === revision;
		const applied = undo && this.#applied.get(id);
		return !!applied && applied.source === current && applied.revision === revision;
	}
	/** Fully resolved, absolute offsets from base, including changes made
	 * before starting a comparison. No cached rows outside the live grant. */
	previewChange(id: string, scenario?: string) {
		if (!this.belongsToActiveCase(id, scenario === undefined)) return null;
		const job = this.#jobs.get(id);
		const applied = this.#applied.get(id);
		const edits = scenario === undefined ? (applied ?? job)?.initial : job?.items.get(scenario);
		if (!edits) return null;
		return {
			formulation: (applied ?? job)?.formulation,
			demand: { ...edits.demand },
			ratings: { ...edits.ratings }
		};
	}
	subscribe(listener: () => void) {
		this.#listeners.add(listener);
		return () => {
			this.#listeners.delete(listener);
		};
	}
	#notify() {
		for (const listener of this.#listeners) listener();
	}
	#job(id: string) {
		const job = this.#jobs.get(id);
		if (!job) invalid('Unknown comparison. Start a comparison in this tab.');
		return job;
	}
	#live(job: Job, revision: string) {
		if (
			this.ctrl.app.studyView ||
			this.ctrl.activeSolvable !== job.source ||
			this.host.revision(job.source) !== revision
		)
			throw new TellegenToolError(
				'STALE_REVISION',
				'The electrical case changed. Run the comparison again.'
			);
	}
	async start(spec: ComparisonSpec, signal?: AbortSignal, source: 'user' | 'webmcp' = 'user'): Promise<string> {
		signal = this.#operationSignal(signal);
		signal.throwIfAborted();
		const c = this.ctrl.activeSolvable;
		if (this.ctrl.app.studyView || !c?.network || c.solving)
			throw new TellegenToolError('CASE_NOT_READY', 'Select a ready live electrical case.');
		const revision = this.host.revision(c);
		const legacyInput =
			(spec?.sweep?.region || spec?.sweep?.polygon) && legacyCoordinateInput(this.ctrl, c);
		if (legacyInput) {
			await legacyInput;
			signal.throwIfAborted();
			if (
				this.ctrl.activeSolvable !== c ||
				this.ctrl.app.studyView ||
				c.solving ||
				this.host.revision(c) !== revision
			)
				throw new TellegenToolError(
					'STALE_REVISION',
					'The source case changed while reading its coordinates.'
				);
		}
		if (this.current && this.#job(this.current).status === 'running')
			throw new TellegenToolError('CASE_SOLVING', 'Wait for or cancel the running comparison.');
		if (!spec || !!spec.scenarios === !!spec.sweep) invalid('Supply either scenarios or a sweep.');
		if (
			spec.max_lmp_stddev_ratio !== undefined &&
			(!Number.isFinite(spec.max_lmp_stddev_ratio) || spec.max_lmp_stddev_ratio < 0)
		)
			invalid('Price dispersion ratio must be finite and nonnegative.');
		const { scenarios, missing } = spec.sweep
			? sweepCases(c, spec.sweep, this.#geography.get(c.id)?.regions ?? {})
			: { scenarios: spec.scenarios!, missing: 0 };
		const items = new Map<string, Item>();
		const invalidRows: ComparisonRow[] = [];
		const names = new Set<string>();
		for (const s of scenarios) {
			if (!s.id || names.has(s.id)) invalid('Provide a unique, nonempty ID for each scenario.');
			names.add(s.id);
			try {
				if (c.formulation === 'acpf' && s.ratings?.some((edit) => edit.delta_mw !== 0))
					throw new TellegenToolError(
						'EDIT_NOT_SUPPORTED',
						'AC power flow does not support branch rating changes.'
					);
				items.set(s.id, { id: s.id, scenario: s, ...this.host.edits(c, s) });
			} catch (error) {
				if (!(error instanceof TellegenToolError)) throw error;
				invalidRows.push({
					id: s.id,
					status: 'failed',
					eligible: false,
					error: error.message,
					code: error.code,
					failure: failureDetails(error, 'validate_edits', s)
				});
			}
		}
		if (!scenarios.length && !spec.sweep) invalid('Provide at least one scenario.');
		const job: Job = {
			id: crypto.randomUUID(),
			started_at: new Date().toISOString(),
			spec: JSON.parse(JSON.stringify(spec)),
			source: c,
			revision: this.host.revision(c),
			formulation: c.formulation,
			status: 'running',
			items,
			total: scenarios.length,
			missing,
			diagnoses: new Map(),
			history: [],
			abort: new AbortController(),
			results: invalidRows,
			input: null,
			settings: null,
			baseline: null,
			undoRevision: null,
			initial: { demand: { ...c.deltas }, ratings: { ...c.ratings } }
		};
		// Keep recent results pageable without retaining a case per historical run forever.
		if (this.#jobs.size >= historyLimit) {
			const recent = [...this.#jobs.values()];
			const old = recent.find(
				(candidate) => candidate.source !== c || candidate.undoRevision !== job.revision
			);
			this.#jobs.delete((old ?? recent[0]).id);
		}
		this.current = job.id;
		if (source === 'user') this.#manualRuns.set(c, this.manualRuns(c) + 1);
		job.history.push({ at: job.started_at, action: 'started', revision: job.revision });
		this.#jobs.set(job.id, job);
		this.#notify();
		void this.#run(job);
		return job.id;
	}
	async #run(job: Job) {
		const signal = this.#operationSignal(job.abort.signal);
		let study: Awaited<ReturnType<typeof createStudy>> | undefined;
		let stage = 'prepare_case';
		try {
			[job.input, job.settings] = await Promise.all([
				this.ctrl.ensureStudyInputJson(job.source),
				this.host.settings(job.source)
			]);
			signal.throwIfAborted();
			this.#live(job, job.revision);
			if (!job.input) throw new Error('The electrical case input is unavailable.');
			const input = job.input,
				settings = job.settings;
			if (job.formulation === 'acopf' && !this.ctrl.acOpfWasmUrl)
				throw new TellegenToolError(
					'FORMULATION_UNAVAILABLE',
					'This browser build has no nonlinear AC optimizer.'
				);
			stage = 'create_study';
			if (job.formulation !== 'acopf')
				study = await createStudy(input, job.formulation, {
					isolated: true,
					signal,
					settings: {
						calculation: job.formulation,
						overrides: settings.effective
					}
				});
			const solve = (edits: Edits) =>
				study
					? study.scenarioMetrics(edits.demand, edits.ratings, signal)
					: acScenarioMetrics(
							this.ctrl.acOpfWasmUrl!,
							input,
							{ deltas: edits.demand, rates: edits.ratings },
							settings,
							signal
						);
			stage = 'solve_baseline';
			job.baseline = await solve(job.initial);
			job.spec.rank_by ??=
				job.baseline.generation_cost_per_hour !== null
					? 'generation_cost'
					: job.baseline.min_voltage !== null
						? 'min_voltage'
						: 'max_loading';
			if (rank(job.baseline, job.spec.rank_by) === null)
				throw new TellegenToolError(
					'METRIC_UNAVAILABLE',
					`The baseline does not supply ${job.spec.rank_by} for ranking.`
				);
			const ratio = job.spec.max_lmp_stddev_ratio;
			if (ratio !== undefined && job.baseline.lmp_stddev === null)
				throw new Error('The baseline has no complete set of economic bus prices.');
			stage = 'solve_trial';
			for (const item of job.items.values()) {
				signal.throwIfAborted();
				const started = performance.now();
				let row: ComparisonRow;
				try {
					const metrics = await solve(item);
					const reason = ineligibleReason(metrics, job.spec, job.baseline);
					row = {
						id: item.id,
						status: 'solved',
						eligible: !reason,
						...(reason && { ineligible_reason: reason }),
						metrics
					};
				} catch (error) {
					signal.throwIfAborted();
					const code = errorCode(error);
					row = {
						id: item.id,
						status: code === 'infeasible' ? 'infeasible' : 'failed',
						eligible: false,
						code,
						error: errorText(error),
						failure: failureDetails(error, stage, item.scenario)
					};
					if (!code || code === 'internal' || row.failure?.kind === 'worker') {
						row.duration_ms = performance.now() - started;
						job.results.push(row);
						throw error;
					}
				}
				row.duration_ms = performance.now() - started;
				job.results.push(row);
				this.#notify();
			}
			job.status = 'complete';
		} catch (error) {
			job.status = signal.aborted ? 'cancelled' : 'failed';
			if (!signal.aborted) {
				job.error = errorText(error);
				job.failure = {
					...failureDetails(error, stage),
					code: error instanceof TellegenToolError ? error.code : errorCode(error)
				};
			}
		} finally {
			study?.free();
			job.history.push({ at: new Date().toISOString(), action: job.status });
			this.#notify();
		}
	}
	cancel(id: string) {
		this.#job(id).abort.abort();
	}
	#counts(job: Job): Counts {
		const successful = job.results.filter((r) => r.status === 'solved').length,
			infeasible = job.results.filter((r) => r.status === 'infeasible').length,
			completed = job.results.length;
		return {
			total: job.total,
			completed,
			successful,
			infeasible,
			failed: completed - successful - infeasible,
			unfinished: job.total - completed,
			qualified: job.results.filter((r) => r.eligible).length,
			missing_coordinates: job.missing
		};
	}
	page(id: string, offset = 0, limit = 20): ComparisonPage {
		const job = this.#job(id);
		const rows = [...job.results].sort(rankedBy(job.spec.rank_by));
		const currency = this.#geography.get(job.source.id)?.currency ?? 'case cost units';
		const live =
			this.ctrl.activeSolvable === job.source && !this.ctrl.app.studyView && !job.source.solving;
		const revision = live ? this.host.revision(job.source) : null;
		return {
			id,
			case_id: job.source.id,
			formulation: job.formulation,
			can_apply: revision === job.revision,
			status: job.status,
			baseline: job.baseline,
			units: {
				generation_cost_per_hour: currency + '/h',
				lmp_stddev: currency + '/MWh',
				max_loading: 'fraction',
				min_voltage: 'pu'
			},
			...this.#counts(job),
			rows: rows.slice(offset, offset + limit).map((row) => ({
				...row,
				can_diagnose:
					!!job.input &&
					!!job.settings &&
					job.items.has(row.id) &&
					(row.status !== 'solved' || row.ineligible_reason === 'unserved_demand')
			})),
			can_undo: !!job.undoRevision && revision === job.undoRevision,
			...(job.error ? { error: job.error, failure: job.failure } : {})
		};
	}
	async apply(id: string, scenario: string, signal?: AbortSignal) {
		signal = this.#operationSignal(signal);
		signal.throwIfAborted();
		const job = this.#job(id);
		this.#live(job, job.revision);
		if (!job.results.some((r) => r.id === scenario && r.status === 'solved'))
			invalid('Select a scenario with a solver result.');
		job.undoRevision = await this.host.apply(
			job.source,
			job.revision,
			job.items.get(scenario)!,
			signal
		);
		job.history.push({
			at: new Date().toISOString(),
			action: 'applied',
			scenario_id: scenario,
			revision: job.undoRevision
		});
		this.#notify();
	}
	/** Share the live Undo boundary with the legacy capacity-planning tool. */
	recordApplied(c: SolvableCase, previous: Edits, formulation = c.formulation): string {
		for (const [id, entry] of this.#applied)
			if (entry.source === c)
				this.#applied.delete(id);
		if (this.#applied.size >= historyLimit) {
			const [oldest] = this.#applied.keys();
			this.#applied.delete(oldest);
		}
		const id = crypto.randomUUID();
		this.#applied.set(id, {
			source: c,
			formulation,
			revision: this.host.revision(c),
			initial: {
				demand: { ...previous.demand },
				ratings: { ...previous.ratings }
			}
		});
		this.#notify();
		return id;
	}
	async undo(id: string, signal?: AbortSignal) {
		signal = this.#operationSignal(signal);
		signal.throwIfAborted();
		const applied = this.#applied.get(id);
		if (applied) {
			if (
				this.ctrl.activeSolvable !== applied.source ||
				this.ctrl.app.studyView ||
				this.host.revision(applied.source) !== applied.revision
			)
				throw new TellegenToolError('STALE_REVISION', 'The electrical case changed after Apply.');
			await this.host.apply(applied.source, applied.revision, applied.initial, signal, applied.formulation);
			this.#applied.delete(id);
			this.#notify();
			return;
		}
		const job = this.#job(id);
		if (!job.undoRevision) invalid('This comparison has no applied result to undo.');
		this.#live(job, job.undoRevision);
		job.revision = await this.host.apply(job.source, job.undoRevision, job.initial, signal);
		job.history.push({ at: new Date().toISOString(), action: 'undone', revision: job.revision });
		job.undoRevision = null;
		this.#notify();
	}
	async diagnose(
		id: string,
		scenario: string,
		signal?: AbortSignal,
		policy: LoadServicePolicy = { mode: 'minimum_unserved' }
	) {
		signal = this.#operationSignal(signal);
		signal.throwIfAborted();
		const job = this.#job(id),
			item = job.items.get(scenario);
		if (!job.input || !item || !job.settings) invalid('Choose a trial whose network data and calculation settings are available.');
		const key = JSON.stringify([scenario, policy]);
		const cached = job.diagnoses.get(key);
		if (cached) return cached.report;
		const report = await diagnoseLoadService(
			job.input,
			job.formulation,
			{ deltas: item.demand, rates: item.ratings },
			job.settings,
			this.ctrl.acOpfWasmUrl,
			signal,
			policy
		);
		job.diagnoses.set(key, { scenario_id: scenario, report });
		job.history.push({ at: new Date().toISOString(), action: 'diagnosed', scenario_id: scenario });
		return report;
	}
	diagnoseLive(signal?: AbortSignal, policy?: LoadServicePolicy) {
		return diagnoseLiveCase(this.ctrl, this.#operationSignal(signal), policy);
	}

	diagnostics() {
		const job = this.current ? this.#jobs.get(this.current) : null;
		if (!job) return null;
		return {
			case_id: job.source.id,
			job_id: job.id,
			operation: 'compare_scenarios',
			formulation: job.formulation,
			status: job.status,
			started_at: job.started_at,
			error: job.error,
			failure: job.failure,
			...this.#counts(job),
			unserved_trials: job.results
				.filter((row) => row.ineligible_reason === 'unserved_demand')
				.map((row) => ({
					scenario_id: row.id,
					duration_ms: row.duration_ms,
					metrics: row.metrics
				})),
			diagnoses: [...job.diagnoses.values()],
			failures: job.results
				.filter((r) => r.status !== 'solved')
				.map(({ id, status, code, error, duration_ms, failure }) => ({
					scenario_id: id,
					status,
					code,
					error,
					failure,
					duration_ms
				}))
		};
	}
	async archive(id: string, selectedIds: string[]) {
		const job = this.#job(id);
		if (!job.input || !job.baseline || !selectedIds.length)
			invalid('Select at least one completed trial.');
		const ids = new Set(selectedIds);
		const selectedRows = job.results.filter((row) => ids.has(row.id));
		if (selectedRows.length !== ids.size) invalid('A selected trial has no result.');
		const selected = selectedRows.sort(rankedBy(job.spec.rank_by)).map((row) => {
			const item = job.items.get(row.id);
			return {
				demand: item?.demand ?? {},
				ratings: item?.ratings ?? {},
				...row
			};
		});
		return {
			input: job.input,
			analysis: {
				version: 1 as const,
				case_id: job.source.id,
				formulation: job.formulation,
				settings: job.settings,
				base_demand: job.initial.demand,
				base_ratings: job.initial.ratings,
				baseline: job.baseline,
				units: this.page(id, 0, 0).units,
				spec: job.spec,
				status: job.status,
				history: [...job.history],
				diagnoses: [...job.diagnoses.values()].filter((d) => ids.has(d.scenario_id)),
				counts: this.#counts(job),
				selected,
				started_at: job.started_at
			}
		};
	}
}
