import {
	openContingencyStudy,
	type BrowserContingencyStudy,
	type ContingencyInspection,
	type ContingencyDeck,
	type ContingencyResult,
	type ContingencyOperatingPoint,
	type ContingencyDetail,
	type ContingencyEquipment
} from '@tellegen/engine';
import { downloadText, type Controller, type SolvableCase } from '@tellegen/svelte';
import { caseRevision } from '@tellegen/svelte/webmcp';
import { trackUsage } from '#lib/analytics/client.js';
import { settings } from '../webmcp/contingency.js';
import { differences } from '../webmcp/contingency-report.js';
import {
	contingencyAttachment,
	loadContingencyInput,
	setContingencyDeck,
	type ContingencyAttachment
} from './input.svelte.js';
import {
	initialChoices,
	readDeck,
	request,
	toolCalls,
	type Screen,
	type Choices,
	type EventRow,
	type Rank,
	type Filter
} from './study.js';

export class OutageStudy {
	section = $state<'flows' | 'voltages'>('flows');
	busy = $state('');
	error = $state('');
	stopped = $state(false);
	progress = $state.raw<{ done: number; total: number }>();
	batch = $state.raw<{ info: ContingencyInspection; result: ContingencyResult; input: Screen }>();
	selected = $state.raw<EventRow>();
	detail = $state.raw<ContingencyDetail>();
	rebuilt = $state.raw<ContingencyDetail>();
	base = $state.raw<ContingencyOperatingPoint>();
	verification = $derived(this.detail && this.rebuilt && differences(this.detail, this.rebuilt));
	#study?: BrowserContingencyStudy;
	#job?: AbortController;
	#closed = false;
	#again?: () => Promise<void>;

	constructor(
		readonly ctrl: Controller,
		readonly c: SolvableCase,
		readonly revision: string,
		readonly attachment: ContingencyAttachment | null,
		readonly choices: Choices
	) {}

	#active() {
		return (
			!this.#closed &&
			this.ctrl.activeSolvable === this.c &&
			!this.ctrl.app.studyView &&
			!this.ctrl.app.activeMulti &&
			caseRevision(this.c) === this.revision &&
			contingencyAttachment(this.c) === this.attachment
		);
	}

	#check(signal: AbortSignal) {
		signal.throwIfAborted();
		if (!this.#active()) throw new Error('Select the current case to retry.');
	}

	async #task(title: string, run: (signal: AbortSignal) => Promise<void>) {
		if (this.#job || !this.#active()) return;
		const job = new AbortController();
		this.#job = job;
		this.busy = title;
		this.error = '';
		this.stopped = false;
		this.progress = undefined;
		this.#again = () => this.#task(title, run);
		try {
			await run(job.signal);
			this.#again = undefined;
		} catch (e) {
			if (!job.signal.aborted && this.#active())
				this.error = e instanceof Error ? e.message : 'The local study failed.';
		} finally {
			if (this.#job === job) {
				this.#job = undefined;
				this.busy = '';
			}
		}
	}

	stop() {
		if (!this.#job) return;
		this.#job.abort();
		this.#study?.stop();
		this.stopped = true;
		trackUsage('feature.stop');
	}

	get canRetry() {
		return !!this.#again;
	}
	retry() {
		if (this.#again && !this.busy) {
			trackUsage('feature.retry');
			void this.#again();
		}
	}

	#forget() {
		this.selected = undefined;
		this.detail = undefined;
		this.rebuilt = undefined;
		this.base = undefined;
		this.batch = undefined;
		this.#study?.dispose();
		this.#study = undefined;
	}

	dispose() {
		this.#closed = true;
		this.#job?.abort();
		this.#study?.dispose();
		this.#study = undefined;
		this.#again = undefined;
	}

	revise() {
		if (this.busy) return;
		this.#forget();
		this.error = '';
		this.progress = undefined;
		this.stopped = false;
		this.#again = undefined;
	}

	#replaceDeck(deck: ContingencyDeck | null) {
		if (this.attachment?.deck.con || deck?.con) {
			// A named list replaces the automatic sweep and its contingency numbering.
			this.choices.outages = initialChoices().outages;
			this.choices.start = 1;
			this.choices.length = undefined;
		}
		setContingencyDeck(this.c, deck);
	}

	attach(files: File[], dialect: 'psse' | 'tara', includes: File[]) {
		return this.#task('Reading study files', async (signal) => {
			const deck = await readDeck(files, dialect, includes);
			this.#check(signal);
			this.#replaceDeck(deck);
		});
	}

	clearDeck() {
		if (!this.busy && this.#active()) this.#replaceDeck(null);
	}

	run() {
		return this.#task('Screening outages', async (signal) => {
			this.#forget();
			const input = request(this.choices, this.c.id, this.revision, this.attachment);
			const { moduleJson } = await loadContingencyInput(this.ctrl, this.c, signal);
			this.#check(signal);
			const study = await openContingencyStudy(moduleJson, settings(input, this.attachment?.deck), {
				signal
			});
			try {
				this.#check(signal);
				const info = study.inspect();
				if (info.total === 0)
					throw new Error(
						'No contingencies match this selection. Check your outage filters and files.'
					);
				if (input.start >= info.total)
					throw new Error(
						'The study has ' + info.total + ' contingencies. Choose an earlier start.'
					);
				const length = Math.min(
					info.max_length,
					info.total - input.start,
					input.length ?? info.max_length
				);
				this.progress = { done: 0, total: length };
				const result = await study.screen({
					start: input.start,
					length,
					signal,
					onProgress: (done, total) => {
						if (!signal.aborted) this.progress = { done, total };
					}
				});
				this.#check(signal);
				this.#study = study;
				this.batch = { info, result, input };
				trackUsage('feature.contingency');
			} finally {
				if (this.#study !== study) study.dispose();
			}
		});
	}

	inspect(row: EventRow) {
		return this.#task('Solving selected contingency', async (signal) => {
			const study = this.#study;
			if (!study) return;
			this.selected = row;
			this.section = 'flows';
			this.rebuilt = undefined;
			this.detail = undefined;
			const detail = await study.detail(row.target, { signal });
			this.#check(signal);
			const base = this.base ?? (await study.operatingPoint({ signal }));
			this.#check(signal);
			this.base = base;
			this.detail = detail;
		});
	}

	/** Stop inspecting a contingency. The screen and its base case stay. */
	close() {
		if (this.busy) return;
		this.selected = undefined;
		this.detail = undefined;
		this.rebuilt = undefined;
	}

	verify() {
		return this.#task('Rebuilding network', async (signal) => {
			if (!this.#study || !this.selected || !this.detail) return;
			this.rebuilt = undefined;
			const value = await this.#study.detail(this.selected.target, { signal, verify: true });
			this.#check(signal);
			this.rebuilt = value;
		});
	}

	branch(e?: ContingencyEquipment) {
		if (!e || e.source_row == null) return;
		const b = this.c.network?.branches[e.source_row];
		if (
			!b ||
			b.editable === false ||
			b.from !== e.from_bus ||
			b.to !== e.to_bus ||
			(e.uid && b.uid && e.uid !== b.uid)
		)
			return;
		return b.id;
	}

	focus(e: ContingencyEquipment) {
		const id = this.branch(e);
		if (id == null || !this.#active()) return;
		if (this.ctrl.isBackendCase(this.c))
			void this.ctrl.selectBranch(this.c.id, id, { focus: true });
		else void this.ctrl.selectLocalBranch(this.c.id, id, { focus: true });
	}

	bus(id: number) {
		if (!this.#active() || !this.c.network?.buses.some((b) => b.id === id)) return;
		if (this.ctrl.isBackendCase(this.c)) void this.ctrl.selectBus(this.c.id, id);
		else void this.ctrl.selectLocalBus(this.c.id, id);
	}

	save(rank: Rank, filter: Filter, tools = false) {
		if (!this.batch || !this.#active()) return;
		const { info, input, result } = this.batch;
		const data = tools
			? toolCalls(
					input,
					result.coverage.length,
					rank,
					filter,
					this.detail ? this.selected?.target : undefined,
					!!this.rebuilt,
					this.section
				)
			: {
					input,
					info,
					report: result.report,
					coverage: result.coverage,
					selected: this.selected?.target,
					base: this.base,
					detail: this.detail,
					rebuilt: this.rebuilt,
					comparison: this.verification
				};
		try {
			downloadText(
				JSON.stringify(data, null, 2),
				tools ? 'screen-calls.json' : 'contingencies.json',
				'application/json'
			);
			trackUsage('feature.export');
		} catch {
			this.error = 'The export is too large or the browser blocked it. Try a smaller range.';
		}
	}
}
