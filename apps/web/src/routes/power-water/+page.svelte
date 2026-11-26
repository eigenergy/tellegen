<script lang="ts">
	import { onMount } from 'svelte';
	import type { createPowerWaterStudy, PowerWaterResult } from '@tellegen/engine/power-water';
	import HourlyChart from './HourlyChart.svelte';
	import WaterSchematic from './WaterSchematic.svelte';

	const sites = [
		{ id: 'austin', name: 'Austin', bus: 6098, junction: '3' },
		{ id: 'round-rock', name: 'Round Rock', bus: 6353, junction: '6' }
	];
	const modes = {
		evaporative: { label: 'Evaporative', pue: 1.25, wue: 1.2 },
		dry: { label: 'Dry', pue: 1.4, wue: 0 }
	};
	type Mode = keyof typeof modes;
	type Session = Awaited<ReturnType<typeof createPowerWaterStudy>>;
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
	const selected = $derived(result?.hours[hour]);
	const selectedSite = $derived(displayed?.site ?? sites[0]);
	const targetPressure = $derived(selected?.scenario.minimumPressureM[selectedSite.junction]);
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
	const priceRange = $derived.by(() => {
		const prices = lmpLines.flatMap((line) => line.values).filter((value) => value !== null);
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
	async function asset(name: string, signal: AbortSignal) {
		const response = await fetch('/examples/power-water/' + name, { signal });
		if (!response.ok)
			throw new Error('Could not load ' + name + ' (HTTP ' + response.status + ').');
		return response;
	}
	async function openSession(signal: AbortSignal) {
		const [api, grid, water] = await Promise.all([
			import('@tellegen/engine/power-water'),
			asset('texas2000.m', signal).then((r) => r.arrayBuffer()),
			asset('municipal.inp', signal).then((r) => r.text())
		]);
		signal.throwIfAborted();
		return api.createPowerWaterStudy({
			grid: new Uint8Array(grid),
			waterInp: water,
			sites,
			pumpBuses: { '1': 6061, '2': 6123, '5': 6132 }
		});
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
						onProgress: (n) => {
							if (!signal.aborted) completed = n;
						}
					}
				);
				if (!signal.aborted) {
					result = next;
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
	<nav aria-label="Study navigation">
		<div class="wrap nav-inner">
			<a class="brand" href="/"
				><img src="/favicon.svg" alt="" width="25" height="25" /><strong>tellegen</strong></a
			>
			<span class="divider"></span><span class="nav-name">Power &amp; water</span>
			<a class="to-map" href="/">Grid map <span aria-hidden="true">↗</span></a>
		</div>
	</nav>
	<div class="wrap content">
		<header class="intro">
			<div>
				<h1>Texas data-center siting</h1>
				<p>
					Compare grid prices and water delivery when a data center connects to Austin or Round
					Rock.
				</p>
			</div>
			<div class="model-label"><b>24-hour simulation</b><span>ACTIVSg2000 × EPANET</span></div>
		</header>

		<form
			class="settings"
			onsubmit={(e) => {
				e.preventDefault();
				run();
			}}
		>
			<div class="main-fields">
				<label
					>Site<select
						value={siteId}
						onchange={(e) => {
							siteId = e.currentTarget.value;
							run();
						}}
					>
						{#each sites as site (site.id)}<option value={site.id}>{site.name}</option>{/each}
					</select></label
				>
				<label
					>Cooling system<select
						value={mode}
						onchange={(e) => chooseMode(e.currentTarget.value as Mode)}
					>
						<option value="evaporative">Evaporative</option><option value="dry">Dry</option>
					</select></label
				>
				<div class="load-field">
					<label
						>IT load (MW)<input
							type="number"
							min="0"
							step="any"
							required
							bind:value={itMw}
						/></label
					>
					<div class="presets" aria-label="IT load presets">
						{#each [50, 320] as mw (mw)}
							<button
								type="button"
								class={{ chosen: itMw === mw }}
								title={mw === 320 ? 'Stress case' : 'Reference case'}
								onclick={() => {
									itMw = mw;
									run();
								}}>{mw} MW</button
							>
						{/each}
					</div>
				</div>
				<button class="run" type="submit">Run simulation <span aria-hidden="true">→</span></button>
			</div>
			<details class="assumptions">
				<summary
					>Cooling assumptions <span>{number(pue, 2)} PUE · {number(wue, 2)} L/kWh IT</span
					></summary
				>
				<div class="assumption-inputs">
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
					<p>
						Facility MW equals IT MW × PUE. Cooling withdrawal is measured per kWh of IT energy. Run
						the simulation to apply edits.
					</p>
				</div>
			</details>
		</form>

		<div class="run-status">
			<span role="status" data-testid="solve-status"
				><i
					class={{
						busy: runState === 'running' || runState === 'loading',
						failed: runState === 'error'
					}}
				></i>
				{runState === 'solved'
					? edited
						? 'Inputs changed · Run simulation'
						: infeasibleHours.length
							? '24 hours evaluated'
							: '24 hours solved'
					: runState === 'error'
						? 'Simulation incomplete'
						: completed
							? 'Solving hour ' + Math.min(completed + 1, 24) + ' of 24'
							: 'Preparing simulation…'}</span
			>
			{#if displayed}<span data-testid="active-scenario"
					>{displayed.site.name} · {modes[displayed.mode].label} · {number(
						displayed.itMw,
						displayed.itMw % 1 ? 1 : 0
					)} MW IT{runState !== 'solved' || edited ? ' (last result)' : ''}</span
				>{/if}
		</div>
		{#if error}<p class="alert" role="alert">{error}</p>{/if}
		{#if result && selected}
			{#if infeasibleHours.length}
				<div class="alert" data-testid="grid-infeasible">
					<strong>Grid dispatch infeasible</strong> · The grid cannot serve the requested facility
					load within its operating limits for {infeasibleHours.length}
					{infeasibleHours.length === 1 ? 'hour' : 'hours'}. Those hours have no site LMP. Water
					results assume the facility and pumps can draw their requested power.
					{#if infeasibleHours.length < 24}<button
							type="button"
							onclick={() => (hour = infeasibleHours[0].hour)}
							>Inspect first infeasible hour →</button
						>{/if}
				</div>
			{/if}
			{#if conditionalHours.length}
				<div class="alert" data-testid="conditional-notice">
					<strong>Cooling water shortfall</strong> · {number(missingCooling, 2)} m³ unmet over {conditionalHours.length}
					{conditionalHours.length === 1 ? 'hour' : 'hours'}. Full-load LMPs for these hours are
					conditional on additional cooling capacity.
					<button type="button" onclick={() => (hour = conditionalHours[0].hour)}
						>Inspect first shortfall →</button
					>
				</div>
			{/if}
			<section class="hour-panel" aria-label="Selected hour of day">
				<div><label for="hour">Selected hour</label><b>{clock(hour)} – {clock(hour + 1)}</b></div>
				<div class="hour-input">
					<button
						type="button"
						aria-label="Previous hour"
						disabled={hour === 0}
						onclick={() => hour--}>‹</button
					>
					<input
						id="hour"
						type="range"
						min="0"
						max="23"
						step="1"
						bind:value={hour}
						aria-valuetext={clock(hour)}
					/>
					<button type="button" aria-label="Next hour" disabled={hour === 23} onclick={() => hour++}
						>›</button
					>
				</div>
			</section>

			<div class="results">
				<section class="panel charts" aria-label="Hourly impacts">
					<div class="chart-block">
						<div class="chart-header">
							<div>
								<p class="overline power">Power grid</p>
								<h2>Site LMP</h2>
							</div>
							<div class="metric">
								<strong data-testid="site-lmp"
									>{selected.lmp === null ? '—' : number(selected.lmp, 3)}</strong
								> <span>$/MWh</span>
							</div>
						</div>
						<p class="chart-comparison">
							Baseline {number(selected.baselineLmp, 3)} ·
							{#if selected.lmp === null}Grid dispatch infeasible
							{:else}Change <b>{delta(selected.lmp - selected.baselineLmp, 3)} $/MWh</b
								>{selected.conditional ? ' · Conditional full-load price' : ''}{/if}
						</p>
						<HourlyChart
							series={lmpLines}
							{hour}
							label="Hourly site LMP with and without the facility, in dollars per MWh"
							precision={priceRange < 1 ? 3 : 1}
						/>
					</div>
					<div class="chart-block">
						<div class="chart-header">
							<div>
								<p class="overline water">Water distribution</p>
								<h2>Total water demand</h2>
							</div>
							<div class="metric water">
								<strong>{number(waterRequested[hour], 1)}</strong> <span>m³/h</span>
							</div>
						</div>
						<p class="chart-comparison">
							Baseline {number(baseWater[hour])} · Change
							<b>{delta(waterRequested[hour] - baseWater[hour])} m³/h</b>
							· Delivered {number(waterDelivered[hour])}
						</p>
						<HourlyChart
							series={waterLines}
							{hour}
							label="Hourly municipal and cooling water requested and delivered, in cubic meters per hour"
							precision={0}
						/>
					</div>
				</section>
				<section class="panel network" aria-label="Municipal water schematic">
					<p class="overline water">Hydraulic network</p>
					<h2>Pressure by junction</h2>
					<p class="note">
						Lowest pressure in the selected hour. The ring marks the data-center connection.
					</p>
					<WaterSchematic
						pressure={selected.scenario.minimumPressureM}
						selected={selectedSite.junction}
						{hour}
					/>
					<div class="connection">
						<span
							><b>{selectedSite.name}</b><small
								>Bus {selectedSite.bus} · Junction {selectedSite.junction}</small
							></span
						><span
							><b>{targetPressure !== undefined ? number(targetPressure) : '—'} m</b><small
								>Site minimum</small
							></span
						>
					</div>
					<p class="footnote">
						Service connections are hypothetical. The schematic represents the LANL benchmark in
						model space.
					</p>
				</section>
			</div>

			<div class="tables">
				<section class="panel detail">
					<h2>At {clock(hour)}</h2>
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
			<summary>Models, assumptions and sources</summary>
			<p>
				The Texas grid uses the fixed synthetic ACTIVSg2000 dispatch case. Each hour adds facility
				demand and the change in pumping power to the baseline snapshot. The locational marginal
				price (LMP) is the modeled cost of serving one more MWh at the site, computed by DC optimal
				power flow. <a
					href="https://electricgrids.engr.tamu.edu/electric-grid-test-cases/activsg2000/"
					>Texas A&amp;M case</a
				>
			</p>
			<p>
				The synthetic municipal system has two reservoirs, one tank and three electrically driven
				pumps. EPANET computes pressure-dependent delivery with a 20 m target. Local tank-level
				controls govern pump operation. Water figures cover direct cooling and municipal demand. <a
					href="https://lanl-ansi.github.io/PowerWaterModels.jl/stable/examples/">LANL benchmark</a
				>
				· <a href="https://github.com/epanet-js/epanet-js-toolkit">EPANET toolkit</a>
			</p>
			<p>
				PUE and cooling intensity are editable illustrative inputs. The pumping and storage approach
				draws on studies of operational coupling. <a
					href="https://www.energy.gov/cmei/femp/cooling-water-efficiency-opportunities-federal-data-centers"
					>U.S. DOE cooling definitions</a
				>
				· <a href="https://arxiv.org/abs/2207.04943">Stuhlmacher and Mathieu</a> ·
				<a href="https://link.springer.com/article/10.1007/s40518-024-00249-2">Gu and Sioshansi</a>
			</p>
			<p>
				<a href="/examples/power-water/README.md">Benchmark files, assumptions and attribution</a>
			</p>
		</details>
	</div>
</main>

<style>
	.study {
		--fore: #172b35;
		--muted: #50616b;
		--quiet: #62747d;
		--line: #c8d1d2;
		--gridline: #dce3e3;
		--surface: #fff;
		--ground: #f1f4f2;
		--power: #2f4eb0;
		--water: #126a64;
		--request: #233f42;
		--reference: #65717e;
		--diagram-bg: #f3f8f6;
		--pipe: #76a6a0;
		--water-fill: #d8eeea;
		--warn: #94421e;
		--warn-fill: #fff0ce;
		--selected-hour: #e7edfa;
		--cursor: #8493a4;
		min-height: 100dvh;
		background: var(--ground);
		color: var(--fore);
		font-family: var(--font-sans);
		font-variant-numeric: tabular-nums;
	}
	.wrap {
		width: min(1300px, calc(100% - 64px));
		margin: 0 auto;
	}
	nav {
		background: #18313c;
		color: #f3faf8;
	}
	.nav-inner {
		height: 51px;
		display: flex;
		align-items: center;
		gap: 15px;
	}
	.brand {
		display: flex;
		align-items: center;
		gap: 8px;
		color: inherit;
		text-decoration: none;
		font-size: 21px;
		letter-spacing: -0.07em;
	}
	.divider {
		height: 18px;
		width: 1px;
		background: #657e87;
	}
	.nav-name {
		font-size: 13px;
		color: #d5e7e7;
		letter-spacing: 0.02em;
	}
	.to-map {
		margin-left: auto;
		color: #dbe8e7;
		font-size: 13px;
		text-decoration: none;
	}
	.to-map span {
		display: inline-block;
		margin-left: 5px;
	}
	.content {
		padding-bottom: 38px;
	}
	.intro {
		display: flex;
		justify-content: space-between;
		align-items: end;
		gap: 24px;
		padding: 31px 0 22px;
	}
	h1,
	h2,
	p {
		margin: 0;
	}
	h1 {
		font-size: clamp(30px, 3.5vw, 49px);
		line-height: 1.08;
		letter-spacing: -0.052em;
		font-weight: 580;
	}
	.intro p {
		margin-top: 8px;
		color: var(--muted);
		font-size: 16px;
		line-height: 1.45;
	}
	.model-label {
		border-left: 2px solid var(--water);
		padding-left: 11px;
		display: grid;
		gap: 2px;
		flex-shrink: 0;
		margin-bottom: 2px;
	}
	.model-label b {
		font-size: 13px;
		font-weight: 600;
	}
	.model-label span {
		font-size: 12px;
		color: var(--muted);
	}
	.settings,
	.panel,
	.hour-panel {
		border: 1px solid var(--line);
		border-radius: 8px;
		background: var(--surface);
	}
	.settings {
		overflow: hidden;
	}
	.main-fields {
		padding: 15px 19px 13px;
		display: grid;
		grid-template-columns: 1fr 1fr minmax(245px, 1.45fr) auto;
		align-items: end;
		gap: 16px;
	}
	label,
	.hour-panel label {
		display: flex;
		flex-direction: column;
		gap: 4px;
		font-size: 12px;
		font-weight: 600;
		color: var(--muted);
	}
	input,
	button,
	select {
		font-family: inherit;
		color: var(--fore);
		font-variant-numeric: tabular-nums;
	}
	input:not([type='range']),
	select {
		font-size: 15px;
		min-width: 0;
		width: 100%;
		padding: 7px 9px;
		height: 35px;
		border-radius: 4px;
		border: 1px solid #aebbbc;
		background: white;
	}
	select,
	button,
	summary {
		cursor: pointer;
	}
	:global(.study :focus-visible) {
		outline: 3px solid #436cad;
		outline-offset: 2px;
	}
	.load-field {
		display: flex;
		align-items: end;
		gap: 7px;
	}
	.load-field label {
		flex: 1;
		white-space: nowrap;
		min-width: 75px;
	}
	.presets {
		display: flex;
		gap: 4px;
	}
	.presets button,
	.hour-input button {
		border: 1px solid var(--line);
		border-radius: 4px;
		background: var(--surface);
		font-size: 12px;
		white-space: nowrap;
		height: 35px;
		padding: 0 9px;
	}
	.presets .chosen {
		border-color: var(--water);
		background: #e9f4ef;
		color: #0e534b;
	}
	.run {
		height: 35px;
		padding: 0 15px;
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: 16px;
		background: var(--fore);
		color: #fff;
		border: 1px solid var(--fore);
		border-radius: 4px;
		font-size: 14px;
		font-weight: 550;
	}
	.run:hover {
		background: #294753;
	}
	.run span {
		font-size: 18px;
	}
	.assumptions {
		border-top: 1px solid var(--gridline);
		background: #f8faf8;
		padding: 7px 19px;
	}
	summary {
		width: fit-content;
		color: var(--fore);
		font-weight: 500;
		font-size: 13px;
	}
	.assumptions summary span {
		color: var(--muted);
		margin-left: 9px;
		font-weight: 400;
	}
	.assumption-inputs {
		display: grid;
		align-items: end;
		gap: 16px;
		grid-template-columns: minmax(100px, 140px) minmax(135px, 180px) 1fr;
		padding: 12px 0 4px;
	}
	.assumption-inputs p,
	.sources p {
		font-size: 13px;
		line-height: 1.5;
		color: var(--muted);
	}
	.run-status {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: 10px;
		min-height: 39px;
		font-size: 12px;
		color: var(--muted);
	}
	.run-status [role='status'] {
		display: inline-flex;
		align-items: center;
		gap: 7px;
		font-weight: 550;
		color: var(--fore);
	}
	.run-status i {
		width: 7px;
		height: 7px;
		background: #38735b;
		border-radius: 50%;
	}
	.run-status i.busy {
		background: #b8952e;
	}
	.run-status i.failed {
		background: var(--warn);
	}
	.alert {
		background: var(--warn-fill);
		border: 1px solid #dbbb95;
		border-left: 4px solid var(--warn);
		border-radius: 4px;
		padding: 9px 13px;
		color: #703419;
		font-size: 14px;
		margin-bottom: 12px;
	}
	.alert button {
		margin-left: 4px;
		background: transparent;
		border: 0;
		padding: 2px 0;
		color: inherit;
		font: inherit;
		text-decoration: underline;
		text-underline-offset: 3px;
	}
	.hour-panel {
		display: grid;
		grid-template-columns: auto 1fr;
		align-items: center;
		gap: 24px;
		padding: 10px 15px;
		margin-bottom: 12px;
	}
	.hour-panel > div:first-child {
		display: flex;
		gap: 12px;
		align-items: baseline;
	}
	.hour-panel b {
		font-size: 15px;
		font-weight: 560;
	}
	.hour-input {
		display: flex;
		gap: 12px;
		align-items: center;
	}
	.hour-input input {
		width: 100%;
		height: 19px;
		accent-color: var(--water);
		margin: 0;
		cursor: pointer;
	}
	.hour-input button {
		height: 25px;
		width: 27px;
		padding: 0;
		font-size: 19px;
		line-height: 1;
	}
	.hour-input button:disabled {
		opacity: 0.35;
		cursor: default;
	}
	.results,
	.tables {
		display: grid;
		grid-template-columns: minmax(0, 1.45fr) minmax(0, 1fr);
		gap: 12px;
	}
	.tables {
		margin-top: 12px;
	}
	.panel {
		min-width: 0;
	}
	.chart-block,
	.network,
	.detail {
		padding: 17px 20px;
	}
	.chart-block + .chart-block {
		border-top: 1px solid var(--gridline);
	}
	h2 {
		font-size: 21px;
		font-weight: 560;
		line-height: 1.2;
		letter-spacing: -0.032em;
	}
	.overline {
		font-size: 10.5px;
		letter-spacing: 0.11em;
		text-transform: uppercase;
		font-weight: 650;
		margin-bottom: 3px;
	}
	.power {
		color: var(--power);
	}
	.water {
		color: var(--water);
	}
	.chart-header {
		display: flex;
		align-items: end;
		justify-content: space-between;
		gap: 10px;
	}
	.metric {
		color: var(--power);
		font-size: 13px;
		white-space: nowrap;
	}
	.metric.water {
		color: var(--water);
	}
	.metric strong {
		font-size: clamp(24px, 2.45vw, 35px);
		font-weight: 540;
		letter-spacing: -0.055em;
		line-height: 1;
	}
	.metric span {
		color: var(--muted);
	}
	.chart-comparison,
	.note,
	.footnote {
		font-size: 12px;
		line-height: 1.5;
		color: var(--muted);
	}
	.chart-comparison {
		margin-top: 7px;
	}
	.chart-comparison b {
		color: var(--fore);
		font-weight: 550;
	}
	.network .note {
		margin: 7px 0 13px;
	}
	.connection {
		display: flex;
		justify-content: space-between;
		align-items: center;
		border-top: 1px solid var(--gridline);
		padding: 14px 0 9px;
	}
	.connection span {
		display: grid;
		gap: 3px;
	}
	.connection span:last-child {
		text-align: right;
	}
	.connection b {
		font-size: 17px;
		font-weight: 550;
	}
	.connection small,
	.footnote {
		font-size: 12px;
		color: var(--muted);
	}
	.detail h2 {
		margin-bottom: 12px;
		font-size: 19px;
	}
	table {
		width: 100%;
		border-collapse: collapse;
		font-size: 13px;
		line-height: 1.35;
	}
	th {
		text-align: right;
		font-weight: 500;
	}
	tbody th {
		font-weight: 400;
	}
	th:first-child {
		text-align: left;
	}
	th small {
		color: var(--muted);
		font-size: 11px;
		font-weight: 400;
	}
	td {
		text-align: right;
	}
	th,
	td {
		padding: 6px 2px 6px 4px;
	}
	thead th {
		color: var(--quiet);
		font-size: 11px;
		padding-top: 0;
	}
	tbody tr {
		border-top: 1px solid var(--gridline);
	}
	.sources {
		margin-top: 20px;
		border-top: 1px solid var(--line);
		padding: 14px 0 0;
	}
	.sources p {
		max-width: 850px;
		margin-top: 8px;
	}
	.sources a {
		color: var(--water);
		text-underline-offset: 2px;
	}
	@media (min-width: 1500px) {
		.intro {
			padding-top: 40px;
			padding-bottom: 29px;
		}
		.chart-block,
		.network,
		.detail {
			padding: 20px 24px;
		}
	}
	@media (max-width: 1000px) {
		.wrap {
			width: calc(100% - 36px);
		}
		.main-fields {
			gap: 10px;
			grid-template-columns: 1fr 1fr 1.65fr auto;
		}
		.run {
			padding: 0 11px;
			gap: 6px;
		}
		.results,
		.tables {
			grid-template-columns: minmax(0, 1.25fr) minmax(0, 1fr);
		}
		.chart-block,
		.network,
		.detail {
			padding: 14px;
		}
		.presets button {
			padding: 0 6px;
		}
	}
	@media (max-width: 760px) {
		.intro {
			padding: 22px 0 16px;
		}
		.intro p {
			font-size: 14px;
		}
		.model-label {
			display: none;
		}
		.main-fields {
			grid-template-columns: 1fr 1fr;
			gap: 9px 12px;
		}
		.load-field {
			grid-column: 1;
		}
		.run {
			align-self: end;
			justify-self: end;
		}
		.results,
		.tables {
			grid-template-columns: 1fr;
		}
		.assumption-inputs {
			grid-template-columns: 1fr 1fr;
		}
		.assumption-inputs p {
			grid-column: 1 / -1;
		}
		.hour-panel {
			gap: 10px;
		}
	}
	@media (max-width: 480px) {
		.wrap {
			width: calc(100% - 24px);
		}
		.main-fields {
			padding: 12px;
		}
		.load-field {
			gap: 4px;
		}
		.load-field label {
			min-width: 52px;
		}
		.presets button {
			height: 33px;
			padding: 0 4px;
			font-size: 11px;
		}
		.run {
			font-size: 13px;
		}
		.assumptions {
			padding: 7px 12px;
		}
		.assumptions summary span {
			font-size: 11px;
			margin-left: 3px;
		}
		.run-status {
			font-size: 11px;
		}
		.hour-panel {
			grid-template-columns: 1fr;
			gap: 4px;
		}
		.hour-panel > div:first-child {
			justify-content: space-between;
		}
		.chart-block,
		.network,
		.detail {
			padding: 13px;
		}
		.chart-comparison {
			font-size: 11px;
		}
		.tables table {
			font-size: 12px;
		}
		.intro {
			padding-top: 18px;
		}
		.metric strong {
			font-size: 25px;
		}
	}
</style>
