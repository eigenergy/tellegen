<script lang="ts">
	import { getController, getPanelLayout, type SolvableCase } from '@tellegen/svelte';
	import type { ComparisonSpec } from '@tellegen/svelte/webmcp';
	import ComparisonSites from './ComparisonSites.svelte';
	import {
		priorities,
		siteName,
		unit,
		type Kind,
		type RankBy,
		type Service
	} from './comparison-format.js';
	import { comparisonRequest, newAlternative, newEdit, type Plan } from './comparison-plan.js';

	let {
		service,
		active,
		plan = $bindable(),
		disabled,
		run,
		onerror
	}: {
		service: Service;
		active: SolvableCase;
		plan: Plan;
		disabled: boolean;
		run: (request: ComparisonSpec) => void;
		onerror: (error: unknown) => void;
	} = $props();
	const ctrl = getController();
	const layout = getPanelLayout();
	const prices = $derived(
		plan.formulation !== 'acpf' && active.solution?.objective_kind !== 'feasibility'
	);
	const buses = $derived(service.sites('bus'));
	const lines = $derived(service.sites('branch'));
	const sites = (kind: Kind) => (kind === 'bus' ? buses : lines);
	const regions = $derived(service.regions(plan.caseId));
	const ranking = $derived(
		(Object.keys(priorities) as RankBy[]).filter(
			(key) =>
				(key !== 'generation_cost' || prices) &&
				(key !== 'min_voltage' || plan.formulation !== 'dcopf')
		)
	);
	const rank = $derived(
		plan.priority && ranking.includes(plan.priority)
			? plan.priority
			: prices
				? 'generation_cost'
				: plan.formulation === 'dcopf'
					? 'max_loading'
					: 'min_voltage'
	);
	const missing = $derived(
		plan.grouped
			? plan.alternatives.some((a) => a.edits.some((e) => !e.manual && !e.ids.length))
			: plan.scope === 'pick' && !plan.ids.length
	);
	function submit(event: SubmitEvent) {
		event.preventDefault();
		try {
			run(comparisonRequest(plan, rank, prices));
		} catch (error) {
			onerror(error);
		}
	}
</script>

{#snippet equipment()}
	<option value="bus">Bus demand</option>
	{#if plan.formulation !== 'acpf'}<option value="branch">Line rating</option>{/if}
{/snippet}
{#snippet scope()}
	<label>
		Sites
		<select bind:value={plan.scope}>
			<option value="pick">Choose sites</option>
			<option value="area">Electrical area</option>
			{#if regions.length}<option value="region">Named region</option>{/if}
			<option value="polygon">Geographic polygon</option>
			<option value="all">Whole network</option>
			<option value="ids">Paste IDs</option>
		</select>
	</label>
{/snippet}

<form onsubmit={submit}>
	<fieldset {disabled}>
		<legend class="sr-only">Proposed changes</legend>
		<div class="modes">
			<button type="button" aria-pressed={!plan.grouped} onclick={() => (plan.grouped = false)}>
				Compare sites
			</button>
			<button type="button" aria-pressed={plan.grouped} onclick={() => (plan.grouped = true)}>
				Build scenarios
			</button>
		</div>
		{#if !plan.grouped}
			<p>Pick sites on the network or in the list. Each site gets a separate trial.</p>
			<div class="pair">
				<label>
					Equipment
					<select
						bind:value={plan.kind}
						onchange={() => {
							plan.ids = [];
							plan.manual = '';
						}}
					>
						{@render equipment()}
					</select>
				</label>
				<label>
					Change ({unit(plan.kind, plan.formulation)})
					<input type="number" step="any" required bind:value={plan.delta} />
				</label>
			</div>
			{#if plan.scope === 'pick'}
				{#key plan.kind}
					<ComparisonSites
						sites={sites(plan.kind)}
						kind={plan.kind}
						delta={plan.delta}
						unit={unit(plan.kind, plan.formulation)}
						bind:chosen={plan.ids}
					>
						{@render scope()}
					</ComparisonSites>
				{/key}
			{:else}
				{@render scope()}
				{#if plan.scope === 'ids'}
					<label>
						{plan.kind === 'bus' ? 'Bus' : 'Line'} IDs, separated by commas
						<input required bind:value={plan.manual} />
					</label>
				{:else if plan.scope === 'region'}
					<label>
						Named region
						<select required bind:value={plan.region}>
							{#each regions as name (name)}<option value={name}>
									{name === 'bay-area' ? 'Nine-county Bay Area' : name}
								</option>{/each}
						</select>
					</label>
				{:else if plan.scope === 'area'}
					<label>Area number<input type="number" step="1" required bind:value={plan.area} /></label>
				{:else if plan.scope === 'polygon'}
					<label>
						Longitude and latitude, one pair per line<textarea
							rows="3"
							required
							bind:value={plan.polygon}></textarea>
					</label>
				{:else}
					<p>
						Run one trial for each of the {sites(plan.kind).length} editable {plan.kind === 'bus'
							? 'buses'
							: 'lines'}.
					</p>
				{/if}
			{/if}
		{:else}
			<p>
				Preview each change from the baseline. Changes in the same scenario are applied together.
			</p>
			{#each plan.alternatives as draft (draft.key)}
				<fieldset class="draft">
					<legend class="sr-only">{draft.name || 'Scenario'}</legend>
					<label>Scenario name<input required bind:value={draft.name} /></label>
					{#each draft.edits as edit (edit.key)}
						<div class="pair">
							<label>
								Equipment
								<select
									bind:value={edit.kind}
									onchange={() => {
										edit.ids = [];
										edit.target = '';
									}}
								>
									{@render equipment()}
								</select>
							</label>
							<label>
								Change ({unit(edit.kind, plan.formulation)})
								<input type="number" step="any" required bind:value={edit.delta} />
							</label>
						</div>
						{#key edit.kind}
							{@const choice = sites(edit.kind).find((site) => site.id === edit.ids[0])}
							<details class="equipment">
								<summary>
									{edit.manual
										? edit.target || 'Enter ID'
										: choice
											? siteName(edit.kind, choice)
											: edit.kind === 'bus'
												? 'Choose a bus'
												: 'Choose a line'}
								</summary>
								{#if edit.manual}
									<label>Equipment ID<input required bind:value={edit.target} /></label>
								{:else}
									<ComparisonSites
										sites={sites(edit.kind)}
										kind={edit.kind}
										delta={edit.delta}
										unit={unit(edit.kind, plan.formulation)}
										bind:chosen={edit.ids}
										single
									/>
								{/if}
								<button type="button" onclick={() => (edit.manual = !edit.manual)}>
									{edit.manual ? 'Choose from list' : 'Enter ID'}
								</button>
							</details>
						{/key}
						{#if draft.edits.length > 1}
							<button
								type="button"
								onclick={() => (draft.edits = draft.edits.filter((e) => e.key !== edit.key))}
							>
								Remove change
							</button>
						{/if}
					{/each}
					<div class="actions">
						<button type="button" onclick={() => draft.edits.push(newEdit())}>Add change</button>
						{#if plan.alternatives.length > 1}
							<button
								type="button"
								onclick={() =>
									(plan.alternatives = plan.alternatives.filter((item) => item.key !== draft.key))}
							>
								Remove scenario
							</button>
						{/if}
					</div>
				</fieldset>
			{/each}
			<button
				type="button"
				onclick={() =>
					plan.alternatives.push(newAlternative('Plan ' + (plan.alternatives.length + 1)))}
			>
				Add scenario
			</button>
		{/if}
		<details>
			<summary>
				Ranking and settings <span>
					{priorities[rank]}{prices && plan.useLimit ? ', LMP dispersion limit' : ''}
				</span>
			</summary>
			<label>
				Rank by<select
					value={rank}
					onchange={(event) => (plan.priority = event.currentTarget.value as RankBy)}
				>
					{#each ranking as priority (priority)}
						<option value={priority}>{priorities[priority]}</option>
					{/each}
				</select>
			</label>
			{#if prices}
				<label class="inline">
					<input type="checkbox" bind:checked={plan.useLimit} />Limit network-wide price dispersion
				</label>
				{#if plan.useLimit}
					<label>
						Maximum increase in LMP standard deviation (%)
						<input type="number" min="-100" step="any" required bind:value={plan.limit} />
					</label>
				{/if}
			{/if}
			<p>The baseline and all trials use the live case’s calculation settings.</p>
			<button
				type="button"
				onclick={() => {
					if (!layout.show('settings')) ctrl.app.settingsOpen = true;
				}}
			>
				Solver settings
			</button>
		</details>
		<button type="submit" class="primary" disabled={missing}>Run comparison</button>
	</fieldset>
</form>

<style>
	fieldset {
		border: 0;
		padding: 0;
		margin: 0;
		display: grid;
		gap: 12px;
		min-width: 0;
	}
	.draft {
		border-top: 1px solid var(--line);
		padding-top: 10px;
		gap: 8px;
	}
	.actions,
	.inline {
		display: flex;
		gap: 8px;
		flex-wrap: wrap;
		align-items: center;
	}
	p {
		color: var(--text-secondary);
		margin: 0;
	}
	.pair,
	.modes {
		display: grid;
		grid-template-columns: repeat(2, minmax(0, 1fr));
		gap: 8px;
	}
	.modes {
		gap: 3px;
		padding: 3px;
		border-radius: var(--radius-control);
		background: var(--bg);
	}
	label {
		display: grid;
		gap: 4px;
		min-width: 0;
	}
	select,
	input,
	textarea,
	button {
		min-width: 0;
		font: inherit;
		color: var(--ink);
	}
	select {
		min-height: 33px;
	}
	input:not([type='checkbox']),
	textarea,
	button {
		background: var(--raised);
		border: 1px solid var(--line);
		border-radius: var(--radius-control);
		padding: 6px 8px;
	}
	button {
		cursor: pointer;
		justify-self: start;
	}
	button:disabled {
		cursor: default;
		opacity: 0.6;
	}
	button:enabled:hover {
		border-color: var(--accent);
	}
	.modes button {
		justify-self: stretch;
		border: 1px solid transparent;
		color: var(--text-secondary);
		background: transparent;
		font-weight: 600;
	}
	.modes [aria-pressed='true'] {
		background: var(--raised);
		color: var(--accent);
		border-color: var(--line);
	}
	.primary {
		background: var(--accent-fill);
		color: var(--on-accent);
		font-weight: 600;
		padding: 8px 14px;
	}
	.primary:hover:enabled {
		filter: brightness(1.08);
	}
	details {
		border-top: 1px solid var(--line);
		padding-top: 9px;
	}
	summary {
		cursor: pointer;
		font-weight: 600;
	}
	summary span {
		display: inline;
		margin-left: 8px;
		color: var(--text-secondary);
		font-weight: 400;
	}
	details > :not(summary) {
		margin-top: 9px;
	}
	.equipment {
		border: none;
		padding: 0;
	}
	.equipment summary {
		color: var(--accent);
	}
	@container (max-width:395px) {
		summary span {
			display: block;
			margin-left: 14px;
		}
		.primary {
			justify-self: stretch;
		}
	}
</style>
