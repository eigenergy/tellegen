<script lang="ts">
	import {
		units,
		type DrawingPresentation,
		type DrawingResults
	} from '../diagram/drawing-presentation.js';
	import DrawingBusFields from './DrawingBusFields.svelte';
	let {
		settings,
		available,
		groups,
		onchange
	}: {
		settings: DrawingPresentation;
		available: DrawingResults['available'];
		groups: string[];
		onchange: (settings: DrawingPresentation) => void;
	} = $props();

	const unitFields = Object.keys(units) as (keyof typeof units)[];
	const titles = {
		voltage: 'Voltage',
		angle: 'Angle',
		price: 'Price',
		active: 'Active power',
		reactive: 'Reactive power',
		loading: 'Loading'
	};
</script>

<details>
	<summary>Labels, colours and filters</summary>
	<div class="row">
		<DrawingBusFields
			heading="Default bus labels"
			fields={settings.busFields ?? []}
			{available}
			onchange={(busFields) => onchange({ ...settings, busFields })}
		/>
		<label>
			<input
				type="checkbox"
				checked={settings.showReactive ?? false}
				disabled={!available.reactive && !settings.showReactive}
				onchange={(e) => onchange({ ...settings, showReactive: e.currentTarget.checked })}
			/>
			Show reactive power
		</label>
		<label>
			<input
				type="checkbox"
				checked={settings.showLoading ?? false}
				disabled={!available.loading && !settings.showLoading}
				onchange={(e) => onchange({ ...settings, showLoading: e.currentTarget.checked })}
			/>
			Show loading
		</label>
	</div>
	<div class="row">
		{#each unitFields as key (key)}
			<label>
				{titles[key]} unit
				<select
					value={settings[key] ?? units[key][0]}
					disabled={!available[key]}
					onchange={(e) => onchange({ ...settings, [key]: e.currentTarget.value })}
				>
					{#each units[key] as unit (unit)}<option value={unit}>{unit}</option>{/each}
				</select>
			</label>
		{/each}
	</div>
	<div class="row">
		<label>
			Colour by
			<select
				value={settings.colourBy ?? 'manual'}
				onchange={(e) =>
					onchange({
						...settings,
						colourBy: e.currentTarget.value as DrawingPresentation['colourBy']
					})}
			>
				<option value="manual">Object colours</option>
				<option value="service">Switch and connection state</option>
				<option value="limits" disabled={!available.loading && !available.voltage}>
					Operating limits
				</option>
			</select>
		</label>
		<label>
			Line colour <input
				type="color"
				value={settings.lineColour ?? '#273746'}
				onchange={(e) => onchange({ ...settings, lineColour: e.currentTarget.value })}
			/>
		</label>
		<label>
			Show connections
			<select
				value={settings.connections ?? 'all'}
				onchange={(e) =>
					onchange({
						...settings,
						connections: e.currentTarget.value as DrawingPresentation['connections']
					})}
			>
				<option value="all">All</option>
				<option value="connected">Connected only</option>
				<option value="overloaded" disabled={!available.loading}>Overloaded only</option>
			</select>
		</label>
		{#if groups.length || settings.group}
			<label>
				Show group
				<select
					value={settings.group ?? ''}
					onchange={(e) => onchange({ ...settings, group: e.currentTarget.value })}
				>
					<option value="">All groups</option>
					{#each groups as group (group)}<option value={group}>{group}</option>{/each}
					{#if settings.group && !groups.includes(settings.group)}<option value={settings.group}>
							{settings.group} (missing)
						</option>{/if}
				</select>
			</label>
		{/if}
		<button onclick={() => onchange({})}>Reset label and colour settings</button>
	</div>
	{#if settings.colourBy === 'service'}<p>Open switches and disconnected wires are red.</p>
	{:else if settings.colourBy === 'limits'}<p>
			Blue marks low voltage. Red marks high voltage or a line at or above its stated rating. Amber
			marks at least 90% loading below the rating.
		</p>{/if}
	{#if settings.connections === 'overloaded' && !available.loading}<p>
			No stated ratings are available for this solve. Choose All to show connections.
		</p>{/if}
</details>

<style>
	details {
		margin-top: 8px;
		font-size: 14px;
	}
	summary {
		cursor: pointer;
		font-weight: 600;
		width: fit-content;
		padding: 4px 0;
	}
	.row {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: 8px 16px;
		margin-top: 8px;
	}
	label {
		display: inline-flex;
		align-items: center;
		flex-wrap: wrap;
		gap: 4px;
		max-width: 100%;
	}
	button,
	select {
		font: inherit;
		padding: 4px;
		max-width: 100%;
	}
	@media (max-width: 700px) {
		button,
		select,
		summary,
		label {
			min-height: 44px;
		}
		summary {
			line-height: 44px;
		}
	}
</style>
