<script lang="ts">
	import { onMount, tick } from 'svelte';
	import { errorCode } from '@tellegen/engine';
	import {
		regions,
		defaultSettings,
		loadComparison,
		summarize,
		breakEven
	} from '#lib/studies/water-visible.js';
	import WaterFlow from './WaterFlow.svelte';
	import NetworkDetails from './NetworkDetails.svelte';
	import GridMap from './GridMap.svelte';
	import PriceSparkline from './PriceSparkline.svelte';
	import { amount, cubic, usd, timeLabel } from './format';
	import { signed } from './cartography';

	type Comparison = Awaited<ReturnType<typeof loadComparison>>;
	type Option = keyof Comparison;
	type Settings = ReturnType<typeof defaultSettings>;
	const options: Option[] = ['wet', 'dry', 'supply'];
	const optionNames: Record<Option, string> = {
		wet: 'Conventional cooling',
		dry: 'Dry cooling',
		supply: 'Dedicated supply'
	};
	const icons: Record<Option, string> = {
		wet: 'M13 3C10 8 5 12 5 16a8 8 0 0 0 16 0c0-4-5-9-8-13Zm-4 13a4 4 0 0 0 4 4',
		dry: 'M3 8h13c5 0 5-6 1-6M2 13h17c5 0 5 7 0 7M4 18h7c4 0 4 5 1 5',
		supply: 'M2 19h22M5 19v-8l6 3v-3l6 3V5h4v14M3 5q3-3 6 0t6 0'
	};
	const regionId = 'abu-dhabi';
	const region = regions[regionId];
	let siteId = $state('abu-dhabi-city');
	let selection = $state<Option>('wet');
	let settings = $state<Settings>(defaultSettings(regionId));
	let draft = $state<Settings>(defaultSettings(regionId));
	let comparison = $state.raw<Comparison | null>(null);
	let loadingText = $state('Loading 24 hourly cases…');
	let failure = $state('');
	let baselineFailure = $state<'infeasible' | 'nonconvergence' | undefined>();
	let hour = $state(0);
	let showDetails = $state(false);
	let drill = $state<HTMLElement>();
	let settingsPanel = $state<HTMLDetailsElement>();
	let fullscreen = $state(false);
	let fullMessage = $state('');
	let controller: AbortController | undefined;
	const site = $derived(region.sites.find((s) => s.id === siteId) ?? region.sites[0]);
	const result = $derived(comparison?.[selection]);
	const electricity = $derived(result?.hours[hour]);
	const summaries = $derived(
		comparison
			? {
					wet: summarize(comparison.wet),
					dry: summarize(comparison.dry),
					supply: summarize(comparison.supply)
				}
			: null
	);
	const active = $derived(summaries?.[selection]);
	const partialComparison = $derived(
		summaries && Object.values(summaries).some((s) => s.dispatchCostUsd === null)
	);
	const headline = $derived.by(() => {
		const alternatives = comparison;
		if (!alternatives || !summaries)
			return 'Compare public water use and grid cost for the same computing load.';
		const coolingOptions = ['wet', 'dry'] as const;
		const gridLimited = coolingOptions.filter((o) => summaries[o].infeasibleHours > 0);
		const unresolved = coolingOptions.filter((o) => summaries[o].nonconvergedHours > 0);
		const waterLimited = coolingOptions.filter((o) =>
			alternatives[o].hours.some((h) => h.conditional)
		);
		const names = (modes: ReadonlyArray<'wet' | 'dry'>) =>
			modes.length === 2 ? 'both cooling systems' : optionNames[modes[0]].toLowerCase();
		const limits: string[] = [];
		if (gridLimited.length)
			limits.push(
				'the grid cannot power ' +
					(gridLimited.length === 2 ? 'either cooling system' : names(gridLimited)) +
					' at full load all day'
			);
		if (unresolved.length)
			limits.push('the grid solver did not converge in some hours with ' + names(unresolved));
		if (waterLimited.length) limits.push('water supply falls short for ' + names(waterLimited));
		if (limits.length) return 'In ' + site.name + ', ' + limits.join(' and ') + '.';

		const saved = summaries.wet.municipalM3 - summaries.dry.municipalM3;
		const extraPower = alternatives.dry.facilityMw - alternatives.wet.facilityMw;
		const quantity = (v: number) =>
			Math.abs(v) < 0.001
				? 'less than 0.001'
				: Math.abs(v).toLocaleString('en-US', { maximumFractionDigits: 3 });
		const water =
			Math.abs(saved) < 1e-9
				? 'uses the same amount of municipal cooling water'
				: saved > 0
					? 'saves ' + quantity(saved) + ' m³ of municipal water per day'
					: 'uses ' + quantity(saved) + ' m³ more municipal water per day';
		const power =
			Math.abs(extraPower) < 1e-9
				? 'draws the same power'
				: 'draws ' + quantity(extraPower) + ' MW ' + (extraPower > 0 ? 'more' : 'less') + ' power';
		return 'In ' + site.name + ', dry cooling ' + water + ' and ' + power + '.';
	});
	const baselines = $derived.by(() => {
		if (!result) return null;
		return {
			shortfall: result.hours.reduce(
				(sum, h) =>
					sum + Math.max(0, h.baseline.municipalRequestedM3 - h.baseline.municipalDeliveredM3),
				0
			),
			lowPressure: result.hours.filter(
				(h) =>
					h.baseline.minimumCustomerPressureM !== null && h.baseline.minimumCustomerPressureM < 20
			).length,
			tankM3: result.hours[23].baseline.tankEndM3,
			cost: result.hours.reduce((sum, h) => sum + h.baselineCostUsd, 0)
		};
	});
	const condition = $derived(result?.hours.filter((h) => h.conditional) ?? []);
	const infeasible = $derived(
		result?.hours.filter((h) => h.lmp === null && h.dispatchFailure !== 'nonconvergence') ?? []
	);
	const nonconverged = $derived(
		result?.hours.filter((h) => h.lmp === null && h.dispatchFailure === 'nonconvergence') ?? []
	);
	const availablePrices = $derived(result?.hours.filter((h) => h.lmp !== null).length ?? 0);
	const economics = $derived(
		comparison
			? [
					{ id: 'dry', label: 'Dry cooling', ...breakEven(comparison.wet, comparison.dry) },
					{
						id: 'supply',
						label: region.sourceLabel,
						...breakEven(comparison.wet, comparison.supply)
					}
				]
			: []
	);
	const metrics = $derived.by(() => {
		if (!summaries || !baselines) return [];
		type Totals = ReturnType<typeof summarize>;
		const row = (label: string, unit: string, read: (s: Totals) => string) => ({
			label,
			unit,
			values: options.map((o) => read(summaries![o]))
		});
		const baseCost = baselines.cost;
		return [
			row('Municipal water for cooling', 'm³', (s) => cubic(s.municipalM3)),
			row(region.sourceLabel + ' for cooling', 'm³', (s) => cubic(s.dedicatedM3)),
			row('Cooling water unmet', 'm³', (s) => cubic(s.unmetCoolingM3)),
			row('Existing customer shortfall', 'm³', (s) => cubic(s.customerShortfallM3)),
			row('Customer pressure below 20 m', 'hours', (s) => amount(s.lowPressureHours)),
			row('Ending tank storage', 'm³', (s) => cubic(s.tankEndM3)),
			row('Facility electricity', 'MWh', (s) => amount(s.facilityMwh, 1)),
			row('Dedicated supply electricity', 'kWh', (s) => amount(s.supplyKwh, 1)),
			row('Extra grid dispatch cost¹', 'USD', (s) =>
				s.dispatchCostUsd === null
					? s.infeasibleHours && s.nonconvergedHours
						? 'Unavailable'
						: s.infeasibleHours
							? 'Infeasible'
							: 'Did not converge'
					: usd(s.dispatchCostUsd - baseCost, 2)
			),
			...(partialComparison
				? [
						row('Dispatch infeasible', 'hours', (s) => amount(s.infeasibleHours)),
						row('Grid solver did not converge', 'hours', (s) => amount(s.nonconvergedHours))
					]
				: [])
		];
	});
	const optionNote = (o: Option) =>
		o === 'wet'
			? 'Evaporative · municipal water'
			: o === 'dry'
				? 'Air-cooled · no cooling water'
				: region.sourceLabel + ' + municipal backup';
	async function run() {
		controller?.abort();
		const signal = (controller = new AbortController()).signal;
		comparison = null;
		failure = '';
		baselineFailure = undefined;
		loadingText = 'Loading 24 hourly cases…';
		try {
			const entry = await loadComparison(regionId, siteId, { ...settings }, signal, (text) => {
				if (!signal.aborted) loadingText = text;
			});
			if (!signal.aborted) comparison = entry;
		} catch (e) {
			if (!signal.aborted) {
				failure = e instanceof Error ? e.message : String(e);
				const code = errorCode(e);
				if (
					code === 'not_converged' ||
					/nonconvergen|did not converge|failed to converge|not_converged/i.test(failure)
				)
					baselineFailure = 'nonconvergence';
				else if (code === 'infeasible' || /infeasible|no feasible dispatch/i.test(failure))
					baselineFailure = 'infeasible';
			}
		}
	}
	function changeSite(id: string) {
		if (id !== siteId) {
			siteId = id;
			void run();
		}
	}
	function preset(mw: number) {
		if (settings.itMw !== mw) {
			settings = { ...settings, itMw: mw };
			draft = { ...settings };
			void run();
		}
	}
	function applySettings() {
		settings = { ...draft };
		if (settingsPanel) settingsPanel.open = false;
		void run();
	}
	async function openNetworks(at?: number) {
		if (at !== undefined) hour = at;
		showDetails = true;
		await tick();
		drill?.scrollIntoView({ behavior: 'instant', block: 'start' });
	}
	async function toggleFullscreen() {
		fullMessage = '';
		try {
			if (document.fullscreenElement) await document.exitFullscreen();
			else await document.documentElement.requestFullscreen();
		} catch {
			fullMessage = 'This browser could not enter full screen. Use its View menu to present.';
		}
	}
	onMount(() => {
		void run();
		return () => controller?.abort();
	});
</script>

<svelte:head>
	<title>Water Made Visible · UAE data-center cooling · Tellegen</title><meta
		name="description"
		content="Compare cooling water, municipal service and electricity costs for data centers in Abu Dhabi City and Musaffah."
	/>
</svelte:head>
<svelte:document onfullscreenchange={() => (fullscreen = Boolean(document.fullscreenElement))} />

<main class="study">
	<nav class="topbar" aria-label="Study navigation">
		<div class="bar-inner">
			<a class="brand" href="/">
				<img src="/favicon.svg" alt="" width="25" height="25" />tellegen
			</a><span class="brand-divider"></span><span class="workspace">Abu Dhabi workshop</span>
			<div class="nav-actions">
				<a href="/">Reference app <span>↗</span></a><a
					class="slides-link"
					href="/water-visible/slides/index.html"
					data-testid="workshop-slides"
					data-sveltekit-reload
				>
					Workshop slides <span>↗</span>
				</a>
				<button
					type="button"
					class="fullscreen"
					data-testid="fullscreen"
					onclick={toggleFullscreen}
					aria-pressed={fullscreen}
				>
					<svg
						viewBox="0 0 20 20"
						fill="none"
						stroke="currentColor"
						stroke-width="1.4"
						aria-hidden="true"
					>
						<path d="M7 3H3v4m10-4h4v4M3 13v4h4m10-4v4h-4" />
					</svg>{fullscreen ? 'Exit full screen' : 'Full screen'}
				</button>
			</div>
		</div>
	</nav>
	<div class="content">
		{#if fullMessage}<p role="status">{fullMessage}</p>{/if}
		<header class="mast">
			<div>
				<div class="kicker">
					<span class="linked-icon" aria-hidden="true">⌁</span> Water Made Visible
				</div>
				<h1>Data-center cooling in Abu Dhabi</h1>
				<p data-testid="comparison-headline">{headline}</p>
			</div>
		</header>
		<aside class="provenance" data-testid="model-provenance" aria-label="Model provenance">
			<span class="provenance-title">Model provenance</span>
			<span><b>Grid geography</b> High-fidelity MapToGrid · OpenStreetMap and inferred links</span>
			<span><b>Grid economics</b> Modeled prices from inferred operating parameters</span>
			<span><b>Illustrative peak</b> 7.915 GW · half the EWEC August profile</span>
			<span><b>Water service</b> Hypothetical municipal benchmark</span>
		</aside>
		<div class="scenario">
			<label class="site-select">
				Facility site <select
					value={siteId}
					data-testid="site-select"
					onchange={(e) => changeSite(e.currentTarget.value)}
				>
					{#each region.sites as s (s.id)}<option value={s.id}>{s.name}</option>{/each}
				</select>
			</label>
			<div class="load" role="group" aria-label="IT load presets">
				<b>IT load</b>
				<div>
					{#each [50, 320] as mw (mw)}<button
							type="button"
							data-testid={'load-' + mw}
							aria-label={mw === 320 ? '320 MW stress case' : '50 MW IT load'}
							aria-pressed={settings.itMw === mw}
							onclick={() => preset(mw)}
						>
							{mw} MW{mw === 320 ? ' stress' : ''}
						</button>{/each}{#if ![50, 320].includes(settings.itMw)}<span>
							{amount(settings.itMw, 1)} MW
						</span>{/if}
				</div>
			</div>
			<details class="settings" bind:this={settingsPanel}>
				<summary>Model assumptions <span aria-hidden="true">⌄</span></summary>
				<form
					onsubmit={(e) => {
						e.preventDefault();
						applySettings();
					}}
				>
					<div class="settings-head">
						<h2>Model assumptions</h2>
						<span>Applies to all alternatives</span>
					</div>
					<label>
						IT load <small>MW</small><input
							type="number"
							min="0"
							step="any"
							required
							bind:value={draft.itMw}
						/>
					</label>
					<label>
						Evaporative PUE<input
							type="number"
							min="1"
							step="any"
							required
							bind:value={draft.wetPue}
						/>
					</label>
					<label>
						Dry PUE<input type="number" min="1" step="any" required bind:value={draft.dryPue} />
					</label>
					<label>
						Evaporative water use <small>L/kWh IT</small><input
							type="number"
							min="0"
							step="any"
							required
							bind:value={draft.wue}
						/>
					</label>
					<label>
						Dedicated capacity <small>m³/day</small><input
							type="number"
							min="0"
							step="any"
							required
							bind:value={draft.capacityM3Day}
						/>
					</label>
					<label>
						Supply intensity <small>kWh/m³</small><input
							type="number"
							min="0"
							step="any"
							required
							bind:value={draft.supplyKwhM3}
						/>
					</label>
					<div class="form-end">
						<button
							type="button"
							onclick={() => (draft = { ...defaultSettings(regionId), itMw: settings.itMw })}
						>
							Restore defaults
						</button><button class="apply" type="submit">Apply assumptions</button>
					</div>
				</form>
			</details>
			<span class="status" data-testid="solve-status" role="status">
				<i class={[{ busy: !comparison && !failure, error: failure }]}></i>{failure
					? 'Model unavailable'
					: comparison
						? partialComparison
							? '24 water hours · ' + availablePrices + '/24 grid prices for this option'
							: '24 hours solved'
						: loadingText}
			</span>
		</div>
		<div class="options" aria-label="Cooling and water supply" role="group">
			{#each options as o (o)}<button
					class={['option', o]}
					type="button"
					data-testid={'option-' + o}
					aria-pressed={selection === o}
					onclick={() => (selection = o)}
				>
					<span class="option-icon">
						<svg
							viewBox="0 0 26 26"
							fill="none"
							stroke="currentColor"
							stroke-width="1.6"
							stroke-linecap="round"
							stroke-linejoin="round"
							aria-hidden="true"
						>
							<path d={icons[o]} />
						</svg>
					</span>
					<span>
						<strong>{optionNames[o]}</strong><small>{optionNote(o)}</small>{#if summaries}<span
								class="option-total"
							>
								{cubic(summaries[o].municipalM3)} m³ <span>municipal cooling / day</span>
							</span>{/if}
					</span><i class="radio" aria-hidden="true"></i>
				</button>{/each}
		</div>
		{#if failure}<div
				class="alert"
				role="alert"
				data-testid={baselineFailure ? 'baseline-' + baselineFailure : 'study-error'}
			>
				<strong>
					{baselineFailure === 'infeasible'
						? 'Baseline grid dispatch infeasible'
						: baselineFailure === 'nonconvergence'
							? 'Baseline grid solver did not converge'
							: 'Comparison unavailable'}
				</strong>
				{#if baselineFailure === 'nonconvergence'}<p>
						The solver could not establish the baseline dispatch. Its electricity price and
						energy-cost break-even are unavailable.
					</p>{:else if baselineFailure === 'infeasible'}<p>
						The grid cannot serve the background load before the data center is added. There is no
						baseline electricity price or energy-cost break-even for this run.
					</p>{/if}
				<p>{failure}</p>
				<button type="button" onclick={run}>Retry comparison</button>
			</div>
			{#if baselineFailure}<section class="fallback-map">
					<h2>UAE transmission geography</h2>
					<GridMap
						{siteId}
						onSite={changeSite}
						prices={null}
						dispatchFailure={baselineFailure}
						baseline={undefined}
						busIds={[]}
						{hour}
					/>
				</section>{/if}
		{:else if comparison && active && result && baselines}
			<div class="context-line">
				<span data-testid="active-scenario">
					<b>{site.name}</b> · {optionNames[selection]} · {amount(
						settings.itMw,
						settings.itMw % 1 ? 1 : 0
					)} MW IT
				</span><span>{region.gridLabel} · {region.dayLabel}</span>
			</div>
			<div class="overview">
				<WaterFlow
					{result}
					sourceLabel={region.sourceLabel}
					siteName={site.name}
					optionLabel={optionNames[selection]}
				/>
				<section class="service">
					<div class="service-heading">
						<span class="eyebrow">Public water service</span>
						<h2>Customers &amp; storage</h2>
					</div>
					<div class="service-row">
						<div>
							<b>Unmet customer water</b><small>
								{cubic(baselines.shortfall)} m³ without facility
							</small>
						</div>
						<strong data-testid="customer-shortfall">
							{cubic(active.customerShortfallM3)} <small>m³</small>
						</strong>
					</div>
					<div class="service-row">
						<div>
							<b>Low-pressure hours</b><small>
								Below 20 m · {baselines.lowPressure} h without facility
							</small>
						</div>
						<strong data-testid="pressure-hours">
							{active.lowPressureHours} <small>/ 24</small>
						</strong>
					</div>
					<div class="service-row">
						<div>
							<b>Ending tank storage</b><small>
								Start {cubic(active.tankStartM3)} · no-facility end {cubic(baselines.tankM3)} m³
							</small>
						</div>
						<strong data-testid="tank-ending">{cubic(active.tankEndM3)} <small>m³</small></strong>
					</div>
				</section>
			</div>
			{#if electricity}<button
					class="power-readout"
					type="button"
					onclick={() => openNetworks()}
					data-testid="electricity-summary"
				>
					<span class="power-title">
						<svg viewBox="0 0 18 18" aria-hidden="true">
							<path d="m10 1-7 10h5l-1 6 8-11h-5z" fill="currentColor" />
						</svg>
						Grid at {timeLabel(hour)}
					</span>
					<span><b>{amount(result.facilityMw, 1)} MW</b> facility demand</span>
					<span>
						{#if electricity.lmp === null}<b>
								{electricity.dispatchFailure === 'nonconvergence'
									? 'Grid solver did not converge'
									: 'Dispatch infeasible'}
							</b> · no site LMP{:else}Modeled site LMP <b>
								{usd(electricity.baselineLmp, 3)} → {usd(electricity.lmp, 3)}
							</b>
							<span class="price-delta">
								({signed(electricity.lmp - electricity.baselineLmp)} $/MWh)
							</span>{electricity.conditional ? ' · conditional' : ''}{/if}
					</span>
					<PriceSparkline hours={result.hours} {hour} />
					<span class="power-link">Inspect hourly networks ↓</span>
				</button>{/if}
			{#if infeasible.length}<div class="alert" data-testid="grid-infeasible">
					<div>
						<strong>
							Grid dispatch infeasible in {infeasible.length}
							{infeasible.length === 1 ? 'hour' : 'hours'}.
						</strong> Full IT load has no feasible price in those hours. Water delivery assumes electricity
						is available.
					</div>
					<button type="button" onclick={() => openNetworks(infeasible[0].hour)}>
						View {timeLabel(infeasible[0].hour)} ↓
					</button>
				</div>{/if}
			{#if nonconverged.length}<div class="alert" data-testid="grid-nonconvergence">
					<div>
						<strong>
							The grid solver did not converge in {nonconverged.length}
							{nonconverged.length === 1 ? 'hour' : 'hours'}.
						</strong>
						The model returns water results for those hours. Grid prices and dispatch costs are unavailable,
						and electrical feasibility is undetermined.
					</div>
					<button type="button" onclick={() => openNetworks(nonconverged[0].hour)}>
						View {timeLabel(nonconverged[0].hour)} ↓
					</button>
				</div>{/if}
			{#if condition.length}<div class="alert" data-testid="conditional-notice">
					<div>
						<strong>{cubic(active.unmetCoolingM3)} m³ of cooling water unmet.</strong> Available
						full-load LMPs are conditional during {condition.length}
						{condition.length === 1 ? 'hour' : 'hours'}.
					</div>
					<button type="button" onclick={() => openNetworks(condition[0].hour)}>
						View {timeLabel(condition[0].hour)} ↓
					</button>
				</div>{/if}
			<section class="alternatives">
				<div class="section-head">
					<div>
						<span class="eyebrow">24-hour comparison</span>
						<h2>Three ways to cool {amount(settings.itMw, settings.itMw % 1 ? 1 : 0)} MW of IT</h2>
					</div>
					<span>{site.name} · Same operating day</span>
				</div>
				<div class="comparison-scroll" data-testid="comparison-table">
					<table>
						<thead>
							<tr>
								<th scope="col">Daily outcome</th>{#each options as o (o)}<th
										scope="col"
										class={{ chosen: o === selection }}
									>
										<button
											type="button"
											aria-pressed={o === selection}
											onclick={() => (selection = o)}
										>
											{optionNames[o]}<small>
												{o === 'supply'
													? region.sourceLabel
													: o === 'dry'
														? 'Air cooled'
														: 'Municipal water'}
											</small>
										</button>
									</th>{/each}
							</tr>
						</thead>
						<tbody>
							{#each metrics as row (row.label)}<tr>
									<th scope="row">
										{row.label} <small>{row.unit}</small>
									</th>{#each options as o, i (o)}<td class={{ chosen: o === selection }}>
											{row.values[i]}
										</td>{/each}
								</tr>{/each}
						</tbody>
					</table>
				</div>
				<p class="footnote">
					¹ Daily system dispatch cost above the no-facility case. Different ending tank volumes
					carry water into the next day.
				</p>
			</section>
			<section class="economics" data-testid="break-even">
				<div class="section-head">
					<div>
						<span class="eyebrow">Energy-only break-even</span>
						<h2>Cost per cubic meter of municipal water avoided</h2>
					</div>
				</div>
				<div class="thresholds">
					{#each economics as e (e.id)}<article data-testid={'break-even-' + e.id}>
							<header>
								<h3>{e.label}</h3>
								<span>vs. conventional</span>
							</header>
							{#if e.kind === 'unavailable'}<strong class="unavailable">Unavailable</strong>
								<p>{e.reason}</p>
							{:else if e.kind === 'savings'}<strong>
									{usd(Math.abs(e.value ?? 0), 3)} <small>/ m³ saved</small>
								</strong>
								<p>Dispatch costs fall while municipal cooling water use falls.</p>
							{:else}<strong>{usd(e.value, 3)} <small>/ m³</small></strong>
								<p>Value per avoided cubic meter needed to cover added electricity cost.</p>{/if}
							<div class="equation">
								<span>Change in dispatch cost <b>{usd(e.costDeltaUsd, 2)}</b></span><i
									aria-hidden="true"
								>
									÷
								</i><span>Municipal water avoided <b>{cubic(e.avoidedM3)} m³</b></span>
							</div>
						</article>{/each}
				</div>
				<p class="footnote">
					The numerator uses total system dispatch cost over the modeled day. Retail bills, capital
					costs, fixed operating costs and the future value of stored water are outside this
					calculation.
				</p>
			</section>
			<section class="drill" bind:this={drill} id="hourly-networks">
				<button
					class="drill-toggle"
					type="button"
					data-testid="network-toggle"
					aria-expanded={showDetails}
					aria-controls="network-panel"
					onclick={() => (showDetails = !showDetails)}
				>
					<span>
						<span class="eyebrow">Hourly drilldown</span><strong>
							Power grid &amp; water pressure
						</strong>
					</span><span class="expand">
						{showDetails ? 'Close' : 'Explore networks'} <i>{showDetails ? '−' : '+'}</i>
					</span>
				</button>
				<div id="network-panel">
					{#if showDetails}<NetworkDetails
							{siteId}
							optionLabel={optionNames[selection]}
							{result}
							{hour}
							onHour={(h) => (hour = h)}
							onSite={changeSite}
						/>{/if}
				</div>
			</section>
		{:else}<div class="pending" aria-busy="true">
				<div class="loader"></div>
				<h2>Preparing the water balance</h2>
				<p>{loadingText}</p>
			</div>{/if}
		<details class="sources">
			<summary>Model, assumptions and sources</summary>
			<p>
				Each hour uses the same regional electricity demand, generator availability and costs for
				the baseline and all three cooling choices. The DC optimal power flow returns each bus’s
				locational marginal price (LMP) and system dispatch cost. Facility power equals IT load ×
				PUE. Pumping and water production add their change in electricity demand.
			</p>
			<p>
				EPANET models pressure-dependent service, pump controls and tank storage in a hypothetical
				municipal water system. A customer junction needs 20 m of pressure for full modeled
				delivery. Dedicated supply goes straight to the data center up to its capacity, with the
				municipal network meeting the remainder when pressure permits.
			</p>
			<p>
				MapToGrid used its highest fidelity and density settings with a 33 kV floor. The national
				model has 452 buses and 1,127 branches, including inferred interconnections and
				reinforcements alongside the OpenStreetMap geometry. Generator and branch operating
				parameters are inferred.
			</p>
			<p>
				The workshop applies half of each EWEC August-average hourly demand to the full UAE
				topology, giving an illustrative peak of 7.915 GW. The unscaled 15.83 GW peak and the
				unmodified 26.39 GW MapToGrid snapshot both exceed this model’s feasible DC dispatch. The
				facility sites, municipal water network and cooling assumptions are hypothetical.
			</p>
			<a href="/examples/water-visible/README.md">Data, methods and attribution ↗</a>
		</details>
	</div>
</main>

<style>
	.study {
		--edge: #ccdad1;
		--ink: #163832;
		--muted: #52665c;
		--font-sans: 'IBM Plex Sans Variable', 'IBM Plex Sans', Arial, sans-serif;
		--accent: #145d51;
		min-height: 100dvh;
		background: #f4f6f1;
		color: var(--ink);
		font: 15px/1.42 var(--font-sans);
		font-variant-numeric: tabular-nums;
		color-scheme: light;
	}
	.study :global(*) {
		box-sizing: border-box;
	}
	.study button,
	.study input,
	.study select {
		font: inherit;
	}
	.study button,
	.study summary,
	.study select {
		cursor: pointer;
	}
	.study :global(:focus-visible) {
		outline: 3px solid #1761a7;
		outline-offset: 3px;
	}
	h1,
	h2,
	h3,
	p {
		margin: 0;
	}
	button {
		color: inherit;
	}
	a {
		color: #155b50;
	}
	.topbar {
		background: #163b36;
		color: #eaf4ed;
	}
	.bar-inner,
	.content {
		max-width: 1500px;
		margin: auto;
		padding-left: clamp(16px, 3.2vw, 52px);
		padding-right: clamp(16px, 3.2vw, 52px);
	}
	.bar-inner {
		min-height: 45px;
		display: flex;
		align-items: center;
		gap: 12px;
	}
	.brand {
		display: flex;
		align-items: center;
		gap: 6px;
		color: #fff;
		text-decoration: none;
		letter-spacing: -0.065em;
		font-weight: 650;
		font-size: 22px;
	}
	.brand img {
		border-radius: 4px;
	}
	.brand-divider {
		width: 1px;
		height: 17px;
		background: #58776e;
	}
	.workspace {
		font-size: 13px;
		font-weight: 500;
	}
	.nav-actions {
		margin-left: auto;
		display: flex;
		align-items: center;
		gap: 19px;
	}
	.nav-actions a {
		color: #d5e7dc;
		text-decoration: none;
		font-size: 12px;
	}
	.nav-actions a span {
		margin-left: 4px;
	}
	.fullscreen {
		display: flex;
		align-items: center;
		gap: 6px;
		border: 1px solid #719186;
		border-radius: 5px;
		padding: 4px 8px;
		color: white;
		background: #234b42 !important;
		font-size: 12px !important;
	}
	.fullscreen svg {
		width: 16px;
		height: 16px;
	}
	.content {
		padding-bottom: 35px;
	}
	.mast,
	.scenario,
	.context-line,
	.section-head,
	.service-row,
	.form-end,
	.settings-head,
	.thresholds header,
	.equation,
	.drill-toggle,
	.alert {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: 12px;
	}
	.mast {
		padding: 21px 0 15px;
	}
	.kicker,
	.eyebrow {
		font-size: 11px;
		letter-spacing: 0.12em;
		text-transform: uppercase;
		color: #2b6758;
		font-weight: 680;
	}
	.kicker {
		display: flex;
		align-items: center;
		gap: 7px;
	}
	.linked-icon {
		font-size: 18px;
		line-height: 12px;
		color: #167e6b;
	}
	.mast h1 {
		font-size: clamp(36px, 3.55vw, 54px);
		letter-spacing: -0.063em;
		line-height: 1.05;
		font-weight: 550;
		margin: 5px 0;
	}
	.mast p {
		font-size: clamp(15px, 1.24vw, 19px);
		color: #4f665a;
	}
	.load div {
		display: flex;
		align-items: center;
		border: 1px solid #b7c8bc;
		border-radius: 7px;
		background: #e6ede5;
		padding: 3px;
		gap: 2px;
	}
	.load button {
		background: transparent;
		border: 0;
		border-radius: 4px;
		padding: 6px 14px;
		font-size: 14px;
		font-weight: 550;
		white-space: nowrap;
	}
	.load button[aria-pressed='true'] {
		background: #fff;
		color: #164f43;
		box-shadow: 0 1px 3px #18362e25;
	}
	.scenario {
		position: relative;
		border-block: 1px solid #cad7cc;
		padding: 8px 0;
		justify-content: flex-start;
		gap: 12px 23px;
		min-height: 51px;
	}
	.site-select,
	.load {
		display: flex;
		align-items: center;
		gap: 8px;
		font-size: 13px;
		font-weight: 550;
	}
	.site-select select {
		border: 1px solid #aec1b4;
		border-radius: 5px;
		background: #fff;
		padding: 5px 23px 5px 8px;
		color: var(--ink);
		font-size: 14px;
	}
	.load div {
		padding: 2px;
	}
	.load button {
		font-size: 13px;
		padding: 4px 9px;
	}
	.load span {
		padding: 1px 7px;
	}
	.settings summary,
	.sources summary {
		font-size: 13px;
		font-weight: 550;
		list-style: none;
	}
	.settings summary::-webkit-details-marker,
	.sources summary::-webkit-details-marker {
		display: none;
	}
	.settings summary span {
		padding-left: 3px;
	}
	.settings form {
		position: absolute;
		z-index: 5;
		right: 0;
		top: calc(100% - 2px);
		width: min(100%, 580px);
		background: #fff;
		border: 1px solid #a7bcae;
		border-radius: 8px;
		box-shadow: 0 8px 23px #17352925;
		padding: 16px;
		display: grid;
		grid-template-columns: repeat(3, minmax(0, 1fr));
		gap: 10px;
	}
	.settings-head,
	.form-end {
		grid-column: 1/-1;
	}
	.settings-head h2 {
		font-size: 18px;
	}
	.settings-head span,
	.settings small {
		font-size: 12px;
		color: #506558;
	}
	.settings label {
		font-size: 12px;
		font-weight: 580;
		display: block;
	}
	.settings input {
		width: 100%;
		display: block;
		border-radius: 4px;
		border: 1px solid #aebeb2;
		padding: 5px 7px;
		background: white;
		color: var(--ink);
	}
	.form-end button,
	.alert button {
		font-size: 13px;
		padding: 5px 9px;
		border: 1px solid #acbfb1;
		background: #fff;
		border-radius: 4px;
	}
	.form-end .apply {
		background: #245e4b;
		color: white;
	}
	.status {
		margin-left: auto;
		display: flex;
		align-items: center;
		gap: 6px;
		font-size: 12px;
		color: #426351;
	}
	.status i {
		width: 7px;
		height: 7px;
		border-radius: 100%;
		background: #237b56;
	}
	.status .busy {
		background: #ba7c20;
	}
	.status .error {
		background: #a54227;
	}
	.options {
		display: grid;
		grid-template-columns: repeat(3, minmax(0, 1fr));
		gap: 10px;
		margin: 14px 0 0;
	}
	.option {
		width: 100%;
		display: flex;
		align-items: center;
		gap: 11px;
		background: #fff;
		border: 1px solid var(--edge);
		border-radius: 9px;
		padding: 11px 14px;
		text-align: left;
	}
	.option:hover {
		border-color: #719b85;
	}
	.option[aria-pressed='true'] {
		border-color: #2c7162;
		box-shadow: inset 0 0 0 1px #2c7162;
		background: #e5f1e9;
	}
	.option-icon {
		width: 35px;
		height: 35px;
		display: grid;
		place-items: center;
		flex: none;
		color: #14675c;
		background: #e2eee8;
		border-radius: 8px;
	}
	.option-icon svg {
		width: 23px;
		height: 23px;
	}
	.option.dry .option-icon {
		background: #f2eadc;
		color: #856030;
	}
	.option.supply .option-icon {
		background: #e6eaf6;
		color: #4d628a;
	}
	.option strong,
	.option small {
		display: block;
	}
	.option strong {
		font-weight: 610;
		font-size: clamp(15px, 1.35vw, 20px);
		letter-spacing: -0.025em;
	}
	.option small {
		color: #53665c;
		font-size: 12px;
	}
	.radio {
		margin-left: auto;
		flex: none;
		display: block;
		width: 14px;
		height: 14px;
		border: 1.5px solid #a3b4a9;
		border-radius: 50%;
	}
	.option[aria-pressed='true'] .radio {
		background: #1c6858;
		border: 3px solid white;
		box-shadow: 0 0 0 1.5px #327260;
	}
	.context-line {
		margin: 13px 1px 7px;
		font-size: 12px;
		color: #53695e;
	}
	.context-line b {
		color: var(--ink);
	}
	.overview {
		display: grid;
		grid-template-columns: minmax(0, 1.82fr) minmax(270px, 1fr);
		gap: 12px;
	}
	.service {
		background: #163e35;
		color: #f2f8f1;
		border: 1px solid #234c42;
		border-radius: 12px;
		padding: 16px 20px 10px;
		display: flex;
		flex-direction: column;
	}
	.service .eyebrow {
		color: #a8d5bc;
	}
	.service h2,
	.section-head h2,
	.drill-toggle strong {
		font-size: clamp(22px, 2vw, 29px);
		font-weight: 550;
		letter-spacing: -0.045em;
		line-height: 1.16;
		margin: 3px 0 0;
	}
	.service-row {
		padding: 10px 0;
		border-bottom: 1px solid #426557;
		gap: 8px;
		flex: 1;
	}
	.service-row b,
	.service-row div small {
		display: block;
	}
	.service-row b {
		font-size: 14px;
		font-weight: 550;
	}
	.service-row small {
		color: #bad2c1;
		font-size: 12px;
		font-weight: 430;
	}
	.service-row strong {
		font-size: clamp(20px, 1.9vw, 29px);
		letter-spacing: -0.045em;
		font-weight: 520;
		white-space: nowrap;
	}
	.service-row strong small {
		font-size: 13px;
		letter-spacing: 0;
	}
	.alert {
		background: #fbeddc;
		border: 1px solid #d4af89;
		color: #713c20;
		border-radius: 7px;
		padding: 9px 12px;
		font-size: 14px;
		margin-top: 8px;
	}
	.alert button {
		white-space: nowrap;
		background: #fff7eb;
		border-color: #bf9c79;
	}
	.alternatives,
	.economics,
	.drill {
		margin-top: 27px;
	}
	.section-head {
		margin-bottom: 11px;
	}
	.section-head > span {
		font-size: 12px;
		color: var(--muted);
	}
	.comparison-scroll {
		overflow-x: auto;
		border: 1px solid var(--edge);
		border-radius: 9px;
		background: white;
	}
	table {
		width: 100%;
		border-collapse: collapse;
		font-size: 14px;
	}
	th,
	td {
		text-align: right;
		padding: 7px 15px;
		border-bottom: 1px solid #dfe7df;
	}
	tr:last-child td,
	tr:last-child th {
		border-bottom: 0;
	}
	th:first-child {
		text-align: left;
		width: 37%;
	}
	thead {
		background: #f0f3ed;
	}
	thead th {
		vertical-align: bottom;
		padding-block: 10px;
	}
	thead button {
		padding: 0;
		border: 0;
		text-align: right;
		background: none;
		font-weight: 580 !important;
	}
	thead button small {
		display: block;
		font-weight: 430;
	}
	table th small {
		font-size: 11px;
		color: #596c60;
		font-weight: 430;
	}
	tbody th {
		font-weight: 500;
	}
	tbody td {
		font-weight: 570;
	}
	.chosen {
		background: #edf5ee;
	}
	thead .chosen {
		background: #dfede2;
	}
	thead th:first-child {
		font-weight: 550;
	}
	.footnote,
	.sources p {
		font-size: 13px;
		color: var(--muted);
		margin-top: 7px;
	}
	.thresholds {
		display: grid;
		grid-template-columns: repeat(2, minmax(0, 1fr));
		gap: 12px;
	}
	.thresholds article {
		border: 1px solid var(--edge);
		background: #fff;
		border-radius: 9px;
		padding: 14px 17px;
	}
	.thresholds h3 {
		font-size: 18px;
		font-weight: 600;
	}
	.thresholds header span {
		font-size: 12px;
		color: var(--muted);
	}
	.thresholds article > strong {
		display: block;
		font-size: 33px;
		line-height: 1.18;
		letter-spacing: -0.05em;
		color: #1c4d40;
		margin: 7px 0;
		font-weight: 560;
	}
	.thresholds article > strong small {
		font-weight: 450;
		font-size: 17px;
		color: #526d5e;
		letter-spacing: 0;
	}
	.thresholds article > .unavailable {
		color: #92512c;
		font-size: 26px;
	}
	.thresholds p {
		font-size: 14px;
		color: #455e50;
	}
	.equation {
		border-top: 1px solid #dce5dc;
		margin-top: 10px;
		padding-top: 8px;
		font-size: 12px;
		color: var(--muted);
		justify-content: flex-start;
		gap: 15px;
	}
	.equation b {
		display: block;
		font-size: 15px;
		color: var(--ink);
		font-weight: 580;
	}
	.equation i {
		font: 20px var(--font-sans);
		color: #667c6b;
	}
	.drill {
		scroll-margin-top: 5px;
		min-width: 0;
	}
	.drill-toggle {
		width: 100%;
		border: 1px solid #abc4b6;
		background: #e4eee6;
		padding: 14px 18px;
		border-radius: 8px;
		text-align: left;
	}
	.drill-toggle strong {
		display: block;
	}
	.expand {
		display: flex;
		align-items: center;
		gap: 12px;
		font-weight: 550;
		font-size: 14px;
	}
	.expand i {
		font: 21px var(--font-sans);
	}
	#network-panel:not(:empty) {
		margin-top: 10px;
	}
	.sources {
		margin-top: 17px;
		border-top: 1px solid #c9d7cb;
		padding: 12px 2px;
	}
	.sources summary:before {
		content: '＋';
		margin-right: 6px;
		font-size: 14px;
	}
	.sources[open] summary:before {
		content: '−';
	}
	.sources a {
		display: inline-block;
		margin-top: 9px;
		font-size: 13px;
	}
	.pending {
		border: 1px solid var(--edge);
		background: #fff;
		padding: 42px;
		border-radius: 10px;
		text-align: center;
		margin-top: 15px;
	}
	.pending p {
		color: #54695d;
	}
	.pending h2 {
		font-size: 23px;
		font-weight: 550;
	}
	.loader {
		margin: 0 auto 10px;
		border: 3px solid #c7d9cd;
		border-top-color: #257260;
		border-radius: 100%;
		width: 28px;
		height: 28px;
		animation: spin 1s linear infinite;
	}
	@keyframes spin {
		to {
			transform: rotate(360deg);
		}
	}
	@media (prefers-reduced-motion: reduce) {
		.loader {
			animation: none;
		}
	}
	@media (min-width: 1650px) {
		.study {
			font-size: 17px;
		}
		.option small,
		.context-line,
		.service-row small,
		.footnote,
		.status,
		.section-head > span {
			font-size: 14px;
		}
		.service-row b,
		table {
			font-size: 16px;
		}
		.service {
			padding: 21px 24px 15px;
		}
	}
	@media (max-width: 950px) {
		.overview {
			grid-template-columns: minmax(0, 1.6fr) minmax(245px, 1fr);
		}
		.service {
			padding: 13px;
		}
		.scenario {
			gap: 10px 13px;
			flex-wrap: wrap;
		}
		.option {
			gap: 7px;
			padding: 10px;
		}
		.option small {
			font-size: 11px;
		}
		.options {
			gap: 7px;
		}
		.status {
			font-size: 11px;
		}
		.service-row b {
			font-size: 13px;
		}
		.service-row {
			padding: 8px 0;
		}
	}
	@media (max-width: 750px) {
		.overview {
			grid-template-columns: minmax(0, 1fr);
		}
		.service {
			display: grid;
			grid-template-columns: repeat(3, minmax(0, 1fr));
			column-gap: 9px;
		}
		.service-heading {
			grid-column: 1/-1;
		}
		.service-row {
			align-self: stretch;
			display: flex;
			flex-direction: column-reverse;
			align-items: flex-start;
			justify-content: flex-end;
			gap: 1px;
		}
		.context-line {
			align-items: start;
			gap: 6px;
		}
		.context-line > span:last-child {
			text-align: right;
		}
		.workspace {
			display: none;
		}
		.brand-divider {
			display: none;
		}
		.option-icon {
			display: none;
		}
		.radio {
			width: 11px;
			height: 11px;
		}
		.mast {
			padding: 15px 0 12px;
		}
		.settings form {
			left: 0;
		}
		.status {
			margin-left: 0;
		}
		.section-head > span {
			display: none;
		}
	}
	@media (max-width: 560px) {
		.content,
		.bar-inner {
			padding-inline: 12px;
		}
		.nav-actions {
			gap: 12px;
		}
		.nav-actions a,
		.fullscreen {
			font-size: 11px !important;
		}
		.mast {
			align-items: flex-start;
			flex-direction: column;
			gap: 10px;
		}
		.mast h1 {
			font-size: 35px;
		}
		.mast p {
			font-size: 14px;
		}
		.scenario {
			padding: 7px 0;
			gap: 6px 12px;
		}
		.site-select,
		.load {
			font-size: 12px;
			gap: 4px;
		}
		.site-select select {
			font-size: 13px;
			padding: 4px;
			max-width: 135px;
		}
		.load button {
			font-size: 11px;
			padding: 5px;
		}
		.settings summary {
			font-size: 12px;
		}
		.status {
			margin-left: auto;
		}
		.options {
			gap: 4px;
			margin-top: 8px;
		}
		.option {
			padding: 7px 5px;
			gap: 3px;
			display: block;
		}
		.option strong {
			font-size: 13px;
			line-height: 1.15;
		}
		.option small {
			font-size: 10px;
			line-height: 1.15;
			margin-top: 3px;
		}
		.option .radio {
			display: none;
		}
		.context-line {
			flex-wrap: wrap;
			font-size: 11px;
			margin: 8px 0 6px;
		}
		.context-line > span:last-child {
			text-align: left;
		}
		.service-row strong {
			font-size: 20px;
		}
		.service-row strong small {
			font-size: 11px;
		}
		.service-row div small {
			font-size: 10px;
		}
		.service-row b {
			font-size: 12px;
		}
		.service h2 {
			font-size: 21px;
		}
		.thresholds {
			grid-template-columns: minmax(0, 1fr);
		}
		.settings form {
			grid-template-columns: repeat(2, minmax(0, 1fr));
		}
		.comparison-scroll th,
		.comparison-scroll td {
			padding: 6px 5px;
			font-size: 12px;
		}
		table th small {
			font-size: 10px;
		}
		.comparison-scroll th:first-child {
			width: 34%;
		}
		.section-head h2,
		.drill-toggle strong {
			font-size: 23px;
		}
		.expand {
			font-size: 0;
			gap: 0;
		}
		.expand i {
			font-size: 20px;
		}
		.alert {
			align-items: start;
			flex-direction: column;
		}
		.economics,
		.alternatives,
		.drill {
			margin-top: 22px;
		}
	}
	.option-total {
		display: block;
		margin-top: 3px;
		color: #234d3d;
		font-size: 13px;
		font-weight: 650;
		line-height: 1.3;
	}
	.option-total span {
		font-weight: 460;
		color: #506757;
	}
	.power-readout {
		display: flex;
		align-items: center;
		flex-wrap: wrap;
		gap: 6px 18px;
		width: 100%;
		border: 1px solid #d9c9b0;
		border-radius: 7px;
		background: #f7f1e4;
		text-align: left;
		padding: 8px 13px;
		color: #5b4935;
		font-size: 13px !important;
		margin-top: 9px;
	}
	.power-title {
		display: flex;
		align-items: center;
		gap: 5px;
		font-size: 13px;
		font-weight: 600;
		color: #77512a;
	}
	.power-title svg {
		width: 13px;
		height: 16px;
	}
	.power-readout b {
		font-weight: 600;
		color: #5d3f24;
	}
	.price-delta {
		white-space: nowrap;
	}
	.power-link {
		margin-left: auto;
		font-weight: 600;
		color: #694522;
	}
	@media (max-width: 750px) {
		.option-total {
			font-size: 12px;
		}
		.power-readout {
			gap: 4px 10px;
		}
	}
	@media (max-width: 560px) {
		.option-total {
			font-size: 10px;
		}
		.option-total span {
			display: block;
			font-size: 9px;
		}
		.power-readout {
			display: grid;
			grid-template-columns: minmax(0, 1fr);
			font-size: 12px !important;
		}
		.power-link {
			margin-left: 0;
		}
	}
	.provenance {
		display: flex;
		align-items: baseline;
		flex-wrap: wrap;
		gap: 5px 18px;
		margin-bottom: 13px;
		padding: 9px 12px;
		background: #eaf1e9;
		border-left: 3px solid #50836b;
		border-radius: 3px;
		color: #425c4e;
		font-size: 12px;
	}
	.provenance-title {
		font-size: 11px;
		font-weight: 680;
		letter-spacing: 0.08em;
		text-transform: uppercase;
		color: #215541;
	}
	.provenance b {
		font-weight: 630;
		color: #214c39;
		margin-right: 3px;
	}
	.nav-actions .slides-link {
		color: #fff;
		font-weight: 600;
	}
	@media (max-width: 650px) {
		.provenance {
			display: grid;
			gap: 3px;
			font-size: 11px;
		}
		.mast h1 {
			font-size: 30px;
		}
		.bar-inner {
			gap: 8px;
		}
		.nav-actions {
			gap: 8px;
		}
	}
	.fallback-map {
		margin: 15px 0;
	}
	.fallback-map h2 {
		font-size: 20px;
		letter-spacing: -0.03em;
		margin: 0 0 7px;
	}
</style>
