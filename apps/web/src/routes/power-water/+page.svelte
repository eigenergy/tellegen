<script lang="ts">
	import { onMount } from 'svelte';
	import type { PowerWaterHour, PowerWaterResult } from '@tellegen/engine/power-water';
	import { loadTexasWaterModel, sites, pumpBuses } from '#lib/studies/texas-power-water.js';
	import GridMap from './GridMap.svelte';
	import ImpactComparison from './ImpactComparison.svelte';
	import HourlyChart from './HourlyChart.svelte';
	import WaterSchematic from './WaterSchematic.svelte';

	const modes = {
		evaporative: { label: 'Evaporative', pue: 1.25, wue: 1.2 },
		dry: { label: 'Dry', pue: 1.4, wue: 0 }
	};
	type Mode = keyof typeof modes;
	type Model = Awaited<ReturnType<typeof loadTexasWaterModel>>;
	type Session = Model['session'];
	let network = $state.raw<Model['network'] | null>(null);
	let partial = $state.raw<PowerWaterHour[]>([]);
	let priceBusIds = $state.raw<readonly number[]>([]);
	let map = $state<GridMap>();
	let inspectedBus = $state<number | null>(null);
	type Scenario = {
		site: (typeof sites)[number];
		mode: Mode;
		itMw: number;
		pue: number;
		wue: number;
	};
	let siteId = $state('austin'),
		mode = $state<Mode>('evaporative');
	let itMw = $state(50),
		pue = $state(1.25),
		wue = $state(1.2);
	let hour = $state(0),
		completed = $state(0);
	let runState = $state<'loading' | 'running' | 'solved' | 'error'>('loading'),
		error = $state('');
	let result = $state.raw<PowerWaterResult | null>(null),
		displayed = $state.raw<Scenario | null>(null);
	let sessionPromise: Promise<Session> | undefined;
	let queue = Promise.resolve();
	let activeRun: AbortController | undefined;
	let fetching: AbortController | undefined;
	const number = (n: number, d = 1) =>
		Number.isFinite(n)
			? n.toLocaleString('en-US', { minimumFractionDigits: d, maximumFractionDigits: d })
			: '—';
	const delta = (n: number, d = 1) =>
		Math.abs(n) < 0.5 * 10 ** -d ? number(0, d) : (n > 0 ? '+' : '−') + number(Math.abs(n), d);
	const clock = (n: number) => String(n).padStart(2, '0') + ':00';
	const pumpTotal = (energy: Record<string, number>) =>
		Object.values(energy).reduce((sum, v) => sum + v, 0);
	const edited = $derived(
		displayed &&
			(itMw !== displayed.itMw ||
				pue !== displayed.pue ||
				wue !== displayed.wue ||
				mode !== displayed.mode ||
				siteId !== displayed.site.id)
	);
	const currentHour = $derived(
		result || partial[hour] ? hour : (partial.findLast((h) => h !== undefined)?.hour ?? hour)
	);
	const selected = $derived(result?.hours[currentHour] ?? partial[currentHour]);
	const selectedSite = $derived(displayed?.site ?? sites[0]);
	const infeasibleHours = $derived(result?.hours.filter((h) => h.lmp === null) ?? []);
	const conditionalHours = $derived(result?.hours.filter((h) => h.conditional) ?? []);
	const missingCooling = $derived(
		result?.hours.reduce(
			(sum, h) => sum + Math.max(0, h.scenario.requestedCoolingM3 - h.scenario.deliveredCoolingM3),
			0
		) ?? 0
	);
	const waterRequested = $derived(
		result?.hours.map((h) => h.scenario.municipalRequestedM3 + h.scenario.requestedCoolingM3) ?? []
	);
	const waterDelivered = $derived(
		result?.hours.map((h) => h.scenario.municipalDeliveredM3 + h.scenario.deliveredCoolingM3) ?? []
	);
	const baseWater = $derived(result?.hours.map((h) => h.baseline.municipalRequestedM3) ?? []);
	const lmpLines = $derived([
		{
			name: 'With data center',
			color: 'var(--power)',
			values: result?.hours.map((h) => h.lmp) ?? []
		},
		{
			name: 'Baseline',
			color: 'var(--reference)',
			values: result?.hours.map((h) => h.baselineLmp) ?? [],
			dashed: true
		}
	]);
	let priceView = $state<'change' | 'levels'>('change');
	const priceSeries = $derived(
		priceView === 'levels'
			? lmpLines
			: [
					{
						name: 'Facility minus baseline',
						color: 'var(--power)',
						values: result?.hours.map((h) => (h.lmp === null ? null : h.lmp - h.baselineLmp)) ?? []
					},
					{
						name: 'Zero change',
						color: 'var(--reference)',
						dashed: true,
						values: result?.hours.map(() => 0) ?? []
					}
				]
	);
	const priceRange = $derived.by(() => {
		const prices = priceSeries.flatMap((line) => line.values).filter((value) => value !== null);
		return Math.max(...prices) - Math.min(...prices);
	});
	const waterLines = $derived([
		{ name: 'Delivered', color: 'var(--water)', values: waterDelivered },
		{ name: 'Requested', color: 'var(--request)', values: waterRequested, dashed: true },
		{ name: 'Baseline request', color: 'var(--reference)', values: baseWater, dashed: true }
	]);
	const comparison = $derived.by(() => {
		if (!selected || !result) return [];
		const { baseline: b, scenario: s } = selected;
		return [
			{
				label: 'Facility demand',
				unit: 'MW',
				base: 0,
				value: result.facilityMw,
				digits: 1,
				test: 'facility-mw'
			},
			{
				label: 'Cooling requested',
				unit: 'm³/h',
				base: b.requestedCoolingM3,
				value: s.requestedCoolingM3,
				digits: 2,
				test: 'cooling-request'
			},
			{
				label: 'Cooling delivered',
				unit: 'm³/h',
				base: b.deliveredCoolingM3,
				value: s.deliveredCoolingM3,
				digits: 2,
				test: 'cooling-delivered'
			},
			{
				label: 'Municipal customer shortfall',
				unit: 'm³/h',
				base: Math.max(0, b.municipalRequestedM3 - b.municipalDeliveredM3),
				value: Math.max(0, s.municipalRequestedM3 - s.municipalDeliveredM3),
				digits: 2,
				test: 'municipal-shortfall'
			},
			{
				label: 'Site minimum pressure',
				unit: 'm',
				base: b.minimumPressureM[selectedSite.junction],
				value: s.minimumPressureM[selectedSite.junction],
				digits: 1,
				test: 'site-pressure'
			},
			{
				label: 'Pump electricity',
				unit: 'kWh',
				base: pumpTotal(b.pumpKwh),
				value: pumpTotal(s.pumpKwh),
				digits: 2,
				test: 'pump-kwh'
			},
			{
				label: 'Tank at hour start',
				unit: 'm',
				base: b.tankStartM,
				value: s.tankStartM,
				digits: 2,
				test: 'hour-tank-start'
			},
			{
				label: 'Tank at hour end',
				unit: 'm',
				base: b.tankEndM,
				value: s.tankEndM,
				digits: 2,
				test: 'hour-tank-end'
			}
		];
	});
	const totals = $derived.by(() => {
		if (!result) return [];
		const sum = (read: (h: PowerWaterResult['hours'][number]) => number) =>
			result!.hours.reduce((n, h) => n + read(h), 0);
		return [
			{
				label: 'Pump electricity',
				unit: 'kWh',
				a: sum((h) => pumpTotal(h.baseline.pumpKwh)),
				b: sum((h) => pumpTotal(h.scenario.pumpKwh))
			},
			{
				label: 'Municipal customer shortfall',
				unit: 'm³',
				a: sum((h) =>
					Math.max(0, h.baseline.municipalRequestedM3 - h.baseline.municipalDeliveredM3)
				),
				b: sum((h) =>
					Math.max(0, h.scenario.municipalRequestedM3 - h.scenario.municipalDeliveredM3)
				)
			},
			{ label: 'Tank at day start', unit: 'm', a: result.baselineTankStartM, b: result.tankStartM },
			{ label: 'Tank at day end', unit: 'm', a: result.baselineTankEndM, b: result.tankEndM }
		];
	});
	async function openSession(signal: AbortSignal) {
		const model = await loadTexasWaterModel(signal, (value) => {
			network = value;
		});
		network = model.network;
		return model.session;
	}
	function chooseSite(id: string) {
		siteId = id;
		inspectedBus = null;
		run();
	}
	function run() {
		activeRun?.abort();
		const signal = (activeRun = new AbortController()).signal;
		const site = sites.find((s) => s.id === siteId)!;
		if (![itMw, pue, wue].every(Number.isFinite) || itMw < 0 || pue < 1 || wue < 0) {
			runState = 'error';
			error = 'Enter a nonnegative IT load and water use, and a PUE of at least 1.';
			return;
		}
		const settings: Scenario = { site, mode, itMw, pue, wue };
		result = null;
		partial = [];
		displayed = settings;
		runState = 'running';
		completed = 0;
		error = '';
		queue = queue.then(async () => {
			if (signal.aborted || !fetching) return;
			try {
				sessionPromise ??= openSession(fetching.signal).catch((e) => {
					sessionPromise = undefined;
					throw e;
				});
				const session = await sessionPromise;
				signal.throwIfAborted();
				const next = await session.run(
					{
						siteId: site.id,
						itMw: settings.itMw,
						pue: settings.pue,
						wueLitersPerKwh: settings.wue
					},
					{
						signal,
						onHour: (entry, ids) => {
							if (signal.aborted) return;
							priceBusIds = ids;
							const rows = partial.slice();
							rows[entry.hour] = entry;
							partial = rows;
						},
						onProgress: (n) => {
							if (!signal.aborted) completed = n;
						}
					}
				);
				if (!signal.aborted) {
					result = next;
					priceBusIds = next.busIds;
					displayed = settings;
					runState = 'solved';
				}
			} catch (e) {
				if (!signal.aborted) {
					runState = 'error';
					error = e instanceof Error ? e.message : String(e);
				}
			}
		});
	}
	function chooseMode(value: Mode) {
		mode = value;
		pue = modes[value].pue;
		wue = modes[value].wue;
		run();
	}
	onMount(() => {
		fetching = new AbortController();
		run();
		return () => {
			activeRun?.abort();
			fetching?.abort();
			void queue
				.then(async () => {
					const session = await sessionPromise;
					await session?.free();
				})
				.catch(() => {});
		};
	});
</script>

<svelte:head
	><title>Texas data-center siting · Tellegen</title>
	<meta
		name="description"
		content="Explore how a data center changes Texas grid prices, pumping electricity and municipal water delivery over 24 hours."
	/>
</svelte:head>

<main class="study">
	<nav>
		<a class="brand" href="/?case=case7000"
			><img src="/favicon.svg" alt="" width="24" height="24" /><b>tellegen</b></a
		><span class="split">/</span><span>Texas7k</span><span class="split">/</span><b
			>Power &amp; water</b
		><a class="back" href="/?case=case7000">Open Texas7k grid ↗</a>
	</nav>
	<div class="content">
		<header class="intro">
			<h1>Data-center siting</h1>
			<p>Synthetic Texas transmission grid <span>×</span> municipal water distribution</p>
		</header>
		<form
			class="settings"
			onsubmit={(e) => {
				e.preventDefault();
				run();
			}}
		>
			<label
				>Site<select value={siteId} onchange={(e) => chooseSite(e.currentTarget.value)}
					>{#each sites as site (site.id)}<option value={site.id}>{site.name}</option
						>{/each}</select
				></label
			>
			<label
				>Cooling system<select
					value={mode}
					onchange={(e) => chooseMode(e.currentTarget.value as Mode)}
					><option value="evaporative">Evaporative</option><option value="dry">Dry</option></select
				></label
			>
			<label class="it"
				>IT load (MW)<input type="number" min="0" step="any" required bind:value={itMw} /></label
			>
			<div class="presets">
				<button
					type="button"
					onclick={() => {
						itMw = 50;
						run();
					}}>50 MW</button
				><button
					type="button"
					class="stress"
					aria-label="320 MW stress case"
					onclick={() => {
						itMw = 320;
						run();
					}}>320 MW stress</button
				>
			</div>
			<button class="run" type="submit">Run simulation →</button>
			<details class="assumptions">
				<summary>Cooling assumptions</summary>
				<div>
					<label>PUE<input bind:value={pue} type="number" min="1" step="any" required /></label>
					<label
						>Cooling water (L/kWh IT)<input
							bind:value={wue}
							type="number"
							min="0"
							step="any"
							required
						/></label
					>
					<p>Run the simulation to apply edits.</p>
				</div>
			</details>
		</form>

		<section class="timebar">
			<div>
				<label for="hour">July 15, 2020</label><strong
					>{clock(currentHour)}–{clock(currentHour + 1)}</strong
				>
			</div>
			<div class="scrub">
				<button
					type="button"
					aria-label="Previous hour"
					disabled={hour === 0}
					onclick={() => hour--}>‹</button
				>
				<input
					id="hour"
					aria-label="Selected hour"
					type="range"
					min="0"
					max="23"
					step="1"
					value={currentHour}
					aria-valuetext={clock(currentHour)}
					oninput={(e) => (hour = Number(e.currentTarget.value))}
				/><button type="button" aria-label="Next hour" disabled={hour === 23} onclick={() => hour++}
					>›</button
				>
			</div>
			{#if selected}<span class="demand"
					>{number(selected.backgroundDemandMw / 1000, 1)} GW grid demand</span
				>{/if}
			<span role="status" data-testid="solve-status" class="status"
				><i
					class={{
						busy: runState === 'running' || runState === 'loading',
						failed: runState === 'error'
					}}
				></i>{runState === 'solved'
					? edited
						? 'Inputs changed · Run simulation'
						: infeasibleHours.length
							? '24 hours evaluated'
							: '24 hours solved'
					: runState === 'error'
						? 'Simulation incomplete'
						: completed
							? 'Solving day · ' + completed + '/24'
							: 'Preparing Texas7k…'}</span
			>
		</section>
		{#if error}<p class="alert" role="alert">{error}</p>{/if}
		<div class="geoview">
			<GridMap
				bind:this={map}
				{network}
				{sites}
				siteId={selectedSite.id}
				onSite={chooseSite}
				{pumpBuses}
				selectedBus={inspectedBus}
				onBus={(id) => (inspectedBus = id)}
				prices={selected?.prices}
				baseline={selected?.baselinePrices}
				busIds={priceBusIds}
				hour={currentHour}
			/>
			<WaterSchematic
				pressure={selected?.scenario.minimumPressureM ?? {}}
				basePressure={selected?.baseline.minimumPressureM ?? {}}
				selected={selectedSite.junction}
				siteName={selectedSite.name}
				siteBus={selectedSite.bus}
				hour={currentHour}
				{pumpBuses}
				pumpKwh={selected?.scenario.pumpKwh ?? {}}
				basePumpKwh={selected?.baseline.pumpKwh ?? {}}
				onPump={(id) => map?.inspectBus(id)}
			/>
		</div>
		<div class="result-head">
			<h2>Placement impact <small>at {clock(currentHour)}</small></h2>
			<span data-testid="active-scenario"
				>{selectedSite.name} · {modes[displayed?.mode ?? mode].label} · {number(
					displayed?.itMw ?? itMw,
					0
				)} MW IT</span
			>
		</div>
		{#if selected}
			<p class="reading">
				At {clock(currentHour)}, the facility adds {number(
					(displayed?.itMw ?? itMw) * (displayed?.pue ?? pue)
				)} MW at bus {selectedSite.bus} and requests {number(selected.scenario.requestedCoolingM3)} m³/h
				of cooling water at junction {selectedSite.junction}.{selected.conditional
					? ' The full-load price assumes the cooling shortfall can be supplied.'
					: ''}
			</p>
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
					title="Water requested"
					unit="m³/h"
					before={selected.baseline.municipalRequestedM3}
					after={selected.scenario.municipalRequestedM3 + selected.scenario.requestedCoolingM3}
					kind="water"
				/>
				<ImpactComparison
					title="Site pressure"
					unit="m"
					before={selected.baseline.minimumPressureM[selectedSite.junction]}
					after={selected.scenario.minimumPressureM[selectedSite.junction]}
					kind="water"
				/>
			</div>
		{:else if !error}<p class="pending">
				Computing baseline and facility cases for the selected hour…
			</p>{/if}
		{#if result && selected}
			{#if infeasibleHours.length}<div class="alert" data-testid="grid-infeasible">
					<b>Grid dispatch infeasible</b> · The grid cannot serve the requested load for {infeasibleHours.length}
					{infeasibleHours.length === 1 ? 'hour' : 'hours'}. Those hours have no site LMP. Water
					results assume power is available.<button
						type="button"
						onclick={() => (hour = infeasibleHours[0].hour)}>Inspect first infeasible hour →</button
					>
				</div>{/if}
			{#if conditionalHours.length}<div class="alert" data-testid="conditional-notice">
					<b>Cooling water shortfall</b> · {number(missingCooling, 2)} m³ unmet across {conditionalHours.length}
					{conditionalHours.length === 1 ? 'hour' : 'hours'}. The full-load LMP is conditional on
					additional cooling in those hours.<button
						type="button"
						onclick={() => (hour = conditionalHours[0].hour)}>Inspect first shortfall →</button
					>
				</div>{/if}
			<details class="daily" open>
				<summary>Hourly price and water profiles</summary>
				<div class="trends">
					<section>
						<div class="chart-heading">
							<h3>
								{priceView === 'change' ? 'Change in site LMP' : 'Site LMP'} <small>$/MWh</small>
							</h3>
							<div class="units-switch" aria-label="Price chart view">
								<button
									type="button"
									aria-pressed={priceView === 'change'}
									onclick={() => (priceView = 'change')}>Change</button
								><button
									type="button"
									aria-pressed={priceView === 'levels'}
									onclick={() => (priceView = 'levels')}>Absolute LMP</button
								>
							</div>
						</div>
						<HourlyChart
							series={priceSeries}
							hour={currentHour}
							label={priceView === 'change'
								? 'Hourly signed change in site price with zero reference'
								: 'Hourly site prices with and without the data center'}
							precision={priceRange < 1 ? 3 : 1}
						/>
					</section>
					<section>
						<h3>Water requested and delivered <small>m³/h</small></h3>
						<HourlyChart
							series={waterLines}
							hour={currentHour}
							label="Hourly water requested and delivered"
							precision={0}
						/>
					</section>
				</div>
			</details>
			<div class="tables">
				<section class="panel detail">
					<h2>At {clock(currentHour)}</h2>
					<table>
						<thead
							><tr><th>Quantity</th><th>Baseline</th><th>With site</th><th>Change</th></tr></thead
						><tbody>
							{#each comparison as row (row.label)}<tr
									><th scope="row">{row.label} <small>{row.unit}</small></th><td
										>{number(row.base, row.digits)}</td
									><td data-testid={row.test}>{number(row.value, row.digits)}</td><td
										>{delta(row.value - row.base, row.digits)}</td
									></tr
								>{/each}
						</tbody>
					</table>
				</section>
				<section class="panel detail">
					<h2>Across 24 hours</h2>
					<table>
						<thead
							><tr><th>Quantity</th><th>Baseline</th><th>With site</th><th>Change</th></tr></thead
						><tbody>
							{#each totals as row (row.label)}<tr
									><th scope="row">{row.label} <small>{row.unit}</small></th><td>{number(row.a)}</td
									><td>{number(row.b)}</td><td>{delta(row.b - row.a)}</td></tr
								>{/each}
						</tbody>
					</table>
				</section>
			</div>
		{/if}
		<details class="sources">
			<summary>Model inputs and sources</summary>
			<p>
				Each hourly comparison uses the same July 15, 2020 background demand and fixed generator
				costs and availability. DC optimal power flow returns the marginal cost of serving the next
				MWh at each Texas7k bus. The facility adds IT load × PUE and the change in pumping demand.
			</p>
			<p>
				Water demand includes municipal customers and direct cooling. EPANET models
				pressure-dependent delivery, tank storage and pump controls. Full delivery requires 20 m of
				pressure head. Site and pump connections are hypothetical.
			</p>
			<p>
				<a href="/examples/power-water/README.md">Case data and attribution</a> ·
				<a href="https://electricgrids.engr.tamu.edu/texas7k/">Texas A&amp;M grid</a>
				· <a href="https://github.com/AI4OPT/pglearn-Texas7k">PGLearn load profiles</a> ·
				<a href="https://lanl-ansi.github.io/PowerWaterModels.jl/stable/examples/">LANL benchmark</a
				>
				· <a href="https://arxiv.org/abs/2207.04943">Stuhlmacher and Mathieu</a> ·
				<a href="https://link.springer.com/article/10.1007/s40518-024-00249-2">Gu and Sioshansi</a>
			</p>
		</details>
	</div>
</main>

<style>
	.reading {
		font-size: 12px;
		margin: 0 1px 7px;
		color: #485c54;
	}
	.chart-heading,
	.units-switch {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: 6px;
	}
	.units-switch {
		gap: 0;
		border: 1px solid #b4c2bb;
		border-radius: 3px;
		overflow: hidden;
	}
	.units-switch button {
		background: white;
		color: #425952;
		border: 0;
		font: inherit;
		font-size: 10px;
		padding: 3px 5px;
		cursor: pointer;
	}
	.units-switch button[aria-pressed='true'] {
		background: #355749;
		color: white;
	}

	.study {
		--fore: #1b3336;
		--muted: #526663;
		--gridline: #d6dfd9;
		--selected-hour: #e8eee5;
		--cursor: #7b8d85;
		--water: #167565;
		--request: #274747;
		--reference: #62706f;
		--power: #a24c2d;
		min-height: 100dvh;
		background: #eff2ef;
		color: var(--fore);
		font-family: var(--font-sans);
		font-variant-numeric: tabular-nums;
	}
	nav {
		height: 42px;
		background: #18323a;
		color: #e9f2ee;
		display: flex;
		align-items: center;
		gap: 12px;
		padding: 0 max(16px, calc((100vw - 1540px) / 2));
		font-size: 13px;
	}
	.brand {
		display: flex;
		gap: 6px;
		align-items: center;
		font-size: 20px;
		letter-spacing: -0.055em;
		text-decoration: none;
		color: #fff;
	}
	.split {
		opacity: 0.4;
	}
	.back {
		margin-left: auto;
		color: #d4e7e0;
		text-decoration: none;
		font-size: 12px;
	}
	.content {
		max-width: 1572px;
		margin: auto;
		padding: 0 16px 30px;
	}
	.intro {
		display: flex;
		align-items: baseline;
		gap: 13px;
		padding: 14px 1px 9px;
	}
	h1,
	h2,
	h3,
	p {
		margin: 0;
	}
	h1 {
		font-weight: 600;
		font-size: clamp(23px, 2.25vw, 32px);
		line-height: 1.15;
		letter-spacing: -0.05em;
	}
	.intro p,
	.result-head > span {
		color: var(--muted);
		font-size: 12px;
	}
	.intro span {
		padding: 0 4px;
		color: #71867b;
	}
	.settings {
		display: flex;
		flex-wrap: wrap;
		align-items: end;
		gap: 6px 12px;
		padding: 8px 12px;
		border: 1px solid #c5cfca;
		background: #fff;
		border-radius: 6px;
	}
	label {
		display: grid;
		gap: 2px;
		font-size: 10.5px;
		color: #425951;
		font-weight: 550;
	}
	.settings select,
	.settings input,
	.settings button {
		height: 29px;
		min-width: 0;
		border: 1px solid #acbdb6;
		border-radius: 3px;
		color: #1b3434;
		background: #fff;
		padding: 3px 7px;
		font: inherit;
		font-size: 13px;
	}
	.settings select {
		min-width: 118px;
	}
	.it input {
		width: 78px;
	}
	.settings button,
	select,
	summary {
		cursor: pointer;
	}
	.presets {
		display: flex;
		gap: 4px;
	}
	.presets button {
		background: #f4f7f3;
		font-size: 11px;
	}
	.presets .stress {
		font-weight: 650;
		color: #784423;
		background: #fcf1df;
		border-color: #cbad85;
	}
	.settings .run {
		color: white;
		background: #24463f;
		border-color: #24463f;
		font-weight: 550;
		padding-inline: 12px;
	}
	.assumptions {
		margin-left: auto;
		position: relative;
		align-self: center;
	}
	summary {
		font-size: 12px;
		font-weight: 550;
		color: #2a4841;
	}
	.assumptions > div {
		position: absolute;
		z-index: 5;
		right: 0;
		top: 24px;
		width: min(275px, 82vw);
		background: #fff;
		padding: 12px;
		border: 1px solid #b8c4be;
		border-radius: 5px;
		box-shadow: 0 3px 12px #1b373624;
		display: grid;
		gap: 8px;
	}
	.assumptions p,
	.sources p,
	.pending {
		font-size: 12px;
		line-height: 1.45;
		color: var(--muted);
	}
	.timebar {
		display: flex;
		gap: 12px;
		align-items: center;
		padding: 8px 2px;
	}
	.timebar > div:first-child {
		display: flex;
		align-items: baseline;
		gap: 6px;
	}
	.timebar strong {
		font-size: 13px;
	}
	.timebar label {
		font-size: 11px;
	}
	.scrub {
		display: flex;
		align-items: center;
		gap: 5px;
		flex: 1;
		max-width: 460px;
	}
	.scrub button {
		cursor: pointer;
		background: white;
		border: 1px solid #c4cfca;
		border-radius: 3px;
		color: #2a4942;
		width: 22px;
		height: 21px;
		line-height: 15px;
		font-size: 18px;
	}
	.scrub input {
		accent-color: #346d5e;
		width: 100%;
		min-width: 30px;
		height: 16px;
	}
	.status,
	.demand {
		font-size: 11px;
		color: #51665e;
	}
	.status {
		margin-left: auto;
		display: flex;
		align-items: center;
		gap: 6px;
	}
	.status i {
		width: 6px;
		height: 6px;
		border-radius: 50%;
		background: #4c7b5a;
	}
	.status .busy {
		background: #af8537;
	}
	.status .failed {
		background: #a95532;
	}
	.geoview {
		display: grid;
		grid-template-columns: minmax(0, 2.15fr) minmax(300px, 1fr);
		gap: 9px;
		align-items: stretch;
	}
	.result-head {
		display: flex;
		align-items: baseline;
		justify-content: space-between;
		padding: 12px 1px 6px;
		gap: 8px;
	}
	h2 {
		font-size: 18px;
		font-weight: 590;
		letter-spacing: -0.035em;
	}
	h2 small,
	h3 small {
		font-size: 11px;
		color: var(--muted);
		font-weight: 400;
		letter-spacing: 0;
	}
	.impact-grid {
		display: grid;
		grid-template-columns: repeat(3, minmax(0, 1fr));
		gap: 9px;
	}
	.alert {
		font-size: 13px;
		line-height: 1.4;
		padding: 8px 11px;
		color: #713b22;
		background: #fff1d8;
		border: 1px solid #dcbd94;
		border-left: 3px solid #a4542a;
		border-radius: 4px;
		margin: 6px 0;
	}
	.alert button {
		color: inherit;
		background: none;
		border: none;
		padding: 0 4px;
		cursor: pointer;
		text-decoration: underline;
		font: inherit;
	}
	.daily,
	.sources {
		margin-top: 12px;
	}
	.daily summary,
	.sources summary {
		padding: 6px 0;
	}
	.trends,
	.tables {
		display: grid;
		grid-template-columns: repeat(2, minmax(0, 1fr));
		gap: 9px;
		margin-top: 5px;
	}
	.trends section,
	.detail {
		border: 1px solid #c5cfca;
		background: #fff;
		border-radius: 5px;
		padding: 10px 13px;
	}
	h3 {
		font-weight: 550;
		font-size: 14px;
	}
	.tables {
		margin-top: 10px;
	}
	.detail h2 {
		margin-bottom: 8px;
	}
	table {
		width: 100%;
		font-size: 12px;
		border-collapse: collapse;
	}
	th,
	td {
		text-align: right;
		padding: 4px 3px;
	}
	th {
		font-weight: 500;
	}
	th:first-child {
		text-align: left;
	}
	thead th {
		font-size: 10px;
		color: var(--muted);
	}
	tbody tr {
		border-top: 1px solid var(--gridline);
	}
	tbody small {
		font-size: 10px;
		color: var(--muted);
	}
	.sources {
		border-top: 1px solid #becac2;
	}
	.sources p {
		max-width: 850px;
		margin-top: 5px;
	}
	.sources a {
		color: #245d4e;
	}
	.pending {
		padding: 8px;
	}
	:global(.study :focus-visible) {
		outline: 3px solid #3869ad;
		outline-offset: 2px;
	}
	@media (min-width: 1500px) {
		.geoview {
			grid-template-columns: minmax(0, 2.3fr) minmax(360px, 1fr);
		}
	}
	@media (max-width: 980px) {
		.content {
			padding-inline: 10px;
		}
		.geoview {
			grid-template-columns: minmax(0, 1.65fr) minmax(260px, 1fr);
		}
		.settings {
			gap: 5px 8px;
		}
		.assumptions {
			margin-left: 0;
		}
		.intro {
			padding-block: 10px 6px;
		}
	}
	@media (max-width: 770px) {
		.geoview,
		.tables,
		.trends {
			grid-template-columns: 1fr;
		}
		.intro p {
			display: none;
		}
		.impact-grid {
			grid-template-columns: repeat(2, minmax(0, 1fr));
		}
		.status,
		.demand {
			font-size: 10px;
		}
		.settings select {
			min-width: 96px;
		}
		.timebar {
			flex-wrap: wrap;
			gap: 4px 9px;
		}
		.scrub {
			min-width: 100px;
		}
		.assumptions > div {
			right: unset;
			left: 0;
		}
	}
	@media (max-width: 550px) {
		nav {
			padding-inline: 10px;
			gap: 7px;
			font-size: 11px;
		}
		.brand {
			font-size: 17px;
		}
		.back {
			font-size: 10px;
		}
		.content {
			padding-inline: 7px;
		}
		.settings {
			padding: 7px;
			gap: 4px 6px;
		}
		.settings select,
		.settings input,
		.settings button {
			height: 25px;
			font-size: 12px;
		}
		.it input {
			width: 58px;
		}
		.settings .run {
			padding-inline: 6px;
		}
		.presets button {
			font-size: 11px;
		}
		.assumptions summary {
			font-size: 11px;
		}
		.assumptions > div {
			right: 0;
			left: unset;
		}
		.demand {
			display: none;
		}
		.timebar > div:first-child {
			display: grid;
			gap: 0;
		}
		.timebar label {
			font-size: 10px;
		}
		.result-head {
			align-items: start;
		}
		.result-head > span {
			font-size: 10px;
		}
		.impact-grid {
			grid-template-columns: 1fr;
		}
		.intro {
			padding-block: 7px 5px;
		}
		.status {
			max-width: 104px;
		}
	}
</style>
