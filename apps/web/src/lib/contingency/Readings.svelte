<script lang="ts">
	import type {
		ContingencyDetail,
		ContingencyInspection,
		ContingencyResult,
		ContingencyOperatingPoint
	} from '@tellegen/engine';
	import { LineSample, MarksKey, outageMarks } from '@tellegen/svelte';
	import type { OutageStudy } from './session.svelte.js';
	import { label, num, percent, type EventRow } from './study.js';

	let {
		session,
		row,
		info,
		report,
		detail,
		base
	}: {
		session: OutageStudy;
		row: EventRow;
		info: ContingencyInspection;
		report: ContingencyResult['report'];
		detail: ContingencyDetail;
		base: ContingencyOperatingPoint;
	} = $props();
	const equipment = $derived(new Map(info.equipment.map((e) => [e.branch, e])));
	const readings = $derived(detail.flows);
	const intact = $derived(
		base.mode === 'ac' ? new Map(base.branches.map((b) => [b.branch, b])) : undefined
	);
	const voltages = $derived(
		base.mode === 'ac' ? new Map(base.buses.map((b) => [b.bus, b.vm])) : undefined
	);
	/** Each branch's rating in a DC screen, in MW. */
	const ratings = $derived(
		base.mode === 'dc' ? new Map(base.branches.map((b) => [b.branch, b.rate_mw ?? 0])) : undefined
	);
	const comparison = $derived(session.verification);
	let term = $state('');
	let page = $state(0);
	const flagged = $derived(
		report.violations.filter((v) => ('case' in v ? v.case : v.outage) === row.id)
	);
	const over = $derived(new Set(flagged.map((v) => v.line)));
	const interfaces = $derived(
		report.interface_violations?.filter((v) => ('case' in v ? v.case : v.outage) === row.id) ?? []
	);
	const voltageIssues = $derived(
		report.basis === 'ac' ? report.voltage_violations.filter((v) => v.outage === row.id) : []
	);
	const rows = $derived.by(() => {
		if (session.section === 'voltages' && detail.mode === 'ac') {
			return detail.voltages.filter((b) => String(b.bus).includes(term));
		}
		const sought = term.trim().toLowerCase();
		const matches = readings.filter(
			(f) =>
				!sought ||
				String(f.branch).includes(sought) ||
				label(equipment.get(f.branch)).toLowerCase().includes(sought)
		);
		// The branches the event moves most come first, after the worst loaded.
		const moved = (f: (typeof matches)[number]) => {
			if ('pre_mw' in f) return Math.abs(f.post_mw - f.pre_mw);
			const before = intact?.get(f.branch);
			return before ? Math.abs(f.p_from_mw - before.p_from_mw) : 0;
		};
		const size = new Map(matches.map((f) => [f, moved(f)]));
		matches.sort((a, b) => size.get(b)! - size.get(a)!);
		const worst = matches.findIndex((b) => b.branch === row.worst);
		if (worst > 0) matches.unshift(...matches.splice(worst, 1));
		return matches;
	});
	const step = 6;
	const status = $derived(detail.status ?? 'unresolved');
	const outages = $derived(row.branch === undefined ? (row.affected ?? []) : [row.branch]);

	// The event on the map, in the same ink every analysis uses: the outage
	// as empty channels, the flows it shifts, and the branches it leaves over a rating.
	const marks = $derived.by(() => {
		const id = (k: number) => session.branch(equipment.get(k));
		const ids = (rows: number[]) => rows.map(id).filter((k) => k != null);
		const flows = detail.flows.flatMap((f) => {
			const branch = id(f.branch);
			if (branch == null) return [];
			if ('pre_mw' in f) return [{ branch, before: f.pre_mw, after: f.post_mw }];
			const before = intact?.get(f.branch);
			if (!before) return [];
			return [
				{
					branch,
					before: Math.hypot(before.p_from_mw, before.q_from_mvar),
					after: Math.hypot(f.p_from_mw, f.q_from_mvar)
				}
			];
		});
		return outageMarks(session.c.id, {
			out: ids(outages),
			over: ids(flagged.map((v) => v.line)),
			flows,
			unit: detail.mode === 'ac' ? 'MVA' : 'MW'
		});
	});
	$effect(() => {
		const app = session.ctrl.app;
		const drawn = marks;
		app.networkMarks = drawn;
		return () => {
			if (app.networkMarks === drawn) app.networkMarks = null;
		};
	});

	const sentence = (status: string) => {
		const words = status.replaceAll('_', ' ');
		return words.charAt(0).toUpperCase() + words.slice(1);
	};
	function diff(value: unknown) {
		return typeof value === 'number' ? value.toExponential(2) : '—';
	}
</script>

{#snippet branch(k: number, cell = false)}
	{@const e = equipment.get(k)}
	{#if e && session.branch(e) != null}
		<button class={['link', { cell }]} onclick={() => session.focus(e)}>
			<span>Branch {k}{cell ? '' : ','}</span>
			<span class="ends">{label(e)}</span>
		</button>
	{:else}
		<span class={['plain', { cell }]}>
			<span>Branch {k}{cell ? '' : ','}</span>
			<span class="ends">{label(e)}</span>
		</span>
	{/if}
{/snippet}

<div class="actions">
	<strong>Event {row.index + 1}{row.branch === undefined ? ', ' + row.name : ''}</strong>
	<button
		disabled={!!session.busy}
		title="Solve this event again from the case and compare"
		onclick={() => session.verify()}
	>
		Verify event
	</button>
</div>
{#if status !== 'screened' || row.island}
	<p class={{ warn: status !== 'screened' }}>
		{status === 'screened' ? '' : sentence(status)}{row.island
			? (status === 'screened' ? '' : ': ') +
				row.island +
				' buses disconnected, ' +
				num(row.lost) +
				' MW lost'
			: ''}
	</p>
{/if}
{#each outages.slice(0, 6) as k (k)}
	<div class="actions"><span>Out of service</span> {@render branch(k)}</div>
{/each}
{#if outages.length > 6}<p>{outages.length - 6} more branches in the report.</p>{/if}
{#if marks.branches.size}<MarksKey {marks} />{/if}
{#if detail.mode === 'ac'}
	<p>{detail.iterations} updates, {num(detail.max_mismatch_mva, 8)} MVA mismatch</p>
	{#if detail.unsettled?.length}<p class="warn">
			Unsettled controls: {detail.unsettled.join(', ')}
		</p>{/if}
	{#if detail.at_limits?.length || detail.beyond_limits?.length}
		<p>
			Reactive limits: {detail.at_limits?.length ?? 0} binding, {detail.beyond_limits?.length ?? 0} exceeded
		</p>
	{/if}
{/if}
{#if comparison && session.rebuilt}
	<div class="summary" role="status">
		<strong>
			Solved again{session.rebuilt.status && session.rebuilt.status !== 'screened'
				? ': ' + session.rebuilt.status.replaceAll('_', ' ')
				: session.rebuilt.status
					? ''
					: ': unresolved'}
		</strong>
		{#if comparison.compared}
			<span>Largest absolute differences</span>
			<span>
				{diff(comparison.max_delta_mw)} MW{#if detail.mode === 'ac'}, {diff(
						comparison.max_delta_mvar
					)} MVAr, {diff(comparison.max_delta_pu)} pu{/if}
			</span>
		{:else}
			<span class="warn">The two solves lack matching status or comparable measurements.</span>
		{/if}
	</div>
{/if}
{#if row.count}
	<details open>
		<summary>{row.count} {row.count === 1 ? 'violation' : 'violations'}</summary>
		{#if flagged.length || interfaces.length}
			<div class="read-head" aria-hidden="true">
				<span>Limit</span><span>Post-event (MW)</span><span>Loading</span>
			</div>
		{/if}
		{#each flagged.slice(0, 6) as v, i (i)}
			<div class="read">
				{@render branch(v.line, true)}
				<span class="figure" title="{num(v.post_mw, 6)} MW">
					{num(v.post_mw, 1)}<span class="sr-only"> MW</span>
				</span>
				<span class="figure danger">
					{v.post_loading == null ? 'no finite multiple' : percent(v.post_loading)}
				</span>
			</div>
		{/each}
		{#each interfaces.slice(0, 6) as v, i (i)}
			<div class="read">
				<span>Interface {v.interface}</span>
				<span class="figure" title="{num(v.post_mw, 6)} MW">
					{num(v.post_mw, 1)}<span class="sr-only"> MW</span>
				</span>
				<span class="figure danger">{percent(v.post_loading)}</span>
			</div>
		{/each}
		{#each voltageIssues.slice(0, 6) as v, i (i)}
			<div class="row">
				<span>Bus {v.bus}, {v.issue}</span>
				<span>{num(v.vm, 5)} pu, limit {num(v.limit, 5)} pu</span>
			</div>
		{/each}
		{#if [flagged, interfaces, voltageIssues].some((items) => items.length > 6)}<p>
				Showing six per category. Export for all violations.
			</p>{/if}
	</details>
{/if}
{#if detail.flows.length || (detail.mode === 'ac' && detail.voltages.length)}
	<div class="pair">
		<label>
			Readings<select
				bind:value={session.section}
				onchange={() => {
					term = '';
					page = 0;
				}}
			>
				<option value="flows">Branch flows</option>
				{#if detail.mode === 'ac'}<option value="voltages">Bus voltages</option>{/if}
			</select>
		</label>
		<label>
			Branch or bus<input
				type="search"
				bind:value={term}
				oninput={() => (page = 0)}
				placeholder="All rows"
			/>
		</label>
	</div>
	{#if detail.mode === 'ac' && session.section === 'flows'}
		<p>Base → post-event, power entering each terminal</p>
	{:else if rows.length}
		<div class="read-head" aria-hidden="true">
			{#if session.section === 'voltages'}
				<span>Bus</span><span>Base → post-event (pu)</span><span>Angle</span>
			{:else}
				<span>Branch</span><span>Base → post-event (MW)</span><span>Loading</span>
			{/if}
		</div>
	{/if}
	{#each rows.slice(page, page + step) as item, i (i)}
		{#if 'bus' in item}
			<div class="read">
				<button class="link" onclick={() => session.bus(item.bus)}>Bus {item.bus}</button>
				<span class="figure">
					{num(voltages?.get(item.bus), 5)} → {num(item.vm, 5)}<span class="sr-only"> pu</span>
				</span>
				<span class="figure">{num(item.va_deg)}°</span>
			</div>
		{:else if 'pre_mw' in item}
			{@const rating =
				ratings?.get(item.branch) ||
				(item.post_loading ? Math.abs(item.post_mw) / item.post_loading : 0)}
			<div class="read">
				{@render branch(item.branch, true)}
				<span class="figure" title="{num(item.pre_mw, 6)} → {num(item.post_mw, 6)} MW">
					{num(item.pre_mw, 1)} → {num(item.post_mw, 1)}<span class="sr-only"> MW</span>
				</span>
				<span class={['figure', { danger: over.has(item.branch) }]}>
					<LineSample
						{rating}
						loading={rating ? Math.abs(item.pre_mw) / rating : 0}
						after={item.post_loading}
					/>
					{percent(item.post_loading)}
				</span>
			</div>
		{:else}
			{@const before = intact?.get(item.branch)}
			<div class="values">
				{@render branch(item.branch)}
				<span>From end: {num(before?.p_from_mw)} → {num(item.p_from_mw)} MW</span>
				<span>{num(before?.q_from_mvar)} → {num(item.q_from_mvar)} MVAr</span>
				<span>To end: {num(before?.p_to_mw)} → {num(item.p_to_mw)} MW</span>
				<span>
					{num(before?.q_to_mvar)} → {num(item.q_to_mvar)} MVAr, {percent(item.loading)}
				</span>
			</div>
		{/if}
	{:else}
		<p>No matching measurements.</p>
	{/each}
	{#if rows.length > step}
		<div class="actions">
			<button disabled={page === 0} onclick={() => (page -= step)}>Previous readings</button>
			<span>{page + 1}–{Math.min(rows.length, page + step)} of {rows.length}</span>
			<button disabled={page + step >= rows.length} onclick={() => (page += step)}>
				More readings
			</button>
		</div>
	{/if}
{:else}
	<p>No post-event measurements are available.</p>
{/if}
