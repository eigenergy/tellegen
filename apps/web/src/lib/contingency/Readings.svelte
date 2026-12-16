<script lang="ts">
	import type {
		ContingencyDetail,
		ContingencyInspection,
		ContingencyResult,
		ContingencyOperatingPoint
	} from '@tellegen/engine';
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
	const comparison = $derived(session.verification);
	let show = $state<'flows' | 'voltages'>('flows');
	let term = $state('');
	let page = $state(0);
	const flagged = $derived(
		report.violations.filter((v) => ('case' in v ? v.case : v.outage) === row.id)
	);
	const interfaces = $derived(
		report.interface_violations?.filter((v) => ('case' in v ? v.case : v.outage) === row.id) ?? []
	);
	const voltageIssues = $derived(
		report.basis === 'ac' ? report.voltage_violations.filter((v) => v.outage === row.id) : []
	);
	const rows = $derived.by(() => {
		if (show === 'voltages' && detail.mode === 'ac') {
			return detail.voltages.filter((b) => String(b.bus).includes(term));
		}
		const matches = readings.filter(
			(f) =>
				!term || String(f.branch).includes(term) || label(equipment.get(f.branch)).includes(term)
		);
		const worst = matches.findIndex((b) => b.branch === row.worst);
		if (worst > 0) matches.unshift(...matches.splice(worst, 1));
		return matches;
	});
	const step = 6;
	const status = $derived(detail.status ?? 'unresolved');
	const outages = $derived(row.branch === undefined ? (row.affected ?? []) : [row.branch]);

	function diff(value: unknown) {
		return typeof value === 'number' ? value.toExponential(2) : '—';
	}
</script>

{#snippet branch(k: number)}
	{@const e = equipment.get(k)}
	{#if e && session.branch(e) != null}
		<button class="link" onclick={() => session.focus(e)}>Branch {k} · {label(e)}</button>
	{:else}
		<span>Branch {k} · {label(e)}</span>
	{/if}
{/snippet}

<div class="actions">
	<strong>Event {row.index + 1} · <bdi>{row.name}</bdi></strong>
	<button disabled={!!session.busy} onclick={() => session.verify()}>Verify event</button>
</div>
<p>
	{status.replaceAll('_', ' ')}{row.island
		? ' · ' + row.island + ' disconnected buses · ' + num(row.lost) + ' MW'
		: ''}
</p>
{#each outages.slice(0, 6) as k (k)}
	<div class="actions">Outage {@render branch(k)}</div>
{/each}
{#if outages.length > 6}<p>{outages.length - 6} more branches in the report.</p>{/if}
{#if detail.mode === 'ac'}
	<p>{detail.iterations} updates · {num(detail.max_mismatch_mva, 8)} MVA mismatch</p>
	{#if detail.unsettled?.length}<p class="warn">
			Unsettled controls · {detail.unsettled.join(', ')}
		</p>{/if}
	{#if detail.at_limits?.length || detail.beyond_limits?.length}
		<p>
			Reactive limits · {detail.at_limits?.length ?? 0} binding · {detail.beyond_limits?.length ??
				0} exceeded
		</p>
	{/if}
{/if}
{#if comparison && session.rebuilt}
	<div class="summary" role="status">
		<strong>Rebuilt · {session.rebuilt.status?.replaceAll('_', ' ') ?? 'unresolved'}</strong>
		{#if comparison.compared}
			<span>Largest absolute differences</span>
			<span>
				{diff(comparison.max_delta_mw)} MW{#if detail.mode === 'ac'}
					· {diff(comparison.max_delta_mvar)} MVAr · {diff(comparison.max_delta_pu)} pu{/if}
			</span>
		{:else}
			<span class="warn">The two solves lack matching status or comparable measurements.</span>
		{/if}
	</div>
{/if}
{#if row.count}
	<details open>
		<summary>{row.count} {row.count === 1 ? 'violation' : 'violations'}</summary>
		{#each flagged.slice(0, 6) as v, i (i)}
			<p>
				{@render branch(v.line)} · {num(v.post_mw)} MW · {v.post_loading == null
					? 'no finite multiple'
					: percent(v.post_loading)}
			</p>
		{/each}
		{#each interfaces.slice(0, 6) as v, i (i)}
			<p>Interface {v.interface} · {num(v.post_mw)} MW · {percent(v.post_loading)}</p>
		{/each}
		{#each voltageIssues.slice(0, 6) as v, i (i)}
			<p>Bus {v.bus} · {v.issue} · {num(v.vm, 5)} pu · limit {num(v.limit, 5)} pu</p>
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
				bind:value={show}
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
	<p>
		Base → post-event{detail.mode === 'ac' && show === 'flows'
			? ' · power entering each terminal'
			: ''}
	</p>
	{#each rows.slice(page, page + step) as item, i (i)}
		<div class="values">
			{#if 'bus' in item}
				<button class="link" onclick={() => session.bus(item.bus)}>Bus {item.bus}</button>
				<span>{num(voltages?.get(item.bus), 5)} → {num(item.vm, 5)} pu · {num(item.va_deg)}°</span>
			{:else}
				{@render branch(item.branch)}
				{#if 'pre_mw' in item}
					<span>{num(item.pre_mw)} → {num(item.post_mw)} MW · {percent(item.post_loading)}</span>
				{:else}
					{@const before = intact?.get(item.branch)}
					<span>From · {num(before?.p_from_mw)} → {num(item.p_from_mw)} MW</span>
					<span>{num(before?.q_from_mvar)} → {num(item.q_from_mvar)} MVAr</span>
					<span>To · {num(before?.p_to_mw)} → {num(item.p_to_mw)} MW</span>
					<span>
						{num(before?.q_to_mvar)} → {num(item.q_to_mvar)} MVAr · {percent(item.loading)}
					</span>
				{/if}
			{/if}
		</div>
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
