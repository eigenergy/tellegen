<script lang="ts">
	import { MISSING, PanelFrame, getAppState } from '@tellegen/svelte';
	import { costPerM3, waterMw, type SitedPlant } from './plants.js';

	let {
		plants,
		caseId,
		kwhPerM3 = $bindable(),
		onselect
	}: {
		plants: readonly SitedPlant[];
		/** The local case the plants sit on; prices show while it is the active case. */
		caseId: string | null;
		kwhPerM3: number;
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

<PanelFrame id="water" title="Water" side="right" order={5} width={400} bind:open>
	<div class="water">
		<div class="settings-list">
			<div class="setting">
				<span>Water capacity</span>
				<span class="value">{show(capacity || null, whole)} m³/day</span>
			</div>
			<div class="setting">
				<span>Electricity for water</span>
				<span class="value">{show(capacity ? waterMw(capacity, kwhPerM3) : null, whole)} MW</span>
			</div>
			<div class="setting">
				<label for="water-kwh">Electricity per m³</label>
				<span class="with-unit">
					<input id="water-kwh" type="number" min="0" max="30" step="0.1" bind:value={kwhPerM3} />
					kWh
				</span>
			</div>
		</div>

		<table>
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
					{@const price = prices.get(plant.bus)}
					<tr
						aria-current={active && app.selectedBus === plant.bus ? 'true' : undefined}
						onclick={() => onselect(plant)}
					>
						<th scope="row"><button type="button">{plant.name}</button></th>
						<td>{show(plant.capacity_m3_day, whole)}</td>
						<td>{show(price, two)}</td>
						<td>{show(price == null ? null : costPerM3(price, kwhPerM3), three)}</td>
					</tr>
				{/each}
			</tbody>
		</table>
	</div>
</PanelFrame>

<style>
	.water {
		padding: 12px 16px 16px;
		font-size: var(--fs-body);
	}
	table {
		width: 100%;
		margin-top: var(--space-lg);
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
	button {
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
