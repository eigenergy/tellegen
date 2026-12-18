<script lang="ts">
	import { trackUsage } from '#lib/analytics/client.js';
	import { WATER_CHECK } from './water.js';
	import type { Snippet } from 'svelte';
	import { MediaQuery } from 'svelte/reactivity';
	import { LearnMoreButton, PanelFrame, getAppState } from '@tellegen/svelte';
	import AnimatedNumber from './AnimatedNumber.svelte';
	import Attribution from './Attribution.svelte';
	import Compare from './Compare.svelte';
	import CoolingChoices from './CoolingChoices.svelte';
	import LoadSlider from './LoadSlider.svelte';
	import {
		breakEven,
		costPerMw,
		dayPrices,
		footprint,
		type DataCenter,
		type Footprint
	} from './datacenter.js';
	import type { HourTotals } from './hour.js';
	import { decimals, money, mw, whole } from './numbers.js';
	import type { SitedPlant } from './plants.js';
	import type { Scenario } from './scenario.svelte.js';

	let {
		plants,
		caseId,
		scenario,
		day,
		onselect,
		mapActions
	}: {
		plants: readonly SitedPlant[];
		/** The local case the plants sit on. */
		caseId: string | null;
		scenario: Scenario;
		/** Demand and solar through the day, before any data center. */
		day: readonly HourTotals[];
		onselect: (plant: SitedPlant) => void;
		mapActions?: Snippet;
	} = $props();

	const app = getAppState();
	const region = $derived(scenario.region);
	let open = $state(true);
	/** A projector or a large screen, where this page reads at a larger scale. */
	const wide = new MediaQuery('(min-width: 1680px)');

	const busById = $derived(
		new Map(
			(caseId ? app.localCases.find((c) => c.id === caseId)?.network?.buses : [])?.map((b) => [
				b.id,
				b
			]) ?? []
		)
	);
	const where = (bus: number) => {
		const b = busById.get(bus);
		return (b && region.placeName(b.lon, b.lat)) ?? null;
	};

	const center = $derived(scenario.selected);
	const outcomes = $derived(scenario.current());
	const outcome = $derived(outcomes.find((o) => o.cooling === center?.cooling));
	const cost = $derived(outcome?.costPerDay ?? (outcome?.unserved ? null : outcome?.previous));
	const solving = $derived(
		scenario.comparing && outcome !== undefined && outcome.costPerDay === null && !outcome.unserved
	);
	const several = $derived(scenario.centers.length > 1);
	/** Every placed data center on its chosen cooling, for the totals. */
	const all = $derived(
		scenario.valid
			? scenario.centers.map((c) =>
					footprint(c.cooling, c.bus, c.itMw, scenario.assumptions, plants, scenario.supply)
				)
			: []
	);
	const sum = (pick: (f: Footprint) => number) => all.reduce((s, f) => s + pick(f), 0);

	const threshold = $derived.by(() => {
		const evaporative = outcomes.find((o) => o.cooling === 'evaporative');
		const dry = outcomes.find((o) => o.cooling === 'dry');
		if (evaporative?.costPerDay == null || dry?.costPerDay == null) return null;
		return breakEven(
			{ costPerDay: evaporative.costPerDay, publicWaterM3Day: evaporative.publicWaterM3Day },
			{ costPerDay: dry.costPerDay, publicWaterM3Day: dry.publicWaterM3Day }
		);
	});

	// One more MW of computing at the selected data center, at the day's prices.
	const perMw = $derived(
		center && scenario.valid
			? footprint(center.cooling, center.bus, 1, scenario.assumptions, plants, scenario.supply)
			: null
	);
	const pricesComplete = $derived(
		scenario.prices.length > 0 && scenario.prices.every((p) => p !== null)
	);
	const marginal = $derived(
		perMw && pricesComplete ? costPerMw(perMw.deltas, scenario.prices) : null
	);
	const average = $derived(pricesComplete ? dayPrices(scenario.prices) : null);
	const here = $derived(center ? average?.get(center.bus) : undefined);
	/** The lowest price on the grid, at the nearest of the substations that share it. */
	const lowest = $derived.by(() => {
		if (!average || !center) return null;
		const min = Math.min(...average.values());
		const site = busById.get(center.bus);
		let best: { bus: number; price: number; d: number } | null = null;
		for (const [bus, price] of average) {
			if (price > min + 0.005) continue;
			const b = busById.get(bus);
			const d = b && site ? Math.hypot(b.lon - site.lon, b.lat - site.lat) : Infinity;
			if (!best || d < best.d) best = { bus, price, d };
		}
		return best;
	});

	const TECHNOLOGY: Record<SitedPlant['technology'], string> = {
		'reverse osmosis': 'Reverse osmosis',
		thermal: 'Thermal',
		'thermal and reverse osmosis': 'Both',
		'surface water treatment': 'Lake water treatment'
	};
	/** A plant's electricity per m³: the region's treatment figure where it sets one. */
	const kwhOf = (p: SitedPlant) => scenario.assumptions.kwhPerM3Treatment ?? p.kwh_per_m3;
	/** The modelled day in three numbers: how much of its demand the sun could cover, how
	 * many hours it is dark, and what the data centers add to the peak. */
	const dayFigures = $derived.by(() => {
		const added = sum((f) => f.siteMw + f.plantMw);
		const demand = day.reduce((s, h) => s + h.demandMw + added, 0);
		const solar = day.reduce((s, h) => s + h.solarMw, 0);
		const peak = Math.max(0, ...day.map((h) => h.demandMw + added));
		return {
			solar: solar > 0,
			solarShare: demand > 0 ? solar / demand : null,
			dark: day.filter((h) => h.solarMw <= 0).length,
			peak,
			centerShare: peak > 0 ? added / peak : null
		};
	});
	/** The water network over the day, with every data center's public cooling water and
	 * the pumping it adds. */
	const water = $derived.by(() => {
		const net = scenario.water;
		if (!net) return null;
		const total = (v: readonly number[]) => v.reduce((a, b) => a + b, 0);
		return {
			deliveredM3: total(net.deliveredM3) + sum((f) => f.publicWaterM3Day),
			pumpingMwh: total(net.pumpingMwh) + 24 * sum((f) => f.pumpMw),
			todayMw:
				net.loadMwByBus.reduce((a, h) => a + total(Object.values(h)), 0) /
				Math.max(1, net.loadMwByBus.length),
			site: outcome?.waterSite ?? perMw?.waterSite ?? null
		};
	});
	const percent = (n: number | null) =>
		n == null ? '—' : `${decimals(100 * n, n < 0.01 ? 2 : n < 0.1 ? 1 : 0)}%`;
	const planPrices = $derived(average ?? new Map<number, number>());
	const name = (c: DataCenter) => where(c.bus) ?? `Substation ${c.bus}`;
</script>

<PanelFrame
	id="water"
	title="Water"
	side="right"
	order={5}
	width={wide.current ? 540 : 480}
	tab
	bind:open
>
	<div class="water" oninput={() => trackUsage('feature.water')}>
		{@render mapActions?.()}
		{#if !caseId}
			<p class="empty" role="status">Loading the {region.gridName}</p>
		{:else if center}
			<header class="site">
				{#if several}
					<div class="centers" role="group" aria-label="Data centers">
						{#each scenario.centers as c (c.id)}
							<span class="chip" class:current={c.id === scenario.selectedId}>
								<button
									type="button"
									class="pick"
									aria-pressed={c.id === scenario.selectedId}
									aria-label="Data center {c.id}"
									onclick={() => {
										trackUsage('feature.water');
										scenario.selectedId = c.id;
									}}
								>
									<b>{c.id}</b>
									{name(c)}
								</button>
								<button
									type="button"
									class="remove"
									aria-label="Remove data center {c.id}"
									onclick={() => {
										trackUsage('feature.water');
										scenario.remove(c.id);
									}}
								>
									<svg viewBox="0 0 12 12" aria-hidden="true">
										<path d="M3 3l6 6M9 3l-6 6" />
									</svg>
								</button>
							</span>
						{/each}
					</div>
				{:else}
					<p class="title">
						<span class="lead">Data center {center.id}</span>
						<span class="where">{name(center)}, substation {center.bus}</span>
					</p>
				{/if}
				<span class="actions">
					{#if region.notes.length}<LearnMoreButton />{/if}
					<button
						type="button"
						class="reset-all"
						onclick={() => {
							trackUsage('feature.water');
							scenario.reset();
						}}
					>
						Reset
					</button>
				</span>
			</header>

			<CoolingChoices
				choices={region.choices}
				words={region.words}
				{outcomes}
				bind:value={center.cooling}
			/>

			<dl class="results" data-tour="results">
				<div>
					<dt>Electricity added</dt>
					<dd>
						<span class="big">
							{#if outcome}
								<AnimatedNumber value={outcome.siteMw + outcome.plantMw} format={mw} />
							{:else}—{/if}<small>MW</small>
						</span>
						{#if outcome}
							<span class="split">
								<span>{mw(outcome.facilityMw)} at the site</span>
								{#if outcome.siteMw + outcome.plantMw > outcome.facilityMw}
									<span>{mw(outcome.siteMw + outcome.plantMw - outcome.facilityMw)} for water</span>
								{/if}
							</span>
						{/if}
					</dd>
				</div>
				<div>
					<dt>Water a day</dt>
					<dd>
						<span class="big">
							{#if outcome}
								<AnimatedNumber value={outcome.waterM3Day} format={whole} />
							{:else}—{/if}<small>m³</small>
						</span>
						{#if outcome}
							<span class="split">
								{#if outcome.publicWaterM3Day > 0}
									<span>{region.words.publicSupply}</span>
								{:else if outcome.ownWaterM3Day > 0}
									<span>Made at the site</span>
								{:else if outcome.recycledWaterM3Day > 0}
									<span>{region.words.recycledSupply}</span>
								{:else}
									<span>None</span>
								{/if}
							</span>
						{/if}
					</dd>
				</div>
				<div>
					<dt>Cost a day</dt>
					<dd>
						<span class="big" class:solving>
							{#if outcome?.unserved}
								Not served
							{:else if cost != null}
								<AnimatedNumber value={cost} format={(n) => money(n)} />
							{:else}
								<span class="placeholder"></span>
							{/if}
						</span>
						<span class="split">
							{#if solving}
								<span class="progress" role="status">
									<span class="meter" style:--done={(outcome?.hours ?? 0) / 24}></span>
									{outcome?.hours ?? 0} of 24 hours
								</span>
							{:else}
								<span>Grid, over the day</span>
							{/if}
						</span>
					</dd>
				</div>
			</dl>

			{#if several}
				<dl class="totals" aria-label="All data centers">
					<dt>All {scenario.centers.length} data centers</dt>
					<dd>{mw(sum((f) => f.siteMw + f.plantMw))} MW</dd>
					<dd>{whole(sum((f) => f.waterM3Day))} m³/day</dd>
					<dd>{money(scenario.totalCostPerDay)}/day</dd>
				</dl>
			{/if}

			<LoadSlider id="water-load" bind:value={center.itMw} />

			<section aria-labelledby="water-compare">
				<h3 id="water-compare">Each way of cooling</h3>
				<Compare choices={region.choices} {outcomes} chosen={center.cooling} />
				<p class="line">
					<span>Air cooling is cheaper when water costs more than</span>
					<b>{threshold == null ? '—' : `$${decimals(threshold, 2)}/m³`}</b>
				</p>
			</section>

			<section aria-labelledby="water-more">
				<h3 id="water-more">One more MW of computing here</h3>
				<dl class="figures">
					<div>
						<dt>Electricity cost</dt>
						<dd>{marginal == null ? '—' : `$${decimals(marginal, 2)}`}<small>/MWh</small></dd>
					</div>
					<div>
						<dt>Water</dt>
						<dd>
							{perMw ? whole(perMw.waterM3Day) : '—'}<small> m³/day </small>
						</dd>
					</div>
					<div>
						<dt>Price here</dt>
						<dd>{here == null ? '—' : `$${decimals(here, 2)}`}<small>/MWh</small></dd>
					</div>
				</dl>
				{#if lowest && here != null}
					<p class="line">
						{#if lowest.price >= here - 0.005}
							<span>Lowest price on the grid</span>
							<b>Here</b>
						{:else}
							<span>Lowest price on the grid</span>
							<b>${decimals(lowest.price, 2)}/MWh</b>
						{/if}
					</p>
					{#if lowest.price < here - 0.005}
						<p class="line">
							<span>
								{where(lowest.bus) ? `${where(lowest.bus)}, substation` : 'Substation'}
								{lowest.bus}
							</span>
							<button
								type="button"
								class="link"
								onclick={() => {
									if (center) center.bus = lowest.bus;
								}}
							>
								Move there
							</button>
						</p>
					{/if}
				{/if}
			</section>

			{#if water}
				<section aria-labelledby="water-network">
					<h3 id="water-network">Water network, over the day</h3>
					<dl class="figures">
						<div>
							<dt>Water delivered</dt>
							<dd>{whole(water.deliveredM3)}<small>m³</small></dd>
						</div>
						<div>
							<dt>Pumping energy</dt>
							<dd>{whole(water.pumpingMwh)}<small>MWh</small></dd>
						</div>
					</dl>
					<p class="line">
						<span>Water system today, already in demand</span>
						<b>{mw(water.todayMw)} MW</b>
					</p>
					{#if water.site}
						<p class="line">
							<span>Cooling water drawn at</span>
							<b>{water.site.name}</b>
						</p>
					{/if}
					<p class="source">{WATER_CHECK}</p>
				</section>
			{/if}

			<section aria-labelledby="water-day">
				<h3 id="water-day">The day</h3>
				<dl class="figures">
					{#if dayFigures.solar}
						<div>
							<dt>Solar the sun allows</dt>
							<dd>{percent(dayFigures.solarShare)}<small>of demand</small></dd>
						</div>
						<div>
							<dt>Hours with no sun</dt>
							<dd>{dayFigures.dark}<small>of {day.length}</small></dd>
						</div>
					{:else}
						<div>
							<dt>Peak demand</dt>
							<dd>{decimals(dayFigures.peak / 1000, 1)}<small>GW</small></dd>
						</div>
					{/if}
					<div>
						<dt>Data centers</dt>
						<dd>{percent(dayFigures.centerShare)}<small>of peak</small></dd>
					</div>
				</dl>
			</section>
		{:else}
			<div class="empty">
				<p>No data center placed</p>
				<button
					type="button"
					class="reset-all"
					onclick={() => {
						trackUsage('feature.water');
						scenario.reset();
					}}
				>
					Reset
				</button>
			</div>
		{/if}

		<div class="settings-list more">
			{#if scenario.canPrecompute}
				<div class="setting">
					<span class="label">Hourly results</span>
					<span class="modes" role="radiogroup" aria-label="Hourly results">
						<label>
							<input type="radio" name="hourly" value={false} bind:group={scenario.live} />
							Precomputed
						</label>
						<label>
							<input type="radio" name="hourly" value={true} bind:group={scenario.live} />
							Solve live
						</label>
					</span>
				</div>
			{/if}
			{#if plants.length}
				<details>
					<summary>{region.words.plants}</summary>
					<table aria-label={region.words.plants}>
						<thead>
							<tr>
								<th scope="col">Plant</th>
								<th scope="col">Technology</th>
								<th scope="col" class="num">m³/day</th>
								<th scope="col" class="num">kWh/m³</th>
								<th scope="col" class="num">$/m³</th>
							</tr>
						</thead>
						<tbody>
							{#each plants as plant (plant.id)}
								{@const price = plant.bus === null ? undefined : planPrices.get(plant.bus)}
								<tr
									aria-current={plant.bus !== null && app.selectedBus === plant.bus
										? 'true'
										: undefined}
									onclick={() => onselect(plant)}
								>
									<th scope="row"><button type="button">{plant.name}</button></th>
									<td>{TECHNOLOGY[plant.technology]}</td>
									<td class="num">{whole(plant.capacity_m3_day)}</td>
									<td class="num">{decimals(kwhOf(plant), 1)}</td>
									<td class="num">
										{price == null ? '—' : decimals((price * kwhOf(plant)) / 1000, 3)}
									</td>
								</tr>
							{/each}
						</tbody>
					</table>
				</details>
			{/if}
			<details>
				<summary>Assumptions</summary>
				{#each region.rows as a (a.label)}
					<div class="setting assumption">
						<span class="label">
							{a.label}
							{#if a.source}
								<a href={a.source} target="_blank" rel="noopener">{a.sourceLabel ?? 'Source'}</a>
							{:else}
								<span class="tag">Assumption</span>
							{/if}
						</span>
						{#if a.key}
							<span class="with-unit">
								<input
									type="number"
									min="0"
									step={a.step}
									aria-label={a.label}
									bind:value={scenario.assumptions[a.key]}
								/>
								{a.unit}
							</span>
						{:else}
							<span class="value">{a.value}</span>
						{/if}
					</div>
				{/each}
			</details>
		</div>
		<Attribution {region} />
	</div>
</PanelFrame>

<style>
	.water {
		display: flex;
		flex-direction: column;
		gap: var(--space-xl);
		padding: 12px 16px 16px;
		font-size: var(--fs-body);
	}
	h3 {
		margin: 0 0 var(--space-sm);
		font-size: var(--fs-label);
		font-weight: 600;
		color: var(--text-secondary);
	}
	.actions {
		display: flex;
		flex: none;
		align-items: center;
		gap: var(--space-xs);
	}
	small {
		margin-left: 3px;
		font-size: var(--fs-label);
		font-weight: 400;
		color: var(--text-secondary);
	}

	.site {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-sm);
		margin-bottom: calc(-1 * var(--space-xs));
	}
	.title {
		display: flex;
		flex-direction: column;
		gap: 0;
		margin: 0;
		min-width: 0;
	}
	.lead {
		font-size: var(--fs-title);
		font-weight: 600;
		color: var(--text-primary);
	}
	.where {
		color: var(--text-secondary);
	}
	.centers {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-xs);
		min-width: 0;
	}
	.chip {
		display: inline-flex;
		align-items: center;
		border: 1px solid var(--line);
		border-radius: 999px;
		background: var(--surface-control);
	}
	.chip.current {
		border-color: var(--accent);
		background: var(--accent-soft);
	}
	.chip button {
		display: inline-flex;
		align-items: center;
		gap: 5px;
		min-height: 32px;
		border: 0;
		background: none;
		color: var(--text-primary);
		font: inherit;
		cursor: pointer;
	}
	.pick {
		padding: 0 4px 0 12px;
	}
	.pick b {
		font-weight: 700;
	}
	.chip.current .pick {
		font-weight: 600;
	}
	.remove {
		padding: 0 10px 0 4px;
		color: var(--text-secondary);
	}
	.remove svg {
		width: 12px;
		height: 12px;
		fill: none;
		stroke: currentColor;
		stroke-width: 1.6;
		stroke-linecap: round;
	}
	.remove:hover {
		color: var(--text-primary);
	}
	.reset-all,
	.link {
		flex: none;
		min-height: 32px;
		padding: 0 12px;
		border: 1px solid var(--line);
		border-radius: var(--radius-control);
		background: var(--surface-control);
		color: var(--text-primary);
		font: inherit;
		cursor: pointer;
	}
	.reset-all:hover,
	.link:hover {
		border-color: var(--border-strong);
	}
	.link {
		min-height: 28px;
		padding: 0 10px;
		color: var(--text-accent);
	}

	.results {
		display: grid;
		grid-template-columns: repeat(3, minmax(0, 1fr));
		gap: var(--space-lg);
		margin: 0;
		padding: var(--space-lg) 0;
		border-top: 1px solid var(--line);
		border-bottom: 1px solid var(--line);
	}
	.results dt {
		font-size: var(--fs-label);
		color: var(--text-secondary);
	}
	.results dd {
		display: flex;
		flex-direction: column;
		gap: 2px;
		margin: 2px 0 0;
	}
	.big {
		font-size: calc(var(--fs-body) * 1.75);
		line-height: 1.15;
		font-weight: 600;
		color: var(--text-primary);
		white-space: nowrap;
		letter-spacing: -0.01em;
		transition: opacity var(--dur-med) var(--ease-out);
	}
	.big small {
		letter-spacing: 0;
	}
	.big.solving {
		opacity: 0.5;
	}
	.split {
		display: flex;
		flex-direction: column;
		font-size: var(--fs-label);
		line-height: var(--lh-snug);
		color: var(--text-secondary);
	}
	.placeholder {
		display: inline-block;
		width: 4em;
		height: 0.8em;
		border-radius: 4px;
		background: var(--surface-hover);
	}
	.progress {
		display: inline-flex;
		align-items: center;
		gap: 6px;
		white-space: nowrap;
	}
	.meter {
		position: relative;
		width: 28px;
		height: 4px;
		border-radius: 2px;
		background: var(--line);
		overflow: hidden;
	}
	.meter::after {
		content: '';
		position: absolute;
		inset: 0;
		width: calc(var(--done) * 100%);
		background: var(--accent);
		transition: width var(--dur-fast) linear;
	}

	.totals {
		display: flex;
		flex-wrap: wrap;
		gap: 2px var(--space-lg);
		margin: calc(-1 * var(--space-sm)) 0 0;
		font-size: var(--fs-label);
		color: var(--text-secondary);
		font-variant-numeric: tabular-nums;
	}
	.totals dt {
		flex-basis: 100%;
		font-weight: 600;
	}
	.totals dd {
		margin: 0;
		color: var(--text-primary);
	}

	.line {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-sm);
		margin: var(--space-sm) 0 0;
		color: var(--text-secondary);
	}
	.line b {
		color: var(--text-primary);
		font-weight: 600;
		white-space: nowrap;
	}

	.figures {
		display: grid;
		grid-template-columns: repeat(3, minmax(0, 1fr));
		gap: var(--space-lg);
		margin: 0;
	}
	.figures dt {
		font-size: var(--fs-label);
		color: var(--text-secondary);
	}
	.figures dd {
		margin: 2px 0 0;
		font-size: calc(var(--fs-body) * 1.25);
		font-weight: 600;
		color: var(--text-primary);
		white-space: nowrap;
	}

	.empty {
		display: flex;
		align-items: center;
		justify-content: space-between;
		color: var(--text-secondary);
	}
	.empty p {
		margin: 0;
	}

	.more {
		margin-top: calc(-1 * var(--space-sm));
	}
	.more details:first-child {
		border-top: 1px solid var(--line);
	}
	.assumption {
		gap: var(--space-lg);
		padding: 6px 0;
	}
	.assumption .label {
		display: flex;
		flex-direction: column;
		align-items: flex-start;
		gap: 1px;
		min-width: 0;
		color: var(--text-primary);
	}
	.assumption a,
	.tag {
		font-size: var(--fs-label);
		color: var(--text-secondary);
	}
	.assumption a {
		color: var(--text-accent);
	}
	.assumption .value {
		max-width: 50%;
	}

	table {
		width: 100%;
		margin: 0 0 var(--space-sm);
		border-collapse: collapse;
		font-size: var(--fs-label);
		font-variant-numeric: tabular-nums;
	}
	thead th {
		padding: 0 0 4px var(--space-xs);
		font-weight: 600;
		color: var(--text-secondary);
		text-align: left;
	}
	thead th:first-child,
	tbody th {
		padding-left: 0;
	}
	.num {
		text-align: right;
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
	}
	tbody th,
	td {
		height: 34px;
		padding: 0 0 0 var(--space-xs);
		font-weight: 400;
		color: var(--text-secondary);
		white-space: nowrap;
	}
	tbody th {
		padding-left: 0;
		color: var(--text-primary);
		text-align: left;
	}
	tbody button {
		padding: 0;
		border: 0;
		background: none;
		color: inherit;
		font: inherit;
		text-align: left;
		cursor: pointer;
	}
	button:focus-visible,
	a:focus-visible {
		outline: 2px solid var(--focus-ring);
		outline-offset: 2px;
	}
	/* On a phone the sheet's first screen holds the tiles and the three results. */
	@media (max-width: 600px) {
		.water {
			gap: var(--space-xs);
			padding-top: var(--space-sm);
		}
		.results {
			padding: var(--space-sm) 0;
		}
		.big {
			font-size: calc(var(--fs-body) * 1.6);
		}
	}
	@media (pointer: coarse) {
		.reset-all,
		.chip button,
		.link {
			min-height: 44px;
		}
		tbody th,
		td {
			height: 44px;
		}
	}
	.modes {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-xs) var(--space-md);
	}
	.modes label {
		display: flex;
		align-items: center;
		gap: 4px;
		white-space: nowrap;
	}

	.source {
		margin: var(--space-sm) 0 0;
		color: var(--text-secondary);
		font-size: 0.75rem;
	}
</style>
