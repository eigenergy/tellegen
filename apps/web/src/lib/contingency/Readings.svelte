<script lang="ts">
	import type {
		ContingencyDetail,
		ContingencyInspection,
		ContingencyResult,
		ContingencyOperatingPoint
	} from '@tellegen/engine';
	import {
		LineSample,
		LOADING_TOLERANCE,
		MarksKey,
		contingencyMarks,
		flowSize,
		getPanelLayout,
		overRating
	} from '@tellegen/svelte';
	import { DisplayControls, SensitivityReadout } from '@tellegen/svelte/components';
	import type { OutageStudy } from './session.svelte.js';
	import { label, num, percent, readings as read, type EventRow } from './study.js';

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

	const intact = $derived(
		base.mode === 'ac' ? new Map(base.branches.map((b) => [b.branch, b])) : undefined
	);
	const voltages = $derived(
		base.mode === 'ac' ? new Map(base.buses.map((b) => [b.bus, b.vm])) : undefined
	);
	/** Each branch as the study solved it under this contingency: the one
	 * source of the table's loadings and of what the map draws. */
	const solved = $derived(new Map(read(detail, base, report, equipment).map((r) => [r.branch, r])));
	const readings = $derived(detail.flows.filter((f) => solved.has(f.branch)));
	const comparison = $derived(session.verification);
	let term = $state('');
	let page = $state(0);
	const flagged = $derived(
		report.violations.filter((v) => ('case' in v ? v.case : v.outage) === row.id)
	);
	/** Branches over the rating the study measured them against. The report's
	 * own list follows its threshold, which need not be 100%. */
	const over = $derived(
		new Set([...solved.values()].filter((r) => overRating(r.flow)).map((r) => r.branch))
	);
	const reported = $derived(new Set(flagged.map((v) => v.line)));
	const unreported = $derived([...over].filter((k) => !reported.has(k)));
	const belowThreshold = $derived(
		row.status === 'screened' &&
			unreported.every((k) => {
				const flow = solved.get(k)!.flow;
				const rating = flow.loading_info?.rating;
				return rating != null && rating > 0 && flow.loading < report.threshold;
			})
	);
	/** What a branch's size is measured in: an AC study reads apparent power. */
	const unit = $derived(detail.mode === 'ac' ? 'MVA' : 'MW');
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
		// The branches the contingency affects most come first, after the worst loaded.
		const moved = (f: (typeof matches)[number]) => {
			if ('pre_mw' in f) return Math.abs(f.post_mw - f.pre_mw);
			const r = solved.get(f.branch);
			return r && r.beforeSize != null ? Math.abs(flowSize(r.flow) - r.beforeSize) : 0;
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

	// The contingency on the map: the branches it takes out as empty channels
	// and every branch the study reads at its post-contingency flow, loading
	// and rating. The map then draws this operating point in place of the live
	// solution.
	const marks = $derived.by(() => {
		const id = (k: number) => session.branch(equipment.get(k));
		return contingencyMarks(session.c.id, {
			label: 'Contingency ' + (row.index + 1),
			ratingSet: report.rating.toUpperCase(),
			baseRatingSet: report.basis === 'ac' ? report.base_rating.toUpperCase() : undefined,
			voltages:
				detail.mode === 'ac' && (status === 'screened' || status === 'island_dropped')
					? new Map(
							detail.voltages
								.filter((b) => Number.isFinite(b.vm) && Number.isFinite(b.va_deg))
								.map((b) => [b.bus, b])
						)
					: undefined,
			out: outages.map(id).filter((k) => k != null),
			readings: [...solved.values()].flatMap((r) => {
				const branch = id(r.branch);
				return branch == null ? [] : [{ ...r, branch, flow: { ...r.flow, branch } }];
			}),
			unit
		});
	});
	// A panel behind another tab of its dock stays mounted. The map shows the
	// contingency only while this panel is in view, and again when it returns.
	const layout = getPanelLayout();
	const diagram = $derived(!session.ctrl.drawnOnMap);

	// A pick in the table or drawing can leave the reading above the
	// visible part of a short sheet. Reveal just that selection.
	function revealReading(node: HTMLElement) {
		$effect(() => {
			if (!diagram && !layout.compact) return;
			void [session.ctrl.app.selectedBus, session.ctrl.app.selectedBranch];
			const frame = requestAnimationFrame(() => node.scrollIntoView({ block: 'nearest' }));
			return () => cancelAnimationFrame(frame);
		});
	}
	$effect(() => {
		if (!layout.visible('contingencies') || session.ctrl.app.zen) return;
		const app = session.ctrl.app;
		const drawn = marks;
		app.networkMarks = drawn;
		return () => {
			if (app.networkMarks === drawn) {
				app.networkMarks = null;
				queueMicrotask(() => session.ctrl.resumeSelection(session.c));
			}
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

{#snippet sample(k: number)}
	{@const r = solved.get(k)}
	{@const rating = r?.flow.loading_info?.rating ?? 0}
	{#if r && rating > 0}
		{@const branch = session.branch(equipment.get(k))}
		<LineSample
			{diagram}
			{rating}
			loading={r.flow.loading}
			mark={branch == null ? undefined : marks.branches.get(branch)}
			markScale={marks.scale}
		/>
	{/if}
{/snippet}

<div class="actions">
	<strong>Contingency {row.index + 1}{row.branch === undefined ? ', ' + row.name : ''}</strong>
	<span class="actions">
		<button
			disabled={!!session.busy}
			title="Rebuild the case and solve this contingency again"
			onclick={() => session.verify()}
		>
			Verify contingency
		</button>
		<button disabled={!!session.busy} onclick={() => session.close()}>Close</button>
	</span>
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
{#if session.ctrl.inspectedPoint === marks && !layout.selectionInspectorShown && (!diagram || !layout.diagramInspector) && (session.ctrl.app.selectedBus !== null || session.ctrl.app.selectedBranch !== null)}
	<section aria-label="Selected equipment" style:scroll-margin-block="18px" use:revealReading>
		<SensitivityReadout />
	</section>
{/if}
{#if session.ctrl.inspectedPoint === marks && !layout.keyOnMap && session.ctrl.drawnOnMap}
	<DisplayControls flowDirections linesOnly />
{/if}
{#if marks.branches.size}<MarksKey {marks} {diagram} />{/if}
{#if row.status === 'prefiltered'}
	<p class="warn">
		The DC prefilter skipped this contingency.
		{#if status === 'screened' || status === 'island_dropped'}
			The separate AC solve found {over.size} {over.size === 1 ? 'branch' : 'branches'} over rating.
		{/if}
	</p>
{:else if unreported.length}
	<p class="warn">
		{unreported.length}
		{unreported.length === 1 ? 'branch' : 'branches'} over rating,
		{#if belowThreshold}
			omitted by the {percent(report.threshold)} reporting threshold
		{:else}
			absent from the screening report
		{/if}
	</p>
{/if}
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
		<summary>
			{#if voltageIssues.length}
				{row.count} reported limits
			{:else}
				{row.count} reported at the {percent(report.threshold)} threshold
			{/if}
		</summary>
		{#if flagged.length || interfaces.length}
			<table aria-label="Reported limits">
				<thead>
					<tr>
						<th scope="col">Limit</th><th scope="col">
							Post-contingency ({interfaces.length && unit !== 'MW' ? 'MVA or MW' : unit})
						</th><th scope="col">Loading</th>
					</tr>
				</thead><tbody>
					{#each flagged.slice(0, 6) as v, i (i)}
						{@const size = 'measured_mva' in v ? v.measured_mva : v.post_mw}
						<tr class="read">
							<th scope="row">{@render branch(v.line, true)}</th>
							<td class="figure" title="{num(size, 6)} {unit}">
								{num(size, 1)}<span class={{ 'sr-only': !interfaces.length || unit === 'MW' }}>
									{unit}
								</span>
							</td>
							<td
								class={[
									'figure',
									{ danger: v.post_loading == null || v.post_loading > 1 + LOADING_TOLERANCE }
								]}
							>
								{v.post_loading == null ? 'Zero rating' : percent(v.post_loading)}
							</td>
						</tr>
					{/each}
					{#each interfaces.slice(0, 6) as v, i (i)}
						<tr class="read">
							<th scope="row">Interface {v.interface}</th>
							<td class="figure" title="{num(v.post_mw, 6)} MW">
								{num(v.post_mw, 1)}<span class={{ 'sr-only': unit === 'MW' }}> MW</span>
							</td>
							<td
								class={[
									'figure',
									{ danger: v.post_loading == null || v.post_loading > 1 + LOADING_TOLERANCE }
								]}
							>
								{percent(v.post_loading)}
							</td>
						</tr>
					{/each}
				</tbody>
			</table>
		{/if}
		{#each voltageIssues.slice(0, 6) as v, i (i)}
			<div class="row">
				<span>Bus {v.bus}, {v.issue}</span>
				<span>{num(v.vm, 5)} pu, limit {num(v.limit, 5)} pu</span>
			</div>
		{/each}
		{#if [flagged, interfaces, voltageIssues].some((items) => items.length > 6)}<p>
				Showing six per category. Export the full report.
			</p>{/if}
	</details>
{/if}
{#if readings.length < detail.flows.length}
	<p class="warn">
		{detail.flows.length - readings.length} of {detail.flows.length} branch readings unavailable
	</p>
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
	{#if rows.length}
		<table
			class="measurements"
			aria-label={session.section === 'voltages' ? 'Bus voltages' : 'Branch flows'}
		>
			<thead>
				<tr>
					{#if session.section === 'voltages'}
						<th scope="col">Bus</th><th scope="col">Base case → post-contingency (pu)</th><th
							scope="col"
						>
							Angle
						</th>
					{:else}
						<th scope="col">Branch</th><th scope="col">Base case → post-contingency ({unit})</th><th
							scope="col"
						>
							Loading
						</th>
					{/if}
				</tr>
			</thead><tbody>
				{#each rows.slice(page, page + step) as item, i (i)}
					{#if 'bus' in item}
						<tr class="read">
							<th scope="row">
								<button class="link" onclick={() => session.bus(item.bus)}>Bus {item.bus}</button>
							</th>
							<td class="figure">
								{num(voltages?.get(item.bus), 5)} → {num(item.vm, 5)}<span class="sr-only">
									pu
								</span>
							</td>
							<td class="figure">{num(item.va_deg)}°</td>
						</tr>
					{:else if 'pre_mw' in item}
						{@const rating = solved.get(item.branch)?.flow.loading_info?.rating}
						<tr class="read">
							<th scope="row">{@render branch(item.branch, true)}</th>
							<td class="figure" title="{num(item.pre_mw, 6)} → {num(item.post_mw, 6)} MW">
								{num(item.pre_mw, 1)} → {num(item.post_mw, 1)}<span class="sr-only"> MW</span>
							</td>
							<td class={['figure', { danger: over.has(item.branch) }]}>
								{@render sample(item.branch)}
								{rating === 0
									? 'Zero rating'
									: rating == null
										? 'Unrated'
										: percent(item.post_loading)}
							</td>
						</tr>
					{:else}
						{@const r = solved.get(item.branch)}
						{@const before = intact?.get(item.branch)}
						{@const e = equipment.get(item.branch)}
						{@const to = r?.flow.loading_info?.limiting_end === 'to'}
						{@const size = r ? flowSize(r.flow) : null}
						<!-- The apparent power at the more loaded terminal, then that terminal's P and Q. -->
						<tr class="read">
							<th scope="row">{@render branch(item.branch, true)}</th>
							<td class="figure" title="{num(r?.beforeSize, 6)} → {num(size, 6)} MVA">
								{num(r?.beforeSize, 1)} → {num(size, 1)}<span class="sr-only"> MVA</span>
							</td>
							<td class={['figure', { danger: over.has(item.branch) }]}>
								{@render sample(item.branch)}
								{r?.flow.loading_info?.rating === 0
									? 'Zero rating'
									: r?.flow.loading_info?.rating == null
										? 'Unmonitored'
										: percent(item.loading)}
							</td>
						</tr>
						<tr class="terminal">
							<td colspan="3">
								Bus {to ? e?.to_bus : e?.from_bus},
								{num(to ? before?.p_to_mw : before?.p_from_mw, 1)} → {num(
									to ? item.p_to_mw : item.p_from_mw,
									1
								)} MW,
								{num(to ? before?.q_to_mvar : before?.q_from_mvar, 1)} → {num(
									to ? item.q_to_mvar : item.q_from_mvar,
									1
								)} MVAr
							</td>
						</tr>
					{/if}
				{/each}
			</tbody>
		</table>
	{:else}
		<p>No matching measurements.</p>
	{/if}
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
	<p>No post-contingency measurements are available.</p>
{/if}
