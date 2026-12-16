<script lang="ts">
	import { trackUsage } from '#lib/analytics/client.js';
	import { createSubscriber } from 'svelte/reactivity';
	import { PanelFrame, LoadServiceDiagnosis, errorText, getController } from '@tellegen/svelte';
	import { type ComparisonSpec } from '@tellegen/svelte/webmcp';
	import type { StudyWorkspace } from './workspace.svelte.js';
	import { configuredComparisons } from './comparisons.js';
	import Metrics from './ScenarioMetrics.svelte';
	import ScenarioFailure from './ScenarioFailure.svelte';

	let { workspace }: { workspace: StudyWorkspace } = $props();
	const ctrl = getController();
	const service = configuredComparisons(ctrl);
	const observe = createSubscriber((update) => service.subscribe(update));
	const job = $derived.by(() => {
		observe();
		return service.current;
	});
	function viewFor(jobId: string | null) {
		const view = $state({ jobId, offset: 0, selected: [] as string[] });
		return view;
	}
	const view = $derived(viewFor(job));
	const size = 10;
	const page = $derived.by(() => {
		observe();
		return view.jobId ? service.page(view.jobId, view.offset, size) : null;
	});
	const active = $derived(ctrl.app.activeMulti || ctrl.app.studyView ? null : ctrl.activeSolvable);
	let mode = $state<'sweep' | 'scenarios'>('sweep');
	let kind = $state<'bus' | 'branch'>('bus');
	const ratingsAvailable = $derived(active?.formulation !== 'acpf');
	let scope = $state<'ids' | 'area' | 'region' | 'polygon' | 'all'>('ids');
	let ids = $state('');
	let region = $state('bay-area');
	let area = $state<number>();
	let polygon = $state('');
	let delta = $state(100);
	const hasCost = $derived(
		active?.formulation !== 'acpf' && active?.solution?.objective_kind !== 'feasibility'
	);
	let rankBy = $derived<NonNullable<ComparisonSpec['rank_by']>>(
		hasCost ? 'generation_cost' : active?.formulation === 'dcopf' ? 'max_loading' : 'min_voltage'
	);
	let useLimit = $state(false);
	let limit = $state(10);
	let message = $state('');
	let error = $state('');
	let working = $state(false);
	let analysisTitle = $state('Site comparison');
	type Edit = { key: number; kind: 'bus' | 'branch'; target: string; delta: number };
	type Draft = { key: number; name: string; edits: Edit[] };
	let key = 0;
	const makeEdit = (): Edit => ({ key: ++key, kind: 'bus', target: '', delta: 100 });
	const makeDraft = (name: string): Draft => ({ key: ++key, name, edits: [makeEdit()] });
	let drafts = $state([makeDraft('Site A'), makeDraft('Site B')]);

	async function start() {
		trackUsage('feature.analysis');
		working = true;
		try {
			const spec: ComparisonSpec = { rank_by: rankBy };
			if (hasCost && useLimit) spec.max_lmp_stddev_ratio = 1 + limit / 100;
			if (
				!ratingsAvailable &&
				(mode === 'sweep'
					? kind === 'branch'
					: drafts.some((d) => d.edits.some((e) => e.kind === 'branch')))
			)
				throw new Error('Choose bus demand changes for AC power flow.');
			if (mode === 'sweep') {
				const sweep: NonNullable<ComparisonSpec['sweep']> = { kind, delta_mw: delta };
				if (scope === 'ids')
					sweep.ids = ids
						.trim()
						.split(/[,\s]+/)
						.filter(Boolean);
				if (scope === 'area') sweep.area = area;
				if (scope === 'region') sweep.region = region;
				if (scope === 'polygon')
					sweep.polygon = polygon
						.trim()
						.split(/\n+/)
						.map((line) => {
							const coordinates = line
								.trim()
								.split(/[,\s]+/)
								.map(Number);
							if (coordinates.length !== 2 || !coordinates.every(Number.isFinite))
								throw new Error('Enter one longitude and latitude per line.');
							return coordinates;
						});
				spec.sweep = sweep;
			} else {
				spec.scenarios = drafts.map((draft) => ({
					id: draft.name.trim(),
					demand: draft.edits
						.filter((edit) => edit.kind === 'bus')
						.map((edit) => ({ bus_id: edit.target.trim(), delta_mw: edit.delta })),
					ratings: draft.edits
						.filter((edit) => edit.kind === 'branch')
						.map((edit) => ({ branch_id: edit.target.trim(), delta_mw: edit.delta }))
				}));
			}
			await service.start(spec);
			message = '';
			error = '';
		} catch (cause) {
			error = errorText(cause);
		} finally {
			working = false;
		}
	}
	async function act(action: () => Promise<unknown>, success = '') {
		working = true;
		error = '';
		message = '';
		try {
			await action();
			message = success;
		} catch (cause) {
			error = errorText(cause);
		} finally {
			working = false;
		}
	}
	function exportNetwork() {
		trackUsage('feature.export');
		if (!active) return;
		const current = active;
		void act(() => ctrl.writeCaseFile(current, 'pio-module'));
	}
</script>

<PanelFrame id="comparisons" title="Compare scenarios" side="left" order={18} width={410}>
	<div class="comparison">
		{#if !active?.network}
			<p>Open a live transmission case to compare scenarios.</p>
			{#if ctrl.app.studyView}<button onclick={() => workspace.closeView()}>
					Return to live case
				</button>{/if}
		{:else}
			<p class="case">{active.network.name} · {active.formulation.toUpperCase()}</p>
			<form
				onsubmit={(event) => {
					event.preventDefault();
					start();
				}}
			>
				<fieldset disabled={working || page?.status === 'running' || active.solving}>
					<legend class="sr-only">Scenarios to compare</legend>
					<label>
						Comparison
						<select bind:value={mode}>
							<option value="sweep">Same change at several sites</option>
							<option value="scenarios">Independent groups of changes</option>
						</select>
					</label>
					{#if mode === 'sweep'}
						<div class="pair">
							<label>
								Change<select bind:value={kind}>
									<option value="bus">Bus demand</option><option
										value="branch"
										disabled={!ratingsAvailable}
									>
										Line rating
									</option>
								</select>
							</label>
							<label>
								Change ({kind === 'branch' && active.formulation !== 'dcopf' ? 'MVA' : 'MW'})
								<input type="number" step="any" required bind:value={delta} />
							</label>
						</div>
						<label>
							Sites<select bind:value={scope}>
								<option value="ids">Equipment IDs</option><option value="area">
									Electrical area
								</option>
								{#if service.regions(active.id).length}<option value="region">
										Named region
									</option>{/if}
								<option value="polygon">Geographic polygon</option>
								<option value="all">Whole network</option>
							</select>
						</label>
						{#if scope === 'ids'}
							<label>
								{kind === 'bus' ? 'Bus' : 'Line'} IDs, separated by commas
								<input required bind:value={ids} />
							</label>
						{:else if scope === 'region'}
							<label>
								Named region<select required bind:value={region}>
									{#each service.regions(active.id) as name (name)}<option value={name}>
											{name === 'bay-area' ? 'Nine-county Bay Area' : name}
										</option>{/each}
								</select>
							</label>
						{:else if scope === 'area'}
							<label>Area number<input type="number" step="1" required bind:value={area} /></label>
						{:else if scope === 'polygon'}
							<label>
								Longitude and latitude, one pair per line<textarea
									rows="3"
									required
									bind:value={polygon}></textarea>
							</label>
						{/if}
					{:else}
						{#each drafts as draft (draft.key)}
							<fieldset class="draft">
								<legend>{draft.name || 'Scenario'}</legend>
								<label>Scenario name<input required bind:value={draft.name} /></label>
								{#each draft.edits as edit (edit.key)}
									<div class="edit">
										<label>
											Equipment<select bind:value={edit.kind}>
												<option value="bus">Bus demand</option><option
													value="branch"
													disabled={!ratingsAvailable}
												>
													Line rating
												</option>
											</select>
										</label>
										<label>ID<input required bind:value={edit.target} /></label>
										<label>
											Change ({edit.kind === 'branch' && active.formulation !== 'dcopf'
												? 'MVA'
												: 'MW'})
											<input type="number" step="any" required bind:value={edit.delta} />
										</label>
									</div>
									{#if draft.edits.length > 1}<button
											type="button"
											onclick={() =>
												(draft.edits = draft.edits.filter((item) => item.key !== edit.key))}
										>
											Remove change
										</button>{/if}
								{/each}
								<div class="actions">
									<button type="button" onclick={() => draft.edits.push(makeEdit())}>
										Add change
									</button>
									{#if drafts.length > 1}<button
											type="button"
											onclick={() => (drafts = drafts.filter((item) => item.key !== draft.key))}
										>
											Remove scenario
										</button>{/if}
								</div>
							</fieldset>
						{/each}
						<button
							type="button"
							onclick={() => drafts.push(makeDraft(`Site ${drafts.length + 1}`))}
						>
							Add scenario
						</button>
					{/if}
					<label>
						Rank by<select bind:value={rankBy}>
							{#if hasCost}<option value="generation_cost">Lowest generation cost</option>{/if}
							<option value="max_loading">Lowest maximum line loading</option>
							{#if active.formulation !== 'dcopf'}<option value="min_voltage">
									Highest minimum voltage
								</option>{/if}
						</select>
					</label>
					{#if hasCost}<label class="inline">
							<input type="checkbox" bind:checked={useLimit} />Limit network-wide price dispersion
						</label>
					{/if}{#if hasCost && useLimit}
						<label>
							Maximum increase in LMP standard deviation (%)
							<input type="number" min="-100" step="any" required bind:value={limit} />
						</label>
					{/if}
					<button class="primary" type="submit">Run comparison</button>
				</fieldset>
			</form>
		{/if}
		{#if error}<p role="alert">{error}</p>{/if}
		{#if error || page?.error || page?.failed || page?.infeasible || page?.rows.some((row) => row.ineligible_reason === 'unserved_demand')}
			<button onclick={() => workspace.downloadDiagnostics()}>Download diagnostics</button>
		{/if}
		{#if message}<p role="status">{message}</p>{/if}
		{#if page}
			<section aria-label="Comparison results">
				<h3>Results</h3>
				<p class="case">{page.case_id} · {page.formulation.toUpperCase()}</p>
				<p role="status">{page.completed} of {page.total} evaluated · {page.qualified} qualify</p>
				{#if page.status === 'running'}
					<progress aria-label="Scenarios evaluated" value={page.completed} max={page.total || 1}
					></progress>
					<button
						onclick={() => {
							trackUsage('feature.stop');
							service.cancel(page.id);
						}}
					>
						Cancel comparison
					</button>
				{/if}
				{#if page.error}<p role="alert">{page.error}</p>{/if}
				{#if page.failure}<ScenarioFailure failure={page.failure} code={page.failure.code} />{/if}
				<p class="muted">
					{page.successful} solved · {page.infeasible} infeasible · {page.failed} failed · {page.unfinished}
					unfinished
				</p>
				{#if page.missing_coordinates}<p>
						{page.missing_coordinates} sites lacked coordinates.
					</p>{/if}
				{#if page.baseline}
					<details class="baseline">
						<summary>Baseline results</summary><Metrics
							metrics={page.baseline}
							units={page.units}
						/>
					</details>
				{/if}
				{#each page.rows as row (row.id)}
					<article>
						<label class="inline">
							<input
								type="checkbox"
								checked={view.selected.includes(row.id)}
								onchange={(event) => {
									if (event.currentTarget.checked) view.selected.push(row.id);
									else view.selected = view.selected.filter((id) => id !== row.id);
								}}
							/>
							<strong>{row.id}</strong>
						</label>
						{#if row.metrics}
							<Metrics metrics={row.metrics} units={page.units} {row} />
							<button
								disabled={working || !page.can_apply}
								onclick={() =>
									void act(
										() => service.apply(page.id, row.id),
										`Applied ${row.id} to the live case.`
									)}
							>
								Apply {row.id}
							</button>
						{:else}
							<p>{row.code ?? row.status}{row.error ? ` · ${row.error}` : ''}</p>
							{#if row.failure}<ScenarioFailure failure={row.failure} />{/if}
						{/if}
						{#if row.can_diagnose}{#key page.id}
								<LoadServiceDiagnosis run={(signal) => service.diagnose(page.id, row.id, signal)} />
							{/key}{/if}
					</article>
				{/each}
				{#if view.offset > 0 || view.offset + size < page.completed}<div class="actions">
						<button
							disabled={!view.offset}
							onclick={() => (view.offset = Math.max(0, view.offset - size))}
						>
							Previous results
						</button>
						<button
							disabled={view.offset + size >= page.completed}
							onclick={() => (view.offset += size)}
						>
							Next results
						</button>
					</div>{/if}
				{#if page.can_undo}<button
						disabled={working}
						onclick={() =>
							void act(() => service.undo(page.id), 'Restored the previous live case.')}
					>
						Undo applied scenario
					</button>{/if}
				{#if page.rows.length}
					<label>Analysis name<input required bind:value={analysisTitle} maxlength="200" /></label>
					<div class="actions">
						<button
							disabled={working || !view.selected.length || !analysisTitle.trim()}
							onclick={() =>
								void act(
									() => workspace.saveComparison(analysisTitle.trim(), page.id, view.selected),
									'Saved in Saved analyses.'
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
						Save keeps the checked scenarios and their results. Export downloads the live electrical
						case, including any applied changes.
					</p>
				{/if}
			</section>
		{/if}
	</div>
</PanelFrame>

<style>
	.comparison {
		padding: 14px 18px;
		font: 13px/1.45 var(--font-display);
	}
	fieldset {
		border: 0;
		min-width: 0;
		padding: 0;
		margin: 0;
	}
	fieldset,
	form,
	section,
	.draft {
		display: grid;
		gap: 8px;
	}
	label {
		display: grid;
		gap: 3px;
	}
	select,
	input,
	textarea,
	button {
		font: inherit;
		color: var(--ink);
		border: 1px solid var(--line);
		border-radius: var(--radius-control);
		padding: 5px 7px;
		background: var(--paper);
		min-width: 0;
	}
	button {
		background: var(--surface-control);
		cursor: pointer;
		justify-self: start;
	}
	button:disabled {
		opacity: 0.5;
		cursor: default;
	}
	.primary {
		background: var(--ink);
		color: var(--paper);
	}
	.actions,
	.inline {
		display: flex;
		align-items: center;
		flex-wrap: wrap;
		gap: 6px;
	}
	.pair,
	.edit {
		display: grid;
		grid-template-columns: 1fr 1fr;
		gap: 8px;
	}
	.edit {
		grid-template-columns: minmax(90px, 1.4fr) 1fr 1fr;
	}
	h3,
	p {
		margin: 0;
	}
	.case,
	.comparison > section {
		margin: 0 0 12px;
	}
	.comparison > section {
		margin-top: 16px;
	}
	.muted,
	.baseline,
	.case {
		color: var(--text-secondary);
	}
	.baseline,
	article,
	.draft {
		border-top: 1px solid var(--line);
		padding-top: 8px;
	}
	article {
		display: grid;
		gap: 3px;
	}
	[role='alert'] {
		margin-top: 6px;
		color: var(--text-danger);
	}
</style>
