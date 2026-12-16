<script lang="ts">
	import { getController } from '../context.svelte.js';
	import { readable } from '../format.js';
	import { lineReading } from '../diagram/line-reading.js';
	import { assessLoading, isDc, isRated, gaugeText } from '../diagram/transmission-results.js';

	const ctrl = getController();
	const active = $derived(ctrl.activeSolvable);
	const branch = $derived(ctrl.selectedBranchData);
	const solution = $derived(active?.solution);
	const flow = $derived(solution?.flows.find((f) => f.branch === branch?.id));
	const dc = $derived(isDc(solution?.formulation ?? ctrl.activeFormulation));
	const reading = $derived(branch && lineReading(branch, flow, dc));
	const base = $derived.by(() => {
		const prior = active?.baseSolution;
		if (
			!branch ||
			!active ||
			!prior ||
			!solution ||
			solution === prior ||
			!ctrl.isPerturbed(active) ||
			prior.formulation !== solution.formulation ||
			reading?.load === undefined
		)
			return;
		const initial = prior.flows.find((f) => f.branch === branch.id);
		if (
			!initial ||
			initial.loading_info?.basis !== flow?.loading_info?.basis ||
			!isRated(assessLoading(initial, true))
		)
			return;
		return {
			load: initial.loading,
			change: readable((reading.load - initial.loading) * 100, 'pp', true)
		};
	});
</script>

{#if reading && branch}
	{@const r = reading}
	<dl class={['line-reading', r.state]} aria-label="Selection values">
		<div class={['loading', { metered: r.load !== undefined }]}>
			<dt>Loading</dt>
			<dd title={r.load === undefined ? undefined : readable(r.load * 100, '%').exact}>
				{#if r.state === 'warning'}Near rating ·
				{:else if r.state === 'at-limit'}At rating ·
				{:else if r.state === 'violation'}Over rating ·
				{/if}<strong>{r.loading}</strong>
				{#if r.load !== undefined}
					<span class="scale" aria-hidden="true">
						<i style:width={Math.min(r.load * 100, 100) + '%'}></i>
						{#if base && base.load <= 1}<b style:left={base.load * 100 + '%'}></b>{/if}
					</span>
				{/if}
			</dd>
		</div>
		{#if r.load !== undefined}
			{#if base}
				<div>
					<dt>Base {gaugeText(base.load)}</dt>
					<dd title={base.change.exact + ' (percentage points)'}>{base.change.text}</dd>
				</div>
			{/if}
		{/if}
		{#if branch.status === 1}
			<div>
				<dt>
					Flow{#if r.direction !== '—'}
						&nbsp;· {r.direction}{/if}
				</dt>
				<dd title={r.power.exact}>{r.power.text}</dd>
			</div>
			{#if !dc && flow}
				<div class="ends">
					<dt title="Positive into the line">Into line at {branch.from} / {branch.to}</dt>
					<dd>
						{readable(r.transfer.from, '', true).text} / {readable(r.transfer.to, 'MW', true).text}
					</dd>
				</div>
			{/if}
			{#if r.load !== undefined}
				<div>
					<dt>
						Rating{#if r.limitingBus != null}
							&nbsp;· limiting end {r.limitingBus}{/if}
					</dt>
					<dd title={r.rating.exact}>{r.rating.text}</dd>
				</div>
				<div>
					<dt>Margin to rating</dt>
					<dd title={r.margin.exact}>{r.margin.text}</dd>
				</div>
			{:else if flow?.loading_info?.rating_source === 'synthesized'}
				<div>
					<dt>Rating</dt>
					<dd>Synthesized</dd>
				</div>
			{/if}
		{/if}
	</dl>
{/if}

<style>
	.line-reading {
		--mark: var(--ink);
		display: grid;
		gap: var(--space-3xs);
		margin: var(--space-sm) 0;
		font-size: var(--fs-label);
		font-variant-numeric: tabular-nums;
	}
	.warning {
		--mark: var(--text-warning);
	}
	.at-limit,
	.violation {
		--mark: var(--text-danger);
	}
	div {
		display: flex;
		justify-content: space-between;
		align-items: baseline;
		gap: var(--space-xs);
	}
	dt {
		color: var(--text-secondary);
	}
	dd {
		text-align: right;
		margin: 0;
	}
	.loading dd {
		color: var(--mark);
	}
	strong {
		font-size: var(--fs-body);
		font-weight: 600;
	}
	.metered {
		position: relative;
		padding-bottom: 11px;
	}
	.scale {
		position: absolute;
		display: flex;
		inset: auto 0 4px;
		height: 4px;
		background: var(--line);
	}
	.scale i {
		height: 100%;
		background: var(--mark);
	}
	.scale b {
		position: absolute;
		top: -3px;
		height: 10px;
		width: 2px;
		margin-left: -1px;
		background: var(--ink);
		box-shadow: 0 0 0 1px var(--paper);
	}
	.ends {
		color: var(--text-secondary);
	}
</style>
