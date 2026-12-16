<script lang="ts">
	import type { McOpfReport, McOpfLimit } from '@tellegen/engine';
	import type { MulticonductorCase } from '../state.svelte.js';
	import { quantity } from '../format.js';
	import { getController } from '../context.svelte.js';
	import { dispatchBar } from '../diagram/phase-bars.js';
	import { deviceIndex, binding, groups, stateLabel, unit } from '../diagram/dispatch-insights.js';
	import McDispatchRows from './McDispatchRows.svelte';
	import McDispatchMetrics from './McDispatchMetrics.svelte';
	let { mc, report }: { mc: MulticonductorCase; report: McOpfReport } = $props();
	const ctrl = getController();
	const analysis = $derived(report.analysis);
	const index = $derived(deviceIndex(report));
	const axes = ['active_w', 'reactive_var'] as const;
	const model = $derived(
		report.status === 'stopped' ? 'Iterate' : report.status === 'linear_estimate' ? 'Linear' : 'IVR'
	);
	const cost = $derived(report.objective === 'source_import' ? 'kW' : 'cost');
	const findings = $derived(
		Object.entries(groups).map(([key, title]) => ({
			key,
			title,
			rows: analysis.findings.filter((row) => row.group === key)
		}))
	);
	const point = $derived(report[mc.dispatch.view]);
	let filter = $state('all');
	function include(row: McOpfLimit) {
		switch (filter) {
			case 'binding':
				return binding(row);
			case 'risk':
				return row.checked_violation || row.state === 'violated';
			case 'hidden':
				return row.hidden_violation;
			case 'missing':
				return row.checked === null || row.state === 'not_enforced';
			default:
				return true;
		}
	}
	const devices = $derived(analysis.device_bounds.filter(include));
	const network = $derived(analysis.network_limits.filter(include));
	function numeric(v: number | null, signed = false) {
		return quantity(v, '', { figures: 6, signed });
	}
	function title(row: McOpfLimit) {
		const t = row.target;
		return `${t.owner} ${t.element} · ${t.location.replaceAll('_', ' ')} ${t.channel + 1} ${t.terminals.join('–')} · ${row.side} ${row.quantity.replaceAll('_', ' ')}`;
	}
	function reveal(kind: 'bus' | 'edge', id: string) {
		if (kind === 'bus') ctrl.selectMultiBus(mc.id, id);
		else ctrl.selectMultiEdge(mc.id, id);
		mc.revealSeq++;
	}
</script>

{#snippet linked(kind: 'bus' | 'edge', id: string, label: string)}
	<button
		class="link"
		aria-pressed={(kind === 'bus' ? mc.selectedBusId : mc.selectedEdgeId) === id}
		onclick={() => reveal(kind, id)}
	>
		{label}
	</button>
{/snippet}

{#snippet marginal(row: McOpfLimit)}
	{#if row.marginal !== null}
		<span>{numeric(row.marginal, true)} {cost}/{unit[row.quantity]}</span>
	{:else}
		<span>No marginal</span>
	{/if}
{/snippet}

{#snippet limits(label: string, rows: McOpfLimit[])}
	<McDispatchRows title={label} {rows} describe={(r) => title(r) + ' ' + stateLabel[r.state]}>
		{#snippet children(row)}
			{@const address = index.address(row.target)}
			{@const u = unit[row.quantity]}
			{#if address}
				{@render linked(address.kind, address.id, title(row))}
			{:else}
				<strong>{title(row)}</strong>
			{/if}
			<p>
				<strong>{stateLabel[row.state]}</strong> · {numeric(row.value)} / {numeric(row.limit)}
				{u}
			</p>
			<p>
				{#if row.checked === null}AC unchecked{:else}AC {numeric(row.checked)} {u}{/if}
				{#if row.hidden_violation}<strong>Hidden violation</strong>
				{:else if row.checked_violation}<strong>AC violation</strong>{/if}
			</p>
			{@render marginal(row)}
		{/snippet}
	</McDispatchRows>
{/snippet}

<section aria-label="Dispatch details">
	{#if mc.overviewInputs}<McDispatchMetrics graph={mc.overviewInputs} {report} />{/if}

	<h4>Control setpoints</h4>
	<p>
		Baseline → {model}. A circle marks the baseline and a solid tick marks the dispatch. Brackets
		mark active bounds.
	</p>
	<McDispatchRows
		title="Channels"
		rows={report.setpoints}
		describe={(r) => [r.target.kind, r.target.device, r.bus, ...r.terminals].join(' ')}
		open={report.setpoints.length <= 4}
	>
		{#snippet children(row)}
			{@render linked(
				'bus',
				row.bus,
				`${row.target.kind} ${row.target.device}, channel ${row.target.channel + 1} · ${row.bus} ${row.terminals.join('–')}`
			)}
			{#each axes as axis (axis)}
				{@const r = index.range(row, axis)}
				{@const bar = dispatchBar(r.low, r.high, r.before, r.after)}
				<p>
					{numeric(r.before)} → <strong>{numeric(r.after)} {unit[axis]}</strong> · Δ {numeric(
						r.after - r.before,
						true
					)}
				</p>
				<div class="track" aria-hidden="true">
					<span class="band" style:left={bar.lower + '%'} style:width={bar.upper - bar.lower + '%'}
					></span>
					<span class="before" style:left={bar.baseline + '%'}></span>
					<span class="after" style:left={bar.marker + '%'}></span>
					{#if binding(r.lower)}<span class="bracket" style:left={bar.lower + '%'}>[</span>{/if}
					{#if binding(r.upper)}<span class="bracket right" style:left={bar.upper + '%'}>
							]
						</span>{/if}
				</div>
				<p>
					{numeric(r.low)} to {numeric(r.high)}
					{unit[axis]}
					{r.low === r.high ? '· fixed' : ''}
				</p>
				{#each [r.lower, r.upper] as side, i (i)}
					{#if side && (binding(side) || side.state === 'violated')}
						<p>{side.side} · {stateLabel[side.state]} · {@render marginal(side)}</p>
					{/if}
				{/each}
			{/each}
		{/snippet}
	</McDispatchRows>
	<h4>Limits at the {model} point</h4>
	<p>
		Ranked by absolute marginal value. Each marginal estimates the local objective change for a unit
		increase in that bound.
	</p>
	{#if report.calculation === 'mc_ac_opf'}
		<p>Local marginal audit · {report.marginal_status?.replaceAll('_', ' ') ?? 'unavailable'}</p>
	{/if}
	<label>
		Show limits
		<select bind:value={filter}>
			<option value="all">All</option>
			<option value="binding">At limit and weakly active</option>
			<option value="risk">Model or AC violations</option>
			<option value="hidden">Hidden violations</option>
			<option value="missing">Unchecked or unenforced</option>
		</select>
	</label>
	{@render limits('Device bounds', devices)}
	{@render limits('Network limits', network)}

	<h4>Model assumptions</h4>
	{#each findings as group (group.key)}
		{#if group.rows.length}
			<McDispatchRows
				title={group.title}
				rows={group.rows}
				describe={(r) => [r.code, r.source, r.message].join(' ')}
			>
				{#snippet children(row)}
					<strong>{row.source ?? row.code}</strong>
					<p>{row.message}</p>
				{/snippet}
			</McDispatchRows>
		{/if}
	{/each}
	{#if !analysis.findings.length}<p>No findings reported.</p>{/if}

	{#if report.checked}
		<h4>Differences from the AC check</h4>
		<p>Signed {model} value minus the AC measurement, by terminal or conductor.</p>
		<McDispatchRows
			title="Voltage errors"
			rows={analysis.voltage_errors}
			describe={(r) => r.bus + ' ' + r.terminal}
		>
			{#snippet children(row)}
				{@render linked('bus', row.bus, row.bus + ' · ' + row.terminal)}
				<p>{numeric(row.estimate_v)} − {numeric(row.checked_v)} = {numeric(row.error_v, true)} V</p>
			{/snippet}
		</McDispatchRows>
		<McDispatchRows
			title="Conductor errors"
			rows={analysis.line_errors}
			describe={(r) => r.kind + ' ' + r.device}
		>
			{#snippet children(row)}
				{@render linked(
					'edge',
					row.device,
					`${row.kind} ${row.device} · conductor ${row.conductor + 1}`
				)}
				<p>
					From · {numeric(row.from_current_error_a, true)} A · {numeric(
						row.from_active_error_w,
						true
					)} W · {numeric(row.from_reactive_error_var, true)} var
				</p>
				<p>
					To · {numeric(row.to_current_error_a, true)} A · {numeric(row.to_active_error_w, true)} W ·
					{numeric(row.to_reactive_error_var, true)} var
				</p>
			{/snippet}
		</McDispatchRows>
	{/if}

	{#if point}
		<h4>
			Measurements · {mc.dispatch.view === 'point'
				? model
				: mc.dispatch.view === 'checked'
					? 'AC check'
					: 'Baseline'}
		</h4>
		<McDispatchRows
			title="Terminal voltages"
			rows={point.nodes}
			describe={(r) => r.bus + ' ' + r.terminal}
		>
			{#snippet children(row)}
				{@render linked('bus', row.bus, row.bus + ' · ' + row.terminal)}
				<p>
					{numeric(row.voltage_v)} V to ground · {row.angle_rad === null
						? 'No angle'
						: quantity((row.angle_rad * 180) / Math.PI, '°')}
				</p>
			{/snippet}
		</McDispatchRows>
		<McDispatchRows
			title="Conductor ends"
			rows={point.conductors}
			describe={(r) => [r.kind, r.device, r.from.bus, r.to.bus].join(' ')}
		>
			{#snippet children(row)}
				{@render linked(
					'edge',
					row.device,
					`${row.kind} ${row.device} · conductor ${row.conductor + 1}`
				)}
				{#each [row.from, row.to] as end, i (i)}
					<p>
						{i ? 'To' : 'From'}
						{end.bus}
						{end.terminal} · {numeric(end.current_a)} A · {numeric(end.p_w, true)} W · {numeric(
							end.q_var,
							true
						)} var
					</p>
				{/each}
			{/snippet}
		</McDispatchRows>
	{/if}
</section>

<style>
	section {
		font-size: 13px;
		line-height: 1.5;
		font-variant-numeric: tabular-nums;
		overflow-wrap: anywhere;
	}
	h4 {
		font-size: 14px;
		margin: 16px 0 6px;
	}
	p {
		font-size: 12px;
		margin: 5px 0;
		color: var(--text-secondary);
	}
	strong {
		color: var(--ink);
	}
	label {
		display: grid;
		gap: 3px;
		margin-block: 8px;
	}
	select {
		font: inherit;
		background: transparent;
		color: var(--ink);
		padding: 6px;
		border: 1px solid var(--line);
		border-radius: var(--radius-control);
	}
	.link {
		font: inherit;
		cursor: pointer;
		background: transparent;
		color: var(--ink);
		text-align: left;
		text-decoration: underline;
		text-underline-offset: 2px;
		padding: 4px 0;
		border: 0;
		overflow-wrap: anywhere;
	}
	.link[aria-pressed='true'] {
		font-weight: 650;
	}
	.track {
		position: relative;
		height: 4px;
		background: var(--line);
		margin: 12px 9px;
	}
	.track span {
		position: absolute;
		display: block;
	}
	.band {
		height: 4px;
		background: var(--text-secondary);
	}
	.before {
		height: 8px;
		width: 8px;
		border: 2px solid var(--ink);
		transform: translateX(-50%);
		top: -4px;
		border-radius: 50%;
	}
	.after {
		height: 14px;
		width: 3px;
		background: var(--accent-fill);
		top: -5px;
		transform: translateX(-50%);
	}
	.bracket {
		font: 600 17px/1 monospace;
		top: -7px;
		transform: translateX(-100%);
	}
	.bracket.right {
		transform: none;
	}
</style>
