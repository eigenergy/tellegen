<script lang="ts">
	import { onMount } from 'svelte';
	import type { PowerWaterResult } from '@tellegen/engine/power-water';
	import { loadNetwork, regions } from '#lib/studies/majlis.js';
	import GridMap from './GridMap.svelte';
	import HourlyChart from './HourlyChart.svelte';
	import ImpactComparison from './ImpactComparison.svelte';
	import WaterSchematic from './WaterSchematic.svelte';
	import { amount, timeLabel } from './format';
	import { signed } from './cartography';

	let {
		regionId,
		siteId,
		optionLabel,
		result,
		hour,
		onHour,
		onSite
	}: {
		regionId: keyof typeof regions;
		siteId: string;
		optionLabel: string;
		result: PowerWaterResult;
		hour: number;
		onHour: (h: number) => void;
		onSite: (id: string) => void;
	} = $props();
	const region = $derived(regions[regionId]);
	const site = $derived(region.sites.find((s) => s.id === siteId) ?? region.sites[0]);
	const selected = $derived(result.hours[hour]);
	const requestedCooling = $derived(selected.dedicatedM3 + selected.scenario.requestedCoolingM3);
	const coolingSplit = $derived([
		{ label: 'Municipal supply', key: 'municipal', volume: selected.scenario.deliveredCoolingM3 },
		{ label: region.sourceLabel, key: 'dedicated', volume: selected.dedicatedM3 },
		...(selected.conditional
			? [
					{
						label: 'Unmet cooling',
						key: 'unmet',
						volume: Math.max(
							0,
							selected.scenario.requestedCoolingM3 - selected.scenario.deliveredCoolingM3
						)
					}
				]
			: [])
	]);
	let network = $state.raw<Awaited<ReturnType<typeof loadNetwork>> | null>(null);
	let mapError = $state('');
	let map = $state<GridMap>();
	let clickedBus = $state<number | null>(null);
	let priceView = $state<'change' | 'prices'>('change');
	onMount(() => {
		const controller = new AbortController();
		loadNetwork(regionId, controller.signal)
			.then((n) => {
				if (!controller.signal.aborted) network = n;
			})
			.catch((e) => {
				if (!controller.signal.aborted) mapError = e instanceof Error ? e.message : String(e);
			});
		return () => controller.abort();
	});
	const priceSeries = $derived(
		priceView === 'change'
			? [
					{
						name: 'Change in site LMP',
						color: 'var(--power)',
						values: result.hours.map((h) => (h.lmp === null ? null : h.lmp - h.baselineLmp))
					},
					{
						name: 'Zero change',
						color: 'var(--reference)',
						dashed: true,
						values: result.hours.map(() => 0)
					}
				]
			: [
					{ name: 'With facility', color: 'var(--power)', values: result.hours.map((h) => h.lmp) },
					{
						name: 'Without facility',
						color: 'var(--reference)',
						dashed: true,
						values: result.hours.map((h) => h.baselineLmp)
					}
				]
	);
	const waterSeries = $derived([
		{
			name: 'Delivered',
			color: 'var(--water)',
			values: result.hours.map(
				(h) => h.scenario.municipalDeliveredM3 + h.scenario.deliveredCoolingM3
			)
		},
		{
			name: 'Requested',
			color: '#263e49',
			dashed: true,
			values: result.hours.map(
				(h) => h.scenario.municipalRequestedM3 + h.scenario.requestedCoolingM3
			)
		},
		{
			name: 'Without facility',
			color: 'var(--reference)',
			dashed: true,
			values: result.hours.map((h) => h.baseline.municipalRequestedM3)
		}
	]);
	const pumpTotal = (records: Record<string, number>) =>
		Object.values(records).reduce((t, v) => t + v, 0);
	const rows = $derived.by(() => {
		const s = selected.scenario,
			b = selected.baseline;
		return [
			{
				label: 'Facility electricity',
				unit: 'MW',
				a: 0,
				b: result.facilityMw,
				test: 'facility-mw'
			},
			{
				label: 'Municipal cooling requested',
				unit: 'm³',
				a: b.requestedCoolingM3,
				b: s.requestedCoolingM3,
				test: 'cooling-request'
			},
			{
				label: 'Municipal cooling delivered',
				unit: 'm³',
				a: b.deliveredCoolingM3,
				b: s.deliveredCoolingM3,
				test: 'cooling-delivered'
			},
			{
				label: region.sourceLabel + ' delivered',
				unit: 'm³',
				a: 0,
				b: selected.dedicatedM3,
				test: 'dedicated-delivered'
			},
			{
				label: 'Existing customer shortfall',
				unit: 'm³',
				a: Math.max(0, b.municipalRequestedM3 - b.municipalDeliveredM3),
				b: Math.max(0, s.municipalRequestedM3 - s.municipalDeliveredM3),
				test: 'municipal-shortfall'
			},
			{
				label: 'Municipal pumping',
				unit: 'kWh',
				a: pumpTotal(b.pumpKwh),
				b: pumpTotal(s.pumpKwh),
				test: 'pump-kwh'
			},
			{
				label: 'Dedicated supply electricity',
				unit: 'kWh',
				a: 0,
				b: selected.supplyKwh,
				test: 'supply-energy'
			},
			{
				label: 'Tank at hour start',
				unit: 'm',
				a: b.tankStartM,
				b: s.tankStartM,
				test: 'hour-tank-start'
			},
			{ label: 'Tank at hour end', unit: 'm', a: b.tankEndM, b: s.tankEndM, test: 'hour-tank-end' }
		];
	});
</script>

<div class="network-detail">
	<div class="hourbar">
		<div>
			<span>{region.dayLabel}</span><strong>{timeLabel(hour)}–{timeLabel(hour + 1)}</strong>
		</div>
		<div class="scrubber">
			<button
				type="button"
				aria-label="Previous hour"
				disabled={hour === 0}
				onclick={() => onHour(hour - 1)}>‹</button
			><label
				><span class="sr">Selected hour</span><input
					data-testid="hour-slider"
					id="hour"
					type="range"
					min="0"
					max="23"
					step="1"
					value={hour}
					aria-valuetext={timeLabel(hour)}
					oninput={(e) => onHour(Number(e.currentTarget.value))}
				/></label
			><button
				type="button"
				aria-label="Next hour"
				disabled={hour === 23}
				onclick={() => onHour(hour + 1)}>›</button
			>
		</div>
		<span class="bg-demand"
			>{amount(selected.backgroundDemandMw / 1000, 2)} GW background demand</span
		>
	</div>
	<div class="impact-grid">
		<ImpactComparison
			title="Site LMP"
			unit="$/MWh"
			before={selected.baselineLmp}
			after={selected.lmp}
			kind="power"
			testId="site-lmp"
		/>
		<ImpactComparison
			title="Municipal water requested"
			unit="m³/h"
			before={selected.baseline.municipalRequestedM3}
			after={selected.scenario.municipalRequestedM3 + selected.scenario.requestedCoolingM3}
			kind="water"
		/>
		<ImpactComparison
			title="Site pressure"
			unit="m"
			before={selected.baseline.minimumPressureM[site.junction]}
			after={selected.scenario.minimumPressureM[site.junction]}
			kind="water"
			testId="site-pressure"
		/>
	</div>
	<section
		class="source-split"
		data-testid="hourly-water-split"
		aria-label="Hourly cooling water sources"
	>
		<header>
			<h3>Cooling water at {timeLabel(hour)}</h3>
			<span>{amount(requestedCooling, 2)} m³ requested</span>
		</header>
		{#if requestedCooling > 0}
			<div class="split-bar" aria-hidden="true">
				{#each coolingSplit as source (source.key)}<i
						class={source.key}
						style:width={(100 * source.volume) / requestedCooling + '%'}
					></i>{/each}
			</div>
		{/if}
		<div class="split-key">
			{#each coolingSplit as source (source.key)}<span
					><i aria-hidden="true" class={source.key}></i>{source.label}
					<b>{amount(source.volume, 2)} m³</b></span
				>{/each}
		</div>
	</section>
	{#if selected.lmp === null || selected.conditional}
		<p class="warn">
			{selected.lmp === null
				? 'Grid dispatch infeasible at ' + timeLabel(hour) + '. No site or bus price is available.'
				: 'The full-load LMP is conditional on meeting the cooling-water shortfall.'}
		</p>
	{/if}
	<div class="maps">
		{#if mapError}<div class="warn map-error" role="alert">
				<strong>{region.gridLabel} map unavailable</strong>
				<p>{mapError}</p>
				{#if regionId === 'texas'}<p>
						From the repository root, run <code>scripts/stage-data.sh &lt;datasets-dir&gt;</code> with
						the Texas7k MATPOWER and coordinate files, then restart the local Tellegen server and reload
						this page.
					</p>{/if}
			</div>{:else}
			<GridMap
				bind:this={map}
				{network}
				{regionId}
				gridLabel={region.gridLabel}
				contextFile={region.contextFile}
				sites={region.sites}
				{siteId}
				onSite={(id) => {
					clickedBus = null;
					onSite(id);
				}}
				pumpBuses={region.pumpBuses}
				selectedBus={clickedBus}
				onBus={(id) => (clickedBus = id)}
				prices={selected.prices}
				baseline={selected.baselinePrices}
				busIds={result.busIds}
				{hour}
			/>
		{/if}
		<WaterSchematic
			pressure={selected.scenario.minimumPressureM}
			basePressure={selected.baseline.minimumPressureM}
			selected={site.junction}
			siteName={site.name}
			siteBus={site.bus}
			sites={region.sites}
			{hour}
			pumpBuses={region.pumpBuses}
			pumpKwh={selected.scenario.pumpKwh}
			basePumpKwh={selected.baseline.pumpKwh}
			onPump={(id) => map?.inspectBus(id)}
		/>
	</div>
	<div class="charts">
		<section>
			<div class="chart-head">
				<h3>Site electricity price <small>$/MWh</small></h3>
				<div class="switch">
					<button
						type="button"
						aria-pressed={priceView === 'change'}
						onclick={() => (priceView = 'change')}>Change</button
					><button
						type="button"
						aria-pressed={priceView === 'prices'}
						onclick={() => (priceView = 'prices')}>Absolute LMP</button
					>
				</div>
			</div>
			<HourlyChart
				series={priceSeries}
				{hour}
				label={'Hourly site LMP for ' + optionLabel}
				precision={priceView === 'change' ? 3 : 2}
			/>
		</section>
		<section>
			<h3>Municipal water <small>m³/h</small></h3>
			<HourlyChart
				series={waterSeries}
				{hour}
				label="Hourly municipal water requested versus delivered"
				precision={0}
			/>
		</section>
	</div>
	<details>
		<summary>Hourly power, water and storage values</summary>
		<div class="table-scroll">
			<table>
				<thead
					><tr
						><th>At {timeLabel(hour)}</th><th>Baseline</th><th>With facility</th><th>Change</th></tr
					></thead
				><tbody
					>{#each rows as row (row.test)}<tr
							><th scope="row">{row.label} <small>{row.unit}</small></th><td>{amount(row.a, 2)}</td
							><td data-testid={row.test}>{amount(row.b, 2)}</td><td>{signed(row.b - row.a)}</td
							></tr
						>{/each}</tbody
				>
			</table>
		</div>
		<p>
			Municipal production electricity changes by <b
				>{signed(selected.municipalProductionDeltaKwh)} kWh</b
			> at this hour. Site and network prices assume the same background demand and generator costs in
			both runs.
		</p>
	</details>
</div>

<style>
	.network-detail {
		display: grid;
		gap: 12px;
		--gridline: #d6dfd9;
		--selected-hour: #e8eee5;
		--cursor: #7b8d85;
		--water: #167565;
		--reference: #637674;
		--power: #a24c2d;
		--muted: #51645f;
	}
	.hourbar,
	.scrubber,
	.chart-head,
	.switch {
		display: flex;
		align-items: center;
		gap: 8px;
	}
	.hourbar {
		padding: 10px 16px;
		border: 1px solid var(--edge);
		background: #f0f4f1;
		border-radius: 7px;
		gap: 20px;
	}
	.hourbar > div:first-child {
		display: grid;
		color: #23433c;
	}
	.hourbar span {
		font-size: 12px;
		color: #50655c;
	}
	.hourbar strong {
		font-size: 18px;
	}
	.scrubber {
		flex: 1;
	}
	.scrubber label {
		flex: 1;
	}
	.scrubber input {
		width: 100%;
		accent-color: #125b50;
	}
	.scrubber button {
		font: 600 23px/1 var(--font-sans);
		border: 1px solid #aabfb4;
		background: #fff;
		color: #2a4e43;
		width: 31px;
		height: 32px;
		border-radius: 5px;
		cursor: pointer;
	}
	.scrubber button:disabled {
		opacity: 0.4;
	}
	.impact-grid {
		display: grid;
		grid-template-columns: repeat(3, minmax(0, 1fr));
		gap: 9px;
	}
	.maps {
		display: grid;
		grid-template-columns: minmax(0, 1.4fr) minmax(0, 0.85fr);
		gap: 12px;
	}
	.charts {
		display: grid;
		grid-template-columns: repeat(2, minmax(0, 1fr));
		gap: 12px;
	}
	.charts section,
	details {
		min-width: 0;
		border: 1px solid var(--edge);
		border-radius: 8px;
		background: #fff;
		padding: 15px;
	}
	.chart-head {
		justify-content: space-between;
	}
	.charts h3 {
		font-size: 17px;
		font-weight: 600;
		margin: 0;
	}
	.charts h3 small,
	table small {
		color: #52665e;
		font-weight: 450;
		font-size: 12px;
	}
	.switch {
		gap: 0;
		border-radius: 4px;
		overflow: hidden;
		border: 1px solid #9eafa4;
	}
	.switch button {
		font: inherit;
		font-size: 12px;
		padding: 4px 7px;
		border: 0;
		background: white;
		color: #29493f;
		cursor: pointer;
	}
	.switch button[aria-pressed='true'] {
		background: #245747;
		color: white;
	}
	.warn {
		margin: 0;
		padding: 10px 14px;
		background: #fae8d6;
		border: 1px solid #ddbfa3;
		color: #843b23;
		border-radius: 6px;
		font-size: 14px;
	}
	summary {
		cursor: pointer;
		font-weight: 550;
	}
	table {
		width: 100%;
		border-collapse: collapse;
		text-align: right;
		font-size: 13px;
		margin-top: 8px;
	}
	td,
	th {
		padding: 5px 8px;
		border-bottom: 1px solid #dbe5de;
	}
	th:first-child {
		text-align: left;
	}
	tbody th {
		font-weight: 500;
	}
	details p {
		font-size: 13px;
		color: #51665c;
		margin-bottom: 0;
	}
	.sr {
		position: absolute;
		clip-path: inset(50%);
		width: 1px;
		height: 1px;
		overflow: hidden;
	}
	.table-scroll {
		overflow: auto;
	}
	.bg-demand {
		white-space: nowrap;
	}
	@media (max-width: 900px) {
		.maps,
		.charts {
			grid-template-columns: minmax(0, 1fr);
		}
	}
	@media (max-width: 630px) {
		.impact-grid {
			grid-template-columns: minmax(0, 1fr);
		}
		.hourbar {
			flex-wrap: wrap;
			gap: 8px 12px;
			padding: 9px;
		}
		.scrubber {
			flex-basis: 50%;
		}
		.bg-demand {
			width: 100%;
		}
		.chart-head {
			flex-wrap: wrap;
		}
		.charts section {
			padding: 12px;
		}
		td,
		th {
			padding: 5px 3px;
			font-size: 12px;
		}
	}
	.source-split {
		padding: 11px 14px;
		border: 1px solid var(--edge);
		border-radius: 7px;
		background: white;
	}
	.source-split header,
	.split-key,
	.split-key span {
		display: flex;
		align-items: center;
		gap: 7px;
	}
	.source-split header {
		justify-content: space-between;
		gap: 8px 16px;
		flex-wrap: wrap;
	}
	.source-split h3 {
		font-size: 16px;
		font-weight: 600;
		line-height: 1.2;
		margin: 0;
		color: #24463b;
	}
	.source-split header span,
	.split-key {
		font-size: 13px;
		color: #496255;
	}
	.split-bar {
		display: flex;
		overflow: hidden;
		height: 9px;
		border-radius: 3px;
		background: #edf1ec;
		margin: 8px 0;
	}
	.split-bar > i {
		display: block;
	}
	.split-key {
		flex-wrap: wrap;
		gap: 4px 18px;
		margin-top: 6px;
	}
	.split-key span {
		gap: 5px;
	}
	.split-key i {
		width: 10px;
		height: 10px;
		border-radius: 2px;
	}
	.municipal {
		background: #16776a;
	}
	.dedicated {
		background: #52669c;
	}
	.unmet {
		background: repeating-linear-gradient(135deg, #8c4426 0 2px, #f8d9bd 2px 4px);
	}
	.split-key b {
		color: #244237;
		font-weight: 610;
	}
	.map-error {
		align-self: start;
	}
	.map-error p {
		margin: 5px 0;
	}
	.map-error code {
		overflow-wrap: anywhere;
	}
</style>
