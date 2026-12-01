<script lang="ts">
	import { LearnMoreButton, MISSING, PanelFrame, getAppState } from '@tellegen/svelte';
	import Attribution from './Attribution.svelte';
	import { COOLING, breakEven } from './datacenter.js';
	import { costPerM3, waterMw, type SitedPlant } from './plants.js';
	import type { Scenario } from './scenario.svelte.js';

	let {
		plants,
		caseId,
		scenario,
		onselect
	}: {
		plants: readonly SitedPlant[];
		/** The local case the plants sit on; results show while it is the active case. */
		caseId: string | null;
		scenario: Scenario;
		onselect: (plant: SitedPlant) => void;
	} = $props();

	const app = getAppState();
	let open = $state(true);

	const active = $derived(caseId !== null && app.activeLocal?.id === caseId);
	const prices = $derived.by(() => {
		const byBus = new Map<number, number>();
		if (active) for (const p of app.activeLocal?.solution?.prices ?? []) byBus.set(p.bus, p.value);
		return byBus;
	});
	const capacity = $derived(plants.reduce((sum, p) => sum + (p.capacity_m3_day ?? 0), 0));
	const plantsMw = $derived(
		plants.reduce((sum, p) => sum + waterMw(p.capacity_m3_day ?? 0, p.kwh_per_m3), 0)
	);
	const threshold = $derived.by(() => {
		const evaporative = scenario.current().find((o) => o.cooling === 'evaporative');
		const dry = scenario.current().find((o) => o.cooling === 'dry');
		if (evaporative?.costPerDay == null || dry?.costPerDay == null) return null;
		return breakEven(
			{ costPerDay: evaporative.costPerDay, publicWaterM3Day: evaporative.publicWaterM3Day },
			{ costPerDay: dry.costPerDay, publicWaterM3Day: dry.publicWaterM3Day }
		);
	});

	const whole = new Intl.NumberFormat('en-US', { maximumFractionDigits: 0 });
	const fixed = (digits: number) =>
		new Intl.NumberFormat('en-US', {
			minimumFractionDigits: digits,
			maximumFractionDigits: digits
		});
	const two = fixed(2);
	const three = fixed(3);
	const show = (value: number | null | undefined, format: Intl.NumberFormat) =>
		value == null || !Number.isFinite(value) ? MISSING : format.format(value);
</script>

<PanelFrame id="water" title="Water" side="right" order={5} width={420} tab bind:open>
	<div class="water">
		<div class="settings-list">
			<h3>Data centers</h3>
			{#each scenario.centers as center (center.id)}
				<div class="setting center" aria-current={center.id === scenario.selectedId || undefined}>
					<button
						type="button"
						class="pick"
						aria-pressed={center.id === scenario.selectedId}
						onclick={() => (scenario.selectedId = center.id)}
					>
						Data center {center.id}
					</button>
					<span class="site">
						<span class="value">Substation {center.bus}</span>
						<button
							type="button"
							class="reset"
							aria-label={`Remove data center ${center.id}`}
							onclick={() => scenario.remove(center.id)}
						>
							Remove
						</button>
					</span>
				</div>
			{:else}
				<div class="setting">
					<span>Placed</span>
					<span class="value">None</span>
				</div>
			{/each}
			{#if scenario.selected}
				<div class="setting">
					<label for="water-it">Computing load</label>
					<span class="with-unit">
						<input
							id="water-it"
							type="number"
							min="0"
							step="10"
							bind:value={scenario.selected.itMw}
						/>
						MW
					</span>
				</div>
			{/if}
		</div>

		<table aria-label="Cooling" data-tour="cooling-choices">
			<thead>
				<tr>
					<th scope="col">Cooling</th>
					<th scope="col">Public water m³/day</th>
					<th scope="col">Power MW</th>
					<th scope="col">Cost $/day</th>
				</tr>
			</thead>
			<tbody>
				{#each COOLING as option (option.id)}
					{@const outcome = scenario.current().find((o) => o.cooling === option.id)}
					<tr
						aria-current={scenario.selected?.cooling === option.id ? 'true' : undefined}
						onclick={() => {
							if (scenario.selected) scenario.selected.cooling = option.id;
						}}
					>
						<th scope="row"><button type="button">{option.label}</button></th>
						<td>{show(outcome?.publicWaterM3Day, whole)}</td>
						<td>{show(outcome ? outcome.siteMw + outcome.plantMw : null, whole)}</td>
						<td>
							{outcome && outcome.costPerDay === null
								? 'Does not solve'
								: show(outcome?.costPerDay, whole)}
						</td>
					</tr>
				{/each}
			</tbody>
		</table>
		<div class="settings-list">
			<div class="setting">
				<span>Air cooling pays above</span>
				<span class="value">{show(threshold, two)} $/m³</span>
			</div>
			<LearnMoreButton />

			<h3>Water plants</h3>
			<div class="setting">
				<span>Water capacity</span>
				<span class="value">{show(capacity || null, whole)} m³/day</span>
			</div>
			<div class="setting">
				<span>Electricity for water</span>
				<span class="value">{show(capacity ? plantsMw : null, whole)} MW</span>
			</div>
		</div>

		<table aria-label="Water plants">
			<thead>
				<tr>
					<th scope="col">Plant</th>
					<th scope="col">m³/day</th>
					<th scope="col">$/MWh</th>
					<th scope="col">$/m³</th>
				</tr>
			</thead>
			<tbody>
				{#each plants as plant (plant.id)}
					{@const price = plant.bus === null ? undefined : prices.get(plant.bus)}
					<tr
						aria-current={active && plant.bus !== null && app.selectedBus === plant.bus
							? 'true'
							: undefined}
						onclick={() => onselect(plant)}
					>
						<th scope="row"><button type="button">{plant.name}</button></th>
						<td>{show(plant.capacity_m3_day, whole)}</td>
						<td>{show(price, two)}</td>
						<td>{show(price == null ? null : costPerM3(price, plant.kwh_per_m3), three)}</td>
					</tr>
				{/each}
			</tbody>
		</table>

		<div class="settings-list">
			<details>
				<summary>Assumptions</summary>
				<div class="setting">
					<label for="water-kwh">Own desalination per m³</label>
					<span class="with-unit">
						<input
							id="water-kwh"
							type="number"
							min="0"
							step="0.1"
							bind:value={scenario.assumptions.kwhPerM3}
						/>
						kWh
					</span>
				</div>
				<div class="setting">
					<label for="water-wue">Cooling water per site kWh</label>
					<span class="with-unit">
						<input
							id="water-wue"
							type="number"
							min="0"
							step="0.1"
							bind:value={scenario.assumptions.litresPerKwh}
						/>
						L
					</span>
				</div>
				<div class="setting">
					<label for="water-pue-e">Evaporative power ratio</label>
					<input
						id="water-pue-e"
						type="number"
						min="1"
						step="0.05"
						bind:value={scenario.assumptions.pueEvaporative}
					/>
				</div>
				<div class="setting">
					<label for="water-pue-d">Dry power ratio</label>
					<input
						id="water-pue-d"
						type="number"
						min="1"
						step="0.05"
						bind:value={scenario.assumptions.pueDry}
					/>
				</div>
			</details>
		</div>
		<Attribution />
	</div>
</PanelFrame>

<style>
	.water {
		padding: 12px 16px 16px;
		font-size: var(--fs-body);
	}
	.site {
		display: flex;
		align-items: center;
		gap: var(--space-sm);
	}
	.center[aria-current='true'] {
		padding-left: var(--space-sm);
		box-shadow: inset 2px 0 0 var(--accent);
	}
	.pick {
		padding: 0;
		border: 0;
		background: none;
		color: inherit;
		font: inherit;
		text-align: left;
		cursor: pointer;
	}
	.center[aria-current='true'] .pick {
		font-weight: 600;
	}
	/* The panel's reset button, without the gap above it, so it fits its row. */
	.center .reset {
		margin-top: 0;
	}
	table {
		width: 100%;
		margin: var(--space-lg) 0 var(--space-2xs);
		border-collapse: collapse;
		font-variant-numeric: tabular-nums;
	}
	thead th {
		padding: 0 0 var(--space-2xs) var(--space-sm);
		font-size: var(--fs-label);
		font-weight: 600;
		color: var(--text-secondary);
		text-align: right;
	}
	thead th:first-child {
		text-align: left;
	}
	tbody tr {
		border-top: 1px solid var(--line);
		cursor: pointer;
	}
	tbody tr:last-child {
		border-bottom: 1px solid var(--line);
	}
	tbody tr:hover {
		background: var(--surface-hover);
	}
	tbody tr[aria-current='true'] {
		background: var(--accent-soft);
		box-shadow: inset 2px 0 0 var(--accent);
	}
	tbody th,
	td {
		height: 34px;
		padding: 0 0 0 var(--space-sm);
	}
	thead th:first-child,
	tbody th {
		padding-left: 0;
	}
	tbody tr[aria-current='true'] th {
		padding-left: var(--space-sm);
	}
	tbody th {
		text-align: left;
		font-weight: 500;
	}
	td {
		text-align: right;
		color: var(--text-secondary);
		white-space: nowrap;
	}
	td:last-child {
		color: var(--text-primary);
		font-weight: 600;
	}
	tbody button {
		padding: 0;
		border: 0;
		background: none;
		color: inherit;
		font: inherit;
		font-family: var(--font-condensed);
		text-align: left;
		cursor: pointer;
	}
	button:focus-visible {
		outline: 2px solid var(--focus-ring);
		outline-offset: 2px;
	}
	@media (pointer: coarse) {
		tbody th,
		td {
			height: 44px;
		}
	}
</style>
