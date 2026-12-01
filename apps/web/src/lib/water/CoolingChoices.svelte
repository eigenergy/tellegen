<script lang="ts">
	import CoolingFlow from './CoolingFlow.svelte';
	import { COOLING, type Cooling } from './datacenter.js';
	import { money, whole } from './numbers.js';
	import type { Outcome } from './scenario.svelte.js';

	let {
		outcomes,
		value = $bindable(),
		name = 'cooling'
	}: {
		/** Every choice for the selected data center, in `COOLING` order. */
		outcomes: readonly Outcome[];
		value: Cooling;
		/** The radio group's name, unique on the page. */
		name?: string;
	} = $props();

	/** Electricity to make the cooling water: at the public plants or the site's own unit. */
	const waterMw = (o: Outcome) => o.plantMw + (o.siteMw - o.facilityMw);
	const maxMw = $derived(Math.max(0, ...outcomes.map((o) => o.siteMw + o.plantMw)));
	const maxM3 = $derived(Math.max(0, ...outcomes.map((o) => o.waterM3Day)));
</script>

<fieldset class="choices" data-tour="cooling-choices">
	<legend>Cooling</legend>
	{#each COOLING as option (option.id)}
		{@const o = outcomes.find((x) => x.cooling === option.id)}
		{@const cost = o?.costPerDay ?? null}
		{@const shown = cost ?? (o?.unserved ? null : (o?.previous ?? null))}
		{@const water = o ? o.waterM3Day : 0}
		<label class="tile" class:checked={value === option.id}>
			<input type="radio" {name} value={option.id} bind:group={value} />
			<span class="art">
				{#if o}
					<CoolingFlow
						cooling={option.id}
						siteMw={o.facilityMw}
						waterMw={waterMw(o)}
						waterM3Day={water}
						{maxMw}
						maxM3Day={maxM3}
					/>
				{/if}
			</span>
			<span class="name">{option.label}</span>
			<span class="figures">
				<span class="cost" class:pending={cost === null}>
					{#if o?.unserved}
						Not served
					{:else if shown !== null}
						{money(shown, true)}<small>/day</small>
					{:else}
						<span class="placeholder" aria-label="Solving"></span>
					{/if}
				</span>
				<span class="water">
					{water > 0 ? `${whole(water)} m³` : 'No water'}
				</span>
			</span>
		</label>
	{/each}
</fieldset>

<style>
	/* Two by two: each tile has its diagram on the left, its name and figures beside it. */
	.choices {
		display: grid;
		grid-template-columns: repeat(2, minmax(0, 1fr));
		gap: var(--space-sm);
		margin: 0;
		padding: 0;
		border: 0;
		min-width: 0;
	}
	legend {
		/* Named for assistive technology; the tiles speak for themselves on screen. */
		position: absolute;
		width: 1px;
		height: 1px;
		overflow: hidden;
		clip-path: inset(50%);
		white-space: nowrap;
	}
	.tile {
		position: relative;
		display: grid;
		grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);
		grid-template-rows: auto 1fr;
		grid-template-areas: 'art name' 'art figures';
		gap: 2px var(--space-sm);
		align-items: start;
		min-width: 0;
		min-height: 44px;
		padding: var(--space-sm) var(--space-sm) var(--space-sm);
		border: 1px solid var(--line);
		border-radius: 8px;
		background: var(--surface-control);
		cursor: pointer;
		transition:
			border-color var(--dur-fast) var(--ease-out),
			box-shadow var(--dur-fast) var(--ease-out),
			background-color var(--dur-fast) var(--ease-out);
	}
	.tile:hover {
		border-color: var(--border-strong);
	}
	.tile.checked {
		border-color: var(--accent);
		background: var(--accent-soft);
		box-shadow: inset 0 0 0 1px var(--accent);
	}
	/* A tick in the corner, so the choice does not rest on colour alone. */
	.tile.checked::after {
		content: '';
		position: absolute;
		top: 6px;
		right: 6px;
		width: 16px;
		height: 16px;
		border-radius: 50%;
		background:
			url("data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 16 16'%3E%3Cpath d='M4.5 8.2l2.3 2.3 4.7-4.9' fill='none' stroke='white' stroke-width='2' stroke-linecap='round' stroke-linejoin='round'/%3E%3C/svg%3E")
				center / 16px no-repeat,
			var(--accent);
	}
	:global([data-theme='dark']) .tile.checked::after {
		background:
			url("data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 16 16'%3E%3Cpath d='M4.5 8.2l2.3 2.3 4.7-4.9' fill='none' stroke='%2311161d' stroke-width='2' stroke-linecap='round' stroke-linejoin='round'/%3E%3C/svg%3E")
				center / 16px no-repeat,
			var(--accent);
	}
	input {
		position: absolute;
		inset: 0;
		margin: 0;
		opacity: 0;
		cursor: pointer;
	}
	.tile:has(input:focus-visible) {
		outline: 2px solid var(--focus-ring);
		outline-offset: 2px;
	}
	.art {
		grid-area: art;
		align-self: center;
		display: block;
		aspect-ratio: 220 / 160;
	}
	.name {
		grid-area: name;
		padding-right: 20px;
		font-weight: 600;
		line-height: var(--lh-tight);
		color: var(--text-primary);
	}
	.figures {
		grid-area: figures;
		display: flex;
		flex-direction: column;
		gap: 1px;
		font-size: var(--fs-label);
		line-height: var(--lh-snug);
		color: var(--text-secondary);
	}
	.cost {
		color: var(--text-primary);
		font-weight: 500;
		transition: opacity var(--dur-med) var(--ease-out);
	}
	.cost small {
		font-size: inherit;
		font-weight: 400;
		color: var(--text-secondary);
	}
	.cost.pending {
		opacity: 0.55;
	}
	.placeholder {
		display: inline-block;
		width: 4.5em;
		height: 0.9em;
		border-radius: 3px;
		background: var(--surface-hover);
		vertical-align: -0.1em;
	}
</style>
