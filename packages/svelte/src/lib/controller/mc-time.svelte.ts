import type {
	BrowserMcSimulation,
	McSimulationInfo,
	McSimulationProgress,
	McSimulationRequest,
	McVoltageExtreme
} from '@tellegen/engine/simulation';
import { outsideColor, sensColor, type RGBA } from '../colors.js';
import { errorText } from '../format.js';
import {
	BusVoltages,
	type PhaseTrace,
	type VoltageLimits,
	type VoltageReference
} from '../mc-time-voltages.js';
import { timeSimulationCsv } from '../mc-time-export.js';
import type { MulticonductorCase } from '../state.svelte.js';

/** The script a case was opened from, with the files it reads. */
export interface McTimeSource {
	main: string;
	files: () => { path: string; bytes: Uint8Array }[];
}

type Create = (typeof import('@tellegen/engine/simulation'))['createMcSimulation'];
const create: Create = async (...args) =>
	(await import('@tellegen/engine/simulation')).createMcSimulation(...args);

/** The smallest range of the map's voltage scale, per unit. */
const MIN_SPREAD = 0.01;
/** The same for a change of voltage. */
const MIN_CHANGE = 0.001;

/** What the bus colours show: one moment, or something of the whole run. */
export type McTimeView = 'step' | 'lowest' | 'highest' | 'outside' | 'change';

/** What a run is compared with: another case's run, step by step, or one step
 * of this run. */
export interface McTimeReference {
	sim: McTimeSimulation;
	label: string;
	step: number | null;
}

/** One case's OpenDSS time simulation (experimental). It reads the script
 * again, so it never touches the case's power flow, load edits or Studies. */
export class McTimeSimulation {
	source = $state.raw<McTimeSource | null>(null);
	private enabled = $state.raw<(() => boolean) | null>(null);
	private simulation = $state.raw<BrowserMcSimulation | null>(null);
	private voltages: BusVoltages | null = null;
	private abort: AbortController | null = null;
	/** The request `simulation` was made with. */
	private made = $state('');
	phase = $state<'idle' | 'reading' | 'running'>('idle');
	progress = $state.raw<McSimulationProgress | null>(null);
	error = $state('');
	stepIndex = $state(0);
	/** Show each new step as it arrives, until the time is moved. */
	private follow = true;
	/** Record every bus, or only the selected one. */
	everyBus = $state(true);
	/** The selected bus when the script was read. A run keeps it, so that
	 * another selection does not end a run that can go on. */
	private recordedBus = $state<string | null>(null);
	controlsOff = $state(false);
	/** How many steps the next run solves; all that remain if empty. */
	steps = $state<number | null>(null);
	/** The voltage limits to judge by, per unit. A script rarely has any, so
	 * there are none until they are entered. */
	lowLimit = $state<number | null>(null);
	highLimit = $state<number | null>(null);
	private chosenView = $state<McTimeView>('step');
	private reference = $state.raw<McTimeReference | null>(null);
	/** The chart's other axis: the time, or the share of the run. */
	chart = $state<'time' | 'duration'>('time');
	exporting = $state(false);

	constructor(
		private readonly owner: Pick<
			MulticonductorCase,
			'graph' | 'mcOptions' | 'selectedBusId' | 'selectedEdgeId'
		> &
			Partial<Pick<MulticonductorCase, 'dispatch'>>,
		private readonly make: Create = create
	) {}

	get active(): boolean {
		return !!this.source && !!this.enabled?.();
	}
	get info(): McSimulationInfo | null {
		return this.active ? (this.simulation?.info ?? null) : null;
	}
	completed = $derived(this.active ? (this.progress?.completed_steps ?? 0) : 0);
	/** The sample time of every completed step, in seconds. */
	times = $derived(
		this.completed && this.simulation ? this.simulation.series('time_s') : new Float64Array()
	);
	duration = $derived(this.info ? this.info.step_count * this.info.step_s : 0);
	failure = $derived(
		this.progress && typeof this.progress.status === 'object' ? this.progress.status.failed : null
	);
	finished = $derived(this.progress?.status === 'finished');
	/** The settings changed since the script was read. */
	stale = $derived(!!this.simulation && this.made !== JSON.stringify(this.request()));
	/** The next run goes on from the completed steps. */
	resumes = $derived(this.completed > 0 && !this.finished && !this.failure && !this.stale);
	/** Why a run cannot start. */
	problem = $derived.by(() => {
		if (this.steps !== null && !(Number.isInteger(this.steps) && this.steps > 0))
			return 'Enter a whole number of steps, or leave the field empty for all of them.';
		return !this.everyBus && !this.resumes && this.owner.selectedBusId === null
			? 'Select the bus to record, or record every bus.'
			: '';
	});
	/** The distance from the rated voltage at either end of the map's scale. */
	spread = $derived(
		this.completed && this.voltages?.spread ? Math.max(MIN_SPREAD, this.voltages.spread) : null
	);
	limitsProblem = $derived.by(() => {
		const { lowLimit: low, highLimit: high } = this;
		const invalid = (v: number | null) => v !== null && !(v > 0 && v < 2);
		if (invalid(low) || invalid(high))
			return 'Enter limits per unit of the rated voltage, such as 0.95.';
		return low !== null && high !== null && low >= high
			? 'The lower limit must be below the upper limit.'
			: '';
	});
	limits = $derived.by((): VoltageLimits | null =>
		this.limitsProblem || (this.lowLimit === null && this.highLimit === null)
			? null
			: { low: this.lowLimit ?? -Infinity, high: this.highLimit ?? Infinity }
	);
	/** Time outside the limits: in all, per bus, and the bus with the most. */
	outside = $derived(this.limits && this.timeOutside(this.limits));
	timeOutside(limits: VoltageLimits) {
		const { voltages, completed } = this;
		if (!voltages || !completed) return null;
		const step = this.simulation!.info.step_s;
		const buses = new Map([...voltages.outside(limits)].map(([bus, n]) => [bus, n * step]));
		let total = 0;
		for (let k = 0; k < completed; k++) if (voltages.isOutside(k, limits)) total += step;
		let longest: string | null = null;
		for (const [bus, t] of buses) if (longest === null || t > buses.get(longest)!) longest = bus;
		return { total, buses, longest, most: longest === null ? 0 : buses.get(longest)! };
	}
	/** The comparison, while both sides have results. */
	comparison = $derived.by(() => {
		const { reference, voltages, completed } = this;
		if (!reference || !completed || !voltages) return null;
		const theirs = reference.sim.completed;
		if (!theirs || !reference.sim.voltages || (reference.step ?? 0) >= theirs) return null;
		const from: VoltageReference = { voltages: reference.sim.voltages, step: reference.step };
		const largest = voltages.largestChange(from);
		return {
			...reference,
			from,
			largest,
			spread: Math.max(MIN_CHANGE, Math.abs(largest?.by ?? 0))
		};
	});
	/** The chosen reference, also while it has no results to compare. */
	get comparedWith(): McTimeReference | null {
		return this.reference;
	}
	/** Compare with another run or time, and colour the map by the change. */
	compare(reference: McTimeReference | null) {
		this.reference = reference;
		this.chosenView = reference ? 'change' : 'step';
	}
	/** Whether both runs have their steps at the same times. */
	sameSteps(other: McTimeSimulation): boolean {
		return this.info?.step_s === other.info?.step_s && this.times[0] === other.times[0];
	}
	/** The bus voltages of the completed steps. */
	get recorded(): BusVoltages | null {
		return this.completed ? this.voltages : null;
	}
	/** All phase voltages together at every step; null if one bus is recorded. */
	feeder = $derived(this.completed && this.voltages ? this.voltages.feeder(this.completed) : null);
	get view(): McTimeView {
		const { chosenView: view } = this;
		const missing = (view === 'outside' && !this.limits) || (view === 'change' && !this.comparison);
		return missing ? 'step' : view;
	}
	set view(view: McTimeView) {
		this.chosenView = view;
	}
	/** Each bus's furthest phase voltage at the shown step, per unit. */
	private levels = $derived(
		this.view === 'step' && this.completed && this.voltages
			? this.voltages.at(this.stepIndex)
			: null
	);
	colors = $derived.by((): ReadonlyMap<string, RGBA> | null => {
		const { view, spread, outside, voltages } = this;
		if (!this.completed || !voltages || spread === null) return null;
		const level = (pu: number) => sensColor((pu - 1) / spread);
		if (view === 'change') {
			const { from, spread: most } = this.comparison!;
			return new Map(
				[...voltages.change(this.stepIndex, from)].map(([bus, by]) => [bus, sensColor(by / most)])
			);
		}
		if (view === 'step') return new Map([...this.levels!].map(([bus, pu]) => [bus, level(pu)]));
		return new Map(
			[...voltages.extremes].map(([bus, range]) => [
				bus,
				view === 'outside'
					? outsideColor((outside?.buses.get(bus) ?? 0) / (outside?.most || 1))
					: level(range[view])
			])
		);
	});
	/** The selected bus over the run, or null while none is selected. */
	selected = $derived.by(() => {
		const bus = this.owner.selectedBusId;
		if (bus === null || !this.completed || !this.voltages) return null;
		return {
			bus,
			rated: this.voltages.ratedVolts(bus),
			range: this.voltages.extremes.get(bus) ?? null,
			traces: this.voltages.traces(bus, this.completed)
		};
	});
	/** The selected bus in the run compared with. */
	comparedTraces = $derived.by((): PhaseTrace[] => {
		const { comparison, selected } = this;
		if (!comparison || !selected || comparison.step !== null) return [];
		const { voltages } = comparison.from;
		const bus = voltages.find(selected.bus);
		return bus === null ? [] : voltages.traces(bus, comparison.sim.completed);
	});

	private request(): McSimulationRequest {
		const bus = this.completed ? this.recordedBus : this.owner.selectedBusId;
		return {
			solver: { power_flow: { ...this.owner.mcOptions } },
			record: { voltages: this.everyBus ? ['all'] : bus === null ? [] : [bus] },
			controls_off: this.controlsOff
		};
	}

	/** Choose this calculation and read the script. */
	choose(enabled: () => boolean): Promise<boolean> {
		this.owner.dispatch?.leave();
		this.enabled = enabled;
		return this.simulation || this.error ? Promise.resolve(true) : this.read();
	}

	leave() {
		this.stop();
		if (this.phase === 'reading') this.close();
		this.enabled = null;
	}

	/** Read the script with the current settings, and drop the previous run. */
	async read(): Promise<boolean> {
		const source = this.source;
		if (!source) return false;
		this.close();
		const abort = (this.abort = new AbortController());
		this.recordedBus = this.owner.selectedBusId;
		const request = this.request();
		this.phase = 'reading';
		try {
			const simulation = await this.make(source.files(), source.main, request, abort.signal);
			if (abort.signal.aborted) return false;
			this.simulation = simulation;
			this.made = JSON.stringify(request);
			this.voltages = this.owner.graph && new BusVoltages(simulation, this.owner.graph);
			return true;
		} catch (error) {
			if (!abort.signal.aborted) this.error = errorText(error);
			return false;
		} finally {
			if (this.abort === abort) this.phase = 'idle';
		}
	}

	/** Solve the remaining steps, or start again after the last one, a failed
	 * step or a changed setting. */
	async run(): Promise<void> {
		if (this.phase !== 'idle' || this.problem) return;
		if (!this.simulation || this.stale || this.finished || this.failure) {
			if (!(await this.read())) return;
		}
		const simulation = this.simulation!;
		this.phase = 'running';
		this.error = '';
		this.follow = true;
		try {
			await simulation.run({
				maxSteps: this.steps ?? undefined,
				onProgress: (progress) => {
					if (this.simulation !== simulation) return;
					this.voltages?.extend(progress.completed_steps);
					this.progress = progress;
					if (this.follow) this.stepIndex = Math.max(0, progress.completed_steps - 1);
				}
			});
		} catch (error) {
			if (this.simulation === simulation) this.error = errorText(error);
		} finally {
			if (this.simulation === simulation) this.phase = 'idle';
		}
	}

	/** End the run after the current step. Its steps stay. */
	stop() {
		if (this.phase === 'running') this.simulation?.stop();
	}

	seek(index: number) {
		if (!this.completed) return;
		this.follow = false;
		this.stepIndex = Math.min(this.completed - 1, Math.max(0, Math.round(index)));
	}

	/** The last step at or before `t`, or the first one. */
	stepAt(t: number): number {
		let lo = 0;
		let hi = this.times.length - 1;
		while (lo < hi) {
			const mid = (lo + hi + 1) >>> 1;
			if (this.times[mid] <= t) lo = mid;
			else hi = mid - 1;
		}
		return lo;
	}

	private showBus(id: string, step: number) {
		const bus = this.owner.graph?.buses.find((b) => b.id.toLowerCase() === id.toLowerCase());
		if (bus) {
			this.owner.selectedEdgeId = null;
			this.owner.selectedBusId = bus.id;
		}
		this.seek(step);
	}

	/** Show a voltage extreme: its step, and its bus on the map. */
	show(extreme: McVoltageExtreme) {
		this.showBus(extreme.bus, extreme.step_index);
	}

	/** Show the bus that is outside the limits for longest, at its worst step. */
	showLongest() {
		const bus = this.outside?.longest;
		const range = bus && this.voltages?.extremes.get(bus);
		if (!range) return;
		const { low, high } = this.limits!;
		const below = low - range.lowest > range.highest - high;
		this.showBus(bus, below ? range.lowestStep : range.highestStep);
	}

	/** Show where voltages next leave the limits, from the start again after
	 * the last time. The bus is the one furthest outside. */
	showNextOutside() {
		const { limits, voltages, completed } = this;
		if (!limits || !voltages) return;
		const starts = (k: number) =>
			voltages.isOutside(k, limits) && (k === 0 || !voltages.isOutside(k - 1, limits));
		for (let n = 1; n <= completed; n++) {
			const step = (this.stepIndex + n) % completed;
			if (!starts(step)) continue;
			this.showBus(voltages.furthestOutside(step, limits)!, step);
			return;
		}
	}

	/** Show the largest change: its step, and its bus on the map. */
	showLargestChange() {
		const largest = this.comparison?.largest;
		if (largest) this.showBus(largest.bus, largest.step);
	}

	/** The completed steps as CSV, or null after an error. */
	async csv(): Promise<Blob | null> {
		if (!this.simulation || this.exporting) return null;
		this.exporting = true;
		this.error = '';
		try {
			return await timeSimulationCsv(this.simulation);
		} catch (error) {
			this.error = errorText(error);
			return null;
		} finally {
			this.exporting = false;
		}
	}

	/** End the worker and drop the results. */
	close() {
		this.abort?.abort();
		this.abort = null;
		this.simulation?.free();
		this.simulation = null;
		this.voltages = null;
		this.progress = null;
		this.error = '';
		this.stepIndex = 0;
		this.phase = 'idle';
	}
}
