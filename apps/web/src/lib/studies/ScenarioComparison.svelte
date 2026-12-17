<script module lang="ts">
	import type { SolvableCase } from '@tellegen/svelte';
	import type { Plan } from './comparison-plan.js';

	// Keep user input in this tab only. Reopening a file creates a new case
	// object even if the file name and equipment IDs are identical.
	const drafts = new WeakMap<SolvableCase, { revision: string; plan: Plan }>();
	type Notice = { text: string; when?: 'can_apply' | 'can_undo' };
	type Selection = { editing: boolean; selected: string[]; title: string };
	const selections = new WeakMap<
		SolvableCase,
		{ revision: string; jobId: string; selection: Selection }
	>();
</script>

<script lang="ts">
	import { trackUsage } from '#lib/analytics/client.js';
	import { tick, untrack } from 'svelte';
	import { createSubscriber } from 'svelte/reactivity';
	import { FORMULATIONS } from '@tellegen/engine';
	import {
		PanelFrame,
		LoadServiceDiagnosis,
		errorText,
		getController,
		getPanelLayout,
		getUiConfig
	} from '@tellegen/svelte';
	import { caseRevision, type ComparisonSpec, type ComparisonRow } from '@tellegen/svelte/webmcp';
	import type { StudyWorkspace } from './workspace.svelte.js';
	import { configuredComparisons } from './comparisons.js';
	import {
		changeText,
		loadingStatus,
		format,
		priorities,
		resultStatus,
		rankingValue,
		readout
	} from './comparison-format.js';
	import { initialPlan } from './comparison-plan.js';
	import ComparisonForm from './ComparisonForm.svelte';
	import ComparisonTable from './ComparisonTable.svelte';
	import Metrics from './ScenarioMetrics.svelte';
	import ScenarioFailure from './ScenarioFailure.svelte';

	let { workspace }: { workspace: StudyWorkspace } = $props();
	const ctrl = getController();
	const panels = getPanelLayout();
	const ui = getUiConfig();
	const service = configuredComparisons(ctrl);
	const observe = createSubscriber((update) => service.subscribe(update));
	const current = $derived.by(() => {
		observe();
		return service.current;
	});
	const active = $derived(ctrl.app.activeMulti || ctrl.app.studyView ? null : ctrl.activeSolvable);
	// Recheck identity on activation or a new job. While inspecting a run, keep
	// the stale notice and disabled Apply visible if the live inputs change.
	const job = $derived.by(() => {
		const id = current;
		if (!active || !id) return null;
		return untrack(() => service.belongsToActiveCase(id) || service.belongsToActiveCase(id, true))
			? id
			: null;
	});
	function selectionFor(source: SolvableCase | null, jobId: string | null) {
		const revision = source && untrack(() => caseRevision(source));
		const cached = source && selections.get(source);
		if (cached && cached.jobId === jobId && cached.revision === revision) return cached.selection;
		const selection = $state<Selection>({ editing: false, selected: [], title: 'Site comparison' });
		if (source && jobId && revision) selections.set(source, { jobId, revision, selection });
		return selection;
	}
	function viewFor(source: SolvableCase | null, jobId: string | null) {
		const view = $state({
			jobId,
			offset: 0,
			selection: selectionFor(source, jobId),
			first: null as ComparisonRow | null,
			second: null as ComparisonRow | null,
			notice: null as Notice | null,
			undoPlan: null as Plan | null,
			error: ''
		});
		return view;
	}
	const view = $derived(viewFor(active, job));
	const selection = $derived(view.selection);
	const size = 10;
	const page = $derived.by(() => {
		observe();
		return view.jobId ? service.page(view.jobId, view.offset, size) : null;
	});
	const description = $derived(page ? service.description(page.id) : null);
	function planFor(source: SolvableCase | null) {
		const revision = source ? caseRevision(source) : '';
		const cached = source && drafts.get(source);
		if (cached?.revision === revision) return cached.plan;
		const plan = $state(initialPlan(source?.id ?? '', source?.formulation ?? ''));
		if (source) drafts.set(source, { revision, plan });
		return plan;
	}
	let plan = $derived(planFor(ctrl.activeSolvable));
	const results = $derived(!!page && !selection.editing);
	const running = $derived(page?.status === 'running');
	const calculation = (id: string) => FORMULATIONS.find((f) => f.id === id)?.label ?? id;

	let working = $state(false);
	let heading = $state<HTMLHeadingElement>();

	async function focusStart() {
		await tick();
		heading?.focus({ preventScroll: true });
		heading?.scrollIntoView({ block: 'start' });
	}
	function switchView(editing: boolean) {
		selection.editing = editing;
		view.error = '';
		view.notice = null;
		void focusStart();
	}

	// Offer an example only while the simple picker is untouched. Switching
	// panels must never overwrite a draft, an agent run or an undo opportunity.
	const emptyPicker = $derived(
		!working &&
			!page &&
			!plan.lastRun &&
			!plan.grouped &&
			plan.kind === 'bus' &&
			!plan.priority &&
			!plan.useLimit &&
			plan.scope === 'pick' &&
			!plan.ids.length &&
			plan.delta === 10
	);
	export function siteSuggestion(names: string[], delta: number) {
		const source = active;
		if (!source?.network || source.solving || !emptyPicker) return;
		const sites = service.sites('bus');
		const ids: string[] = [];
		for (const name of names) {
			const matching = sites.filter((site) => site.name === name);
			if (matching.length !== 1) return;
			ids.push(matching[0].id);
		}
		return () => {
			if (active !== source || !emptyPicker || source.solving) return;
			plan.delta = delta;
			plan.priority = 'max_loading';
			plan.ids = ids;
			panels.show('comparisons');
			switchView(true);
		};
	}
	function fail(cause: unknown) {
		view.error = errorText(cause);
	}
	async function act(action: () => Promise<unknown>, notice: Notice | null = null) {
		const original = view;
		working = true;
		view.error = '';
		view.notice = null;
		try {
			await action();
			if (original !== view) return;
			view.notice = notice;
			if (notice) await focusStart();
		} catch (cause) {
			if (original === view) fail(cause);
		} finally {
			working = false;
		}
	}
	function start(spec: ComparisonSpec) {
		trackUsage('feature.analysis');
		void act(async () => {
			const submitted = plan;
			submitted.lastRun = await service.start(spec);
			await focusStart();
		});
	}

	async function apply(id: string, row: string) {
		const original = view;
		const pending = plan;
		await service.apply(id, row);
		if (view === original && pending.lastRun === id) original.undoPlan = pending;
	}
	async function undo(id: string) {
		const source = active;
		const prior = view.undoPlan;
		await service.undo(id);
		// A successful undo accepts a new result (and revision) for the original inputs.
		// Restore the matching draft only after the service confirms that exact baseline.
		if (source && source === active && prior?.lastRun === id && service.belongsToActiveCase(id)) {
			drafts.set(source, { revision: caseRevision(source), plan: prior });
			plan = prior;
			view.undoPlan = null;
		}
	}
	async function inspectPeak() {
		const peak = ctrl.peakRatedLine;
		if (!active || !peak || !page?.can_undo) return;
		// The line's reading is in the card beside it on the map, or in the
		// Network panel where the layout has no card.
		if (!panels.selectionOnMap) panels.show('network');
		if (ctrl.isBackendCase(active)) ctrl.selectBranch(active.id, peak.branch.id, { focus: true });
		else ctrl.selectLocalBranch(active.id, peak.branch.id, { focus: true });
		// Continue keyboard navigation at the line reading without moving the
		// drawer away from the selection.
		await tick();
		ui.element
			?.querySelector<HTMLElement>('[data-selection-title]')
			?.focus({ preventScroll: true });
	}
	function paginate(offset: number) {
		view.first ??= page?.rows[0] ?? null;
		view.second = null;
		view.offset = offset;
		void focusStart();
	}
	function exportNetwork() {
		trackUsage('feature.export');
		if (!active) return;
		const current = active;
		void act(() => ctrl.writeCaseFile(current, 'pio-module'));
	}
</script>

<PanelFrame
	id="comparisons"
	title="Compare scenarios"
	tabLabel="Compare"
	side="left"
	order={18}
	width={410}
	activeWidth={680}
	picking={!active?.network || results
		? undefined
		: plan.grouped
			? 'both'
			: plan.scope === 'pick'
				? plan.kind
				: undefined}
>
	<div class="comparison">
		{#if results && page && description}
			<header>
				<div>
					<h3 tabindex="-1" bind:this={heading}>Comparison results</h3>
					<p class="muted">{description.name}, {calculation(page.formulation)}</p>
				</div>
				{#if running}
					<button
						onclick={() => {
							trackUsage('feature.stop');
							service.cancel(page.id);
						}}
					>
						Cancel comparison
					</button>
				{:else if active?.network}
					<button onclick={() => switchView(true)}>
						{page.id === plan.lastRun ? 'Edit comparison' : 'New comparison'}
					</button>
				{/if}
			</header>
			<div class="summary">
				<p role="status">
					{page.completed} of {page.total} evaluated, {page.successful} solved, {page.qualified}
					{page.qualified === 1 ? 'qualifies' : 'qualify'}
				</p>
				{#if page.status === 'cancelled'}<strong>Cancelled</strong>{/if}
				{#if running}<progress
						aria-label="Scenarios evaluated"
						value={page.completed}
						max={page.total || 1}
					></progress>{/if}
				{#if page.infeasible || page.failed || (page.unfinished && !running)}
					<p class="warning">
						{page.infeasible} infeasible, {page.failed} failed, {page.unfinished}
						unfinished
					</p>
				{/if}
			</div>
			{#if page.error}<p role="alert">{page.error}</p>{/if}
			{#if page.failure}<ScenarioFailure failure={page.failure} code={page.failure.code} />{/if}
			{#if page.missing_coordinates}<p>{page.missing_coordinates} sites lacked coordinates.</p>{/if}
			{#if page.status === 'complete' && !page.total}<p>
					No editable sites matched the selection.
				</p>{/if}
			{#if page.can_undo}
				<div class="actions">
					{#if ctrl.peakRatedLine}<button disabled={working} onclick={inspectPeak}>
							Inspect peak line
						</button>{/if}
					<button
						disabled={working}
						onclick={() =>
							void act(() => undo(page.id), {
								text: 'Restored the previous live case.',
								when: 'can_apply'
							})}
					>
						Undo applied scenario
					</button>
				</div>
			{:else if !page.can_apply && !active?.solving}
				<p class="warning">
					The live case changed after this comparison. Run a new comparison to apply changes.
				</p>
			{/if}
		{:else if active?.network}
			<header>
				<div>
					<h3 tabindex="-1" bind:this={heading}>
						{plan.grouped
							? 'Which changes work best together?'
							: plan.kind === 'bus'
								? 'Where should demand change?'
								: 'Which line rating should change?'}
					</h3>
					<p class="muted">
						Live baseline: {active.network.name}, {calculation(
							active.formulation
						)}{#if Object.keys(active.deltas).length || Object.keys(active.ratings).length},
							includes edits{/if}
					</p>
				</div>
				{#if page}<button onclick={() => switchView(false)}>Back to results</button>{/if}
			</header>
			{#if page?.can_undo}<p class="warning">
					The new baseline includes the applied changes. Go back to undo them before starting a new
					run.
				</p>{/if}
			<ComparisonForm
				{service}
				{active}
				bind:plan
				disabled={working || running || active.solving}
				run={start}
				onerror={fail}
			/>
		{:else}
			<p>Open a live transmission case to compare scenarios.</p>
			{#if ctrl.app.studyView}<button onclick={() => workspace.closeView()}>
					Return to live case
				</button>{/if}
		{/if}
		{#if view.error}<p role="alert" tabindex="-1" {@attach (node) => node.focus()}>
				{view.error}
			</p>{/if}
		{#if view.error || (results && (page?.error || page?.failed || page?.infeasible || page?.rows.some((row) => row.ineligible_reason === 'unserved_demand')))}
			<button onclick={() => workspace.downloadDiagnostics()}>Download diagnostics</button>
		{/if}
		{#if view.notice && (!view.notice.when || page?.[view.notice.when])}<p role="status">
				{view.notice.text}
			</p>{/if}
		{#if results && page && description}
			<section aria-label="Comparison results">
				{#if page.baseline || page.rows.length}
					<p>
						Ranked by {priorities[description.rankBy].toLowerCase()}. Qualifying trials first.
						{#if description.priceRatio !== undefined}
							LMP standard deviation limit {format(description.priceRatio * 100)}% of baseline.
						{/if}
					</p>
					<ComparisonTable
						{page}
						{service}
						rank={description.rankBy}
						bind:first={view.first}
						bind:second={view.second}
					/>
				{/if}
				{#if page.baseline}
					<details>
						<summary>Baseline details</summary>
						<p>Case {page.case_id}. Scores use full precision. Ties are sorted by scenario ID.</p>
						<Metrics metrics={page.baseline} units={page.units} />
					</details>
				{/if}
				{#if page.rows.length}
					<header>
						<h4>Ranked scenarios</h4>
						<span class="muted">Check rows to save</span>
					</header>
					{#each page.rows as row, index (row.id)}
						{@const name = service.description(page.id, row.id).siteName}
						<article>
							<div class="entry">
								<span class="rank">{row.eligible ? view.offset + index + 1 : '—'}</span>
								<label class="inline">
									<input
										type="checkbox"
										checked={selection.selected.includes(row.id)}
										onchange={(event) => {
											if (event.currentTarget.checked) selection.selected.push(row.id);
											else selection.selected = selection.selected.filter((id) => id !== row.id);
										}}
									/>
									<strong>{row.id}</strong>
									{#if name && name !== row.id}<span class="muted">{name}</span>{/if}
								</label>
								{#if row.metrics}<span class="value">
										{rankingValue(row, page, description.rankBy)}
									</span>{/if}
								{#if row.metrics?.max_loading != null && description.rankBy !== 'max_loading'}
									<span class="value">{readout(row.metrics.max_loading * 100)}% peak loading</span>
								{/if}
								<span class={{ warning: !row.eligible }}>{resultStatus(row)}</span>
								{#if loadingStatus(row.metrics?.max_loading) === 'over'}<span class="warning">
										Over rating
									</span>{/if}
								{#if row.metrics?.solver_termination === 'AlmostSolved'}<span class="warning">
										Reduced accuracy
									</span>{/if}
								{#if row.metrics}
									<button
										disabled={working || running || !page.can_apply}
										onclick={() =>
											void act(() => apply(page.id, row.id), {
												text: 'Applied ' + row.id + ' to the live case.',
												when: 'can_undo'
											})}
									>
										Apply {row.id}
									</button>
								{/if}
							</div>
							{#if row.metrics}
								<details>
									<summary>Details</summary>
									<p>{changeText(service, page.id, row.id, page.formulation)}</p>
									<Metrics metrics={row.metrics} units={page.units} {row} />
								</details>
							{:else}
								<p>{row.code ?? row.status}{row.error ? ': ' + row.error : ''}</p>
								{#if row.failure}<ScenarioFailure failure={row.failure} />{/if}
							{/if}
							{#if row.can_diagnose}{#key page.id}
									<LoadServiceDiagnosis
										run={(signal) => service.diagnose(page.id, row.id, signal)}
									/>
								{/key}{/if}
						</article>
					{/each}
					{#if view.offset > 0 || view.offset + size < page.completed}
						<div class="actions">
							<button
								disabled={!view.offset}
								onclick={() => paginate(Math.max(0, view.offset - size))}
							>
								Previous results
							</button>
							<button
								disabled={view.offset + size >= page.completed}
								onclick={() => paginate(view.offset + size)}
							>
								Next results
							</button>
						</div>
					{/if}
					<label>
						Analysis name<input required bind:value={selection.title} maxlength="200" />
					</label>
					<div class="actions">
						<button
							disabled={working || !selection.selected.length || !selection.title.trim()}
							onclick={() =>
								void act(
									() =>
										workspace.saveComparison(selection.title.trim(), page.id, selection.selected),
									{ text: 'Saved in Saved analyses.' }
								)}
						>
							Save analysis
						</button>
						<button
							disabled={working || active?.id !== page.case_id || active.solving}
							onclick={exportNetwork}
						>
							Export network
						</button>
					</div>
					<p class="muted">
						{selection.selected.length} selected. Export downloads the live case with any applied changes.
					</p>
				{/if}
			</section>
		{/if}
	</div>
</PanelFrame>

<style>
	.comparison {
		container-type: inline-size;
		padding: 14px 18px;
		font: 13px/1.4 var(--font-display);
		overflow-wrap: anywhere;
		color: var(--ink);
	}
	.comparison,
	section {
		display: grid;
		gap: var(--space-sm);
		grid-template-columns: minmax(0, 1fr);
	}
	header,
	.actions,
	.entry,
	.summary,
	.inline {
		display: flex;
		align-items: center;
		flex-wrap: wrap;
		gap: 8px;
	}
	header,
	.summary {
		justify-content: space-between;
	}
	h3,
	h4,
	p {
		margin: 0;
	}
	h3 {
		font-size: 17px;
		scroll-margin-top: 14px;
	}
	h3:focus {
		outline: none;
	}
	h4 {
		font-size: 15px;
		margin-top: 6px;
	}
	.muted,
	.rank {
		color: var(--text-secondary);
	}
	.warning {
		color: var(--text-warning);
	}
	[role='alert'] {
		color: var(--text-danger);
	}
	label {
		display: grid;
		gap: 4px;
	}
	input,
	button {
		font: inherit;
		color: var(--ink);
	}
	input:not([type='checkbox']),
	button {
		border: 1px solid var(--line);
		border-radius: var(--radius-control);
		padding: 6px 9px;
		background: var(--raised);
		min-width: 0;
	}
	input[type='checkbox'] {
		margin: 0;
		accent-color: var(--accent-fill);
	}
	button {
		justify-self: start;
		cursor: pointer;
		max-width: 100%;
	}
	button:enabled:hover {
		border-color: var(--accent);
		color: var(--accent);
	}
	button:disabled {
		opacity: 0.5;
		cursor: default;
	}
	summary {
		cursor: pointer;
		color: var(--accent);
	}
	article {
		border-top: 1px solid var(--line);
		padding-top: 7px;
		display: grid;
		gap: 4px;
		grid-template-columns: minmax(0, 1fr);
	}
	.inline {
		margin-right: auto;
	}
	.value {
		font-variant-numeric: tabular-nums;
	}
	.entry button {
		padding: 4px 8px;
	}
	.summary {
		font-weight: 600;
	}
	@container (min-width: 540px) {
		article:has(> details:not([open])) {
			grid-template-columns: minmax(0, 1fr) auto;
			align-items: center;
			column-gap: var(--space-sm);
		}
	}
	@container (max-width:395px) {
		h3 {
			font-size: 15px;
		}
		header {
			gap: 6px;
		}
	}
</style>
