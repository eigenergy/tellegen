<script lang="ts">
	import { LOADING_TOLERANCE, StatBoxes } from '@tellegen/svelte';
	import type { OutageStudy } from './session.svelte.js';
	import { order, records, num, percent, type Filter, type Rank } from './study.js';
	import Readings from './Readings.svelte';

	let { session, batch }: { session: OutageStudy; batch: NonNullable<OutageStudy['batch']> } =
		$props();
	const info = $derived(batch.info);
	const report = $derived(batch.result.report);
	const scope = $derived(batch.result.coverage);
	const events = $derived(records(info, batch.result));
	const violations = $derived(events.reduce((n, r) => n + r.count, 0));
	/** Why contingencies are incomplete, by cause, for the line under the figures. */
	const causes = $derived(
		(
			[
				[scope.island_dropped, 'solved on the main island only', 'solved on the main island only'],
				[scope.splits_network, 'splits the network', 'split the network'],
				[scope.system_loss, 'loses the system', 'lose the system'],
				[scope.unsettled, 'left controls unsettled', 'left controls unsettled'],
				[scope.skipped, 'skipped', 'skipped'],
				[scope.failed, 'failed', 'failed'],
				[scope.invalid, 'invalid', 'invalid'],
				[scope.excluded, 'excluded', 'excluded'],
				[scope.total - scope.length, 'outside this range', 'outside this range']
			] as const
		)
			.filter(([n]) => n > 0)
			.map(([n, one, many]) => num(n) + ' ' + (n === 1 ? one : many))
	);
	const stats = $derived([
		{ label: 'Contingencies solved', value: num(scope.solved), sub: 'of ' + num(scope.total) },
		{
			label: 'Reported limits',
			value: num(violations),
			tone: events.some((event) => event.loading != null && event.loading > 1 + LOADING_TOLERANCE)
				? ('failure' as const)
				: undefined
		}
	]);
	/** A status worth a word in the list. A plain screened contingency has none. */
	const note = (event: (typeof events)[number]) =>
		[
			event.status === 'screened' ? '' : event.status.replaceAll('_', ' '),
			event.unsettled ? 'controls unsettled' : ''
		]
			.filter(Boolean)
			.join(', ');
	const notes = $derived([
		...info.preparation.notes,
		...info.notes.map((n) => n.message),
		...(report.notes ?? []).map((n) => n.message),
		...(report.unmonitored ?? [])
	]);
	let filter = $state<Filter>('all');
	let rank = $state<Rank>('violations');
	let term = $state('');
	let offset = $state(0);
	const page = 12;
	const rows = $derived(order(events, filter, rank, term));
	const size = $derived(Math.min(batch.input.length ?? info.max_length, info.max_length));
	const last = $derived(scope.start + scope.length);
	const counts = $derived([
		['Total contingencies', scope.total],
		['Attempted', scope.attempted],
		['Solved', scope.solved],
		['Skipped', scope.skipped],
		['Excluded', scope.excluded],
		['Invalid', scope.invalid],
		['Islands dropped', scope.island_dropped],
		['Splits', scope.splits_network],
		['System loss', scope.system_loss],
		['Unsettled', scope.unsettled],
		['Incomplete', scope.incomplete],
		['Failed', scope.failed]
	] as const);

	function range(start: number) {
		session.choices.start = start + 1;
		void session.run();
	}
</script>

<div class="actions">
	<span>
		<strong>{batch.result.mode.toUpperCase()} screen</strong>
		{#if report.basis === 'ac' && report.base_rating !== report.rating}
			Ratings {report.base_rating.toUpperCase()} → {report.rating.toUpperCase()},
		{:else}
			Rating {report.rating.toUpperCase()},
		{/if}
		{percent(report.threshold)} threshold
	</span>
	<button disabled={!!session.busy} onclick={() => session.revise()}>Change settings</button>
</div>
<StatBoxes {stats} label="Screen result" inline />
<p class={{ warn: !scope.complete }} role="status">
	{#if scope.complete}
		All contingencies were solved.
	{:else if causes.length}
		Incomplete contingencies ({causes.join(', ')}).
	{:else}
		Some contingencies are incomplete.
	{/if}
</p>
{#if !scope.base_settled}<p class="warn">Base controls did not settle.</p>{/if}
{#if !scope.thermal_limits && !scope.rated_interfaces && !scope.voltage_buses}
	<p class="warn">No applicable limits.</p>
{/if}
{#if scope.unmonitored || scope.trimmed_buses || scope.excluded}
	<p class="warn">
		{scope.unmonitored} unmonitored, {scope.trimmed_buses} buses outside the study island, {scope.excluded}
		excluded
	</p>
{/if}
<details open={!scope.complete && !causes.length}>
	<summary>Coverage and limits</summary>
	<dl class="counts">
		{#each counts as item (item[0])}
			<div>
				<dt>{item[0]}</dt>
				<dd>{num(item[1])}</dd>
			</div>
		{/each}
	</dl>
	<p>
		Solved includes dropped islands. Incomplete counts each unresolved, skipped, failed, split,
		dropped, unsettled or out-of-range contingency once.
	</p>
	<p>
		{scope.thermal_limits} thermal limits, {scope.rated_interfaces} rated interfaces, {scope.voltage_buses}
		voltage checks
	</p>
	{#if report.basis === 'ac'}
		<p>
			Base losses {num(report.base.losses_mw)} MW, {report.base.limited_buses} buses at reactive limits,
			{report.base_voltage_violations?.length ?? 0} base voltage violations
		</p>
	{/if}
	<p>
		Reference bus {info.preparation.reference_bus}, {num(info.base_mva)} MVA base, {info.preparation
			.merged_buses} merged buses
	</p>
	{#if notes.length || info.diagnostics.length}
		<details>
			<summary>Preparation and monitoring notes</summary>
			{#each notes.slice(0, 10) as note, i (i)}<p>{note}</p>{/each}
			{#if notes.length > 10 || info.diagnostics.length}<p>
					The local JSON report contains all notes and {info.diagnostics.length} diagnostics.
				</p>{/if}
		</details>
	{/if}
</details>

<div class="actions">
	<strong>Contingencies {scope.start + 1}–{last} of {scope.total}</strong>
	{#if scope.start > 0}
		<button disabled={!!session.busy} onclick={() => range(Math.max(0, scope.start - size))}>
			Previous range
		</button>
	{/if}
	{#if last < scope.total}
		<button disabled={!!session.busy} onclick={() => range(last)}>Next range</button>
	{/if}
</div>
{#if last < scope.total || scope.start}
	<p>
		Each range is a separate result. Export this range before starting another. Limit {num(
			info.max_length
		)} contingencies.
	</p>
{/if}

{#if session.selected && session.detail && session.base}
	<div {@attach (element) => element.focus()} tabindex="-1" class="reading">
		{#key session.selected}
			<Readings
				{session}
				row={session.selected}
				{info}
				{report}
				detail={session.detail}
				base={session.base}
			/>
		{/key}
	</div>
{/if}

<div class="pair">
	<label>
		Rank by<select bind:value={rank} onchange={() => (offset = 0)}>
			<option value="violations">Reported limits</option><option value="loading">
				Peak loading
			</option><option value="position">Contingency order</option>
		</select>
	</label>
	<label>
		Show<select bind:value={filter} onchange={() => (offset = 0)}>
			<option value="all">All contingencies</option><option value="violations">
				With reported limits
			</option><option value="incomplete">Incomplete</option>
		</select>
	</label>
</div>
<label>
	Find a contingency<input
		type="search"
		placeholder="Name, row or status"
		bind:value={term}
		oninput={() => (offset = 0)}
	/>
</label>
{#if rank === 'loading'}<p>Only contingencies with a defined loading percentage are ranked.</p>{/if}
<div class="events">
	{#if rows.length}
		<div class="event-head">
			<span>Contingency</span><span>Peak loading</span><span>Reported</span>
		</div>
	{/if}
	{#each rows.slice(offset, offset + page) as event (event.index)}
		<button
			class="event"
			aria-pressed={session.selected === event}
			disabled={!!session.busy || event.status === 'unresolved'}
			onclick={() => session.inspect(event)}
		>
			<span class="name"><span class="index">{event.index + 1}</span> <bdi>{event.name}</bdi></span>
			<span
				class={[
					'figure',
					{ danger: event.loading != null && event.loading > 1 + LOADING_TOLERANCE }
				]}
				title="Peak loading"
			>
				{percent(event.loading)}
			</span>
			<span class="figure">
				{event.count}<span class="sr-only">
					{event.count === 1 ? ' reported limit' : ' reported limits'}
				</span>
			</span>
			{#if note(event)}<span class={['wide', { warn: event.incomplete }]}>{note(event)}</span>{/if}
			{#if event.reason}<span class="wide">{event.reason}</span>{/if}
		</button>
	{:else}
		<p>No contingencies match these filters.</p>
	{/each}
</div>
{#if rows.length > page}
	<div class="actions">
		<button disabled={!offset} onclick={() => (offset -= page)}>Previous</button>
		<span>{offset + 1}–{Math.min(offset + page, rows.length)} of {rows.length}</span>
		<button disabled={offset + page >= rows.length} onclick={() => (offset += page)}>Next</button>
	</div>
{/if}
<div class="actions">
	<button disabled={!!session.busy} onclick={() => session.save(rank, filter)}>Export JSON</button>
	<button disabled={!!session.busy} onclick={() => session.save(rank, filter, true)}>
		Save tool calls
	</button>
</div>
<p>
	The JSON file includes all contingencies in this range and the selected detail. Tool calls use
	this tab’s case and file revisions with the active ranking and filter. Search applies only to this
	list.
</p>
