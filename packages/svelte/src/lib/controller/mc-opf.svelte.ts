import {
	inspectMcOpf,
	probeMcOpfWorker,
	solveMcOpf,
	type McDispatchBounds,
	type McDispatchChannel,
	type McOpfInventory,
	type McOpfReport,
	type McOpfRequest,
	type McLinearOpfOptions,
	type McNonlinearOpfOptions,
	type McOpfScaling,
	type SolveEvent
} from '@tellegen/engine';
import { deviceKey as dispatchId } from '../diagram/dispatch-insights.js';
import type { MulticonductorCase } from '../state.svelte.js';
import { snapshotFromMcOpf, type DispatchView } from '../diagram/dispatch.js';

export type DistributionCalculation = 'mc_ac_pf' | McOpfRequest['calculation'];
type Iteration = Extract<SolveEvent, { event: 'iteration' }>;
type Host = {
	url: string;
	enabled: () => boolean;
	current: () => boolean;
};
type Run = { key: string; report: McOpfReport };

export { dispatchId };

/** Case-local experiment. Never replace the feeder's stored PF session,
 * saved Study, load edits or overview with a dispatch calculation. */
export class DistributionOpf {
	private host = $state.raw<Host | null>(null);
	private source = $state.raw<(() => boolean) | null>(null);
	private inspected = $state.raw<McOpfInventory | null>(null);
	private completed = $state.raw<Run | null>(null);
	private pending = $state.raw<AbortController | null>(null);
	private chosen = $state<DistributionCalculation>('mc_ac_pf');
	get calculation(): DistributionCalculation {
		return this.host?.enabled() ? this.chosen : 'mc_ac_pf';
	}
	get active() {
		return this.calculation !== 'mc_ac_pf';
	}
	get loading() {
		return !!this.pending;
	}
	get inventory() {
		return this.source?.() ? this.inspected : null;
	}
	controls = $state<McDispatchBounds[]>([]);
	enabled = $derived.by(() =>
		Object.fromEntries(this.controls.map((row) => [dispatchId(row.target), row]))
	);
	objective: McOpfInventory['default_objective'] = $state('auto');
	energizedOnly = $state(false);
	preparation = $state<NonNullable<McLinearOpfOptions['preparation']>>('lower');
	reference = $state<NonNullable<McLinearOpfOptions['reference']>>('baseline');
	neutral = $state(false);
	linearTolerance = $state(1e-9);
	linearIterations = $state(200);
	start: NonNullable<McNonlinearOpfOptions['start']> = $state('case');
	tolerance = $state(1e-9);
	acceptable = $state(1e-8);
	constraint = $state(1e-9);
	iterations = $state(1000);
	seconds = $state<number | undefined>();
	acceptance = $state(1e-6);
	duals = $state(false);
	/** The solver's coordinates. The model does not depend on them. */
	coordinates = $state<'global' | 'per_unit' | 'zonal_ampacity'>('global');
	perUnitPower = $state(1e6);
	fixedPower = $state(1e6);
	fallbackPower = $state(1e6);
	lowVoltage = $state(1000);
	phase = $state('');
	samples = $state.raw<Iteration[]>([]);
	error = $state('');
	view = $state<DispatchView>('point');
	sequence = $state(0);
	constructor(
		private owner: MulticonductorCase,
		private api = { inspectMcOpf, probeMcOpfWorker, solveMcOpf }
	) {}

	report = $derived.by((): McOpfReport | null => {
		if (!this.inventory || !this.active || !this.completed) return null;
		return this.completed.key === JSON.stringify(this.request()) ? this.completed.report : null;
	});
	snapshot = $derived.by(() => {
		const graph = this.owner.overviewInputs;
		const report = this.report;
		return graph && report
			? snapshotFromMcOpf(report, this.view, graph.buses, graph.branches)
			: null;
	});

	toggle(row: McDispatchChannel, move: boolean) {
		const id = dispatchId(row.target);
		this.controls = this.controls.filter((r) => dispatchId(r.target) !== id);
		if (move)
			this.controls.push({
				target: row.target,
				active_w: [row.active_w[0] ?? row.baseline_w, row.active_w[1] ?? row.baseline_w],
				reactive_var: [
					row.reactive_var[0] ?? row.baseline_var,
					row.reactive_var[1] ?? row.baseline_var
				]
			});
	}

	get problem(): string {
		const inventory = this.inventory;
		if (!inventory) return 'Read the current feeder before solving.';
		if (inventory.selection_required && !this.energizedOnly)
			return 'Review the exclusions and select the energized network.';
		const positive = (v: number) => Number.isFinite(v) && v > 0;
		const count = (v: number) => positive(v) && Number.isInteger(v) && v <= 2147483647;
		if (this.calculation === 'mc_linear_opf' || this.start === 'refine') {
			if (
				!(this.linearTolerance >= 1e-12 && this.linearTolerance <= 1e-4) ||
				!count(this.linearIterations)
			)
				return 'Use a linear tolerance between 1e-12 and 1e-4 and a positive integer iteration limit.';
		}
		if (
			this.calculation === 'mc_ac_opf' &&
			(!count(this.iterations) ||
				![this.tolerance, this.acceptable, this.constraint, this.acceptance].every(positive) ||
				(this.seconds !== undefined && !positive(this.seconds)))
		)
			return 'Use positive nonlinear tolerances, an integer iteration limit and an optional positive time limit.';
		if (
			this.calculation === 'mc_ac_opf' &&
			((this.coordinates === 'per_unit' && !positive(this.perUnitPower)) ||
				(this.coordinates === 'zonal_ampacity' &&
					![this.fixedPower, this.fallbackPower, this.lowVoltage].every(positive)))
		)
			return 'Use positive power bases and a positive low voltage threshold.';
		for (const channel of inventory.channels) {
			const selected = this.enabled[dispatchId(channel.target)];
			if (!selected) continue;
			for (const key of ['active_w', 'reactive_var'] as const) {
				const [lo, hi] = channel[key];
				const [a, b] = selected[key];
				if (
					![a, b].every(Number.isFinite) ||
					a > b ||
					(lo !== null && a < lo) ||
					(hi !== null && b > hi)
				)
					return `Check the ${key === 'active_w' ? 'W' : 'var'} bounds on ${channel.target.device}, channel ${channel.target.channel + 1}.`;
			}
		}
		return '';
	}

	private get scaling(): McOpfScaling {
		if (this.coordinates === 'per_unit') return { per_unit: { power_base_va: this.perUnitPower } };
		if (this.coordinates === 'zonal_ampacity')
			return {
				zonal_ampacity: {
					fixed_power_base_va: this.fixedPower,
					fallback_power_base_va: this.fallbackPower,
					low_voltage_threshold_v: this.lowVoltage
				}
			};
		return this.coordinates;
	}

	private request(): McOpfRequest {
		const dispatch = { objective: this.objective, controls: this.controls };
		const energized_only = this.energizedOnly;
		const linear = {
			preparation: this.preparation,
			reference: this.reference,
			require_neutral_provenance: this.neutral,
			tolerance: this.linearTolerance,
			max_iterations: this.linearIterations
		};
		if (this.calculation === 'mc_linear_opf')
			return { calculation: 'mc_linear_opf', dispatch, energized_only, options: linear };
		return {
			calculation: 'mc_ac_opf',
			dispatch,
			energized_only,
			options: {
				start: this.start,
				...(this.start === 'refine' ? { linear } : {}),
				solver: {
					tolerance: this.tolerance,
					acceptable_tolerance: this.acceptable,
					constraint_tolerance: this.constraint,
					max_iterations: this.iterations,
					...(this.seconds === undefined ? {} : { time_limit_s: this.seconds })
				},
				options: {
					acceptance_tolerance: this.acceptance,
					collect_duals: this.duals,
					// Omitted at the default, so an older worker still reads the request.
					...(this.coordinates === 'global' ? {} : { scaling: this.scaling })
				}
			}
		};
	}

	restoreDefaults() {
		if (this.owner.solving) return;
		this.preparation = 'lower';
		this.reference = 'baseline';
		this.neutral = false;
		this.linearTolerance = 1e-9;
		this.linearIterations = 200;
		this.start = 'case';
		this.tolerance = 1e-9;
		this.acceptable = 1e-8;
		this.constraint = 1e-9;
		this.iterations = 1000;
		this.seconds = undefined;
		this.acceptance = 1e-6;
		this.duals = false;
		this.coordinates = 'global';
		this.perUnitPower = 1e6;
		this.fixedPower = 1e6;
		this.fallbackPower = 1e6;
		this.lowVoltage = 1000;
		this.error = '';
	}

	stop() {
		if (this.pending) {
			this.pending.abort();
			this.error = 'Dispatch cancelled.';
		}
	}

	/** Go back to the power flow. */
	leave() {
		this.stop();
		this.chosen = 'mc_ac_pf';
	}

	async choose(calculation: DistributionCalculation, host: Host) {
		if (this.owner.solving) return;
		this.host = host;
		this.chosen = calculation;
		this.error = '';
		if (this.active && !this.inventory) await this.inspect();
	}

	inspect() {
		return this.perform(null);
	}

	async run(refine = false) {
		if (this.loading || this.owner.solving) return false;
		if (refine) {
			if (this.report?.calculation !== 'mc_linear_opf' || !this.report.checked) return false;
			this.chosen = 'mc_ac_opf';
			this.start = 'refine';
		}
		if (this.problem) {
			this.error = this.problem;
			return false;
		}
		return this.perform($state.snapshot(this.request()));
	}

	private async perform(request: McOpfRequest | null) {
		const c = this.owner;
		const host = this.host;
		if (!host || !this.active || c.solving || !host.current()) return false;
		const source = c.mcInput;
		if (!source) {
			this.error = 'Open a distribution input before running dispatch.';
			return false;
		}
		const revision = c.revisionGeneration;
		const edits = c.mcEditRevision;
		const session = c.mcSession;
		const current = () =>
			c.mcInput === source &&
			c.mcSession === session &&
			c.revisionGeneration === revision &&
			c.mcEditRevision === edits;
		const job = new AbortController();
		const signal = job.signal;
		const valid = () =>
			current() && host.current() && host.enabled() && !signal.aborted && c.solveAbort === job;
		this.pending = job;
		c.solveAbort = job;
		c.solving = true;
		this.samples = [];
		this.error = '';
		this.phase = request ? 'Reading current operating point' : 'Checking solver availability';
		this.completed = null;
		try {
			if (!request && !(await this.api.probeMcOpfWorker(host.url, undefined, signal))) {
				throw new Error(
					'Distribution OPF is unavailable. Check the AC OPF download or select power flow.'
				);
			}
			if (!valid()) return false;
			const json = session
				? await session.inputModule()
				: typeof source === 'string'
					? source
					: await source.moduleJson();
			if (!valid()) return false;
			if (!request) {
				const inventory = await this.api.inspectMcOpf(host.url, json, { signal });
				if (!valid()) return false;
				this.inspected = inventory;
				this.source = current;
				this.energizedOnly = !!inventory.scope && !inventory.selection_required;
				this.controls = [];
				this.objective = 'auto';
				return true;
			}
			const key = JSON.stringify(request);
			const report = await this.api.solveMcOpf(host.url, json, request, {
				signal,
				onProgress: (event) => {
					if (!valid()) return;
					if (event.event === 'phase') this.phase = event.label;
					if (event.event === 'iteration') {
						const previous = this.samples.at(-1);
						this.samples =
							previous &&
							(previous.elapsed_s > event.elapsed_s || previous.iteration >= event.iteration)
								? [event]
								: [...this.samples.slice(-119), event];
					}
				}
			});
			if (!valid() || key !== JSON.stringify(this.request())) return false;
			this.view = 'point';
			this.completed = { key, report };
			if (c.graph) c.schematic = true;
			this.sequence++;
			return true;
		} catch (reason) {
			if (current() && host.current() && c.solveAbort === job)
				this.error = signal.aborted
					? 'Dispatch cancelled.'
					: reason instanceof Error
						? reason.message
						: String(reason);
			return false;
		} finally {
			if (this.pending === job) this.pending = null;
			if (c.solveAbort === job) {
				c.solveAbort = null;
				c.solving = false;
			}
		}
	}
}
