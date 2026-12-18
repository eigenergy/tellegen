<script lang="ts">
	import { getController } from '../context.svelte.js';
	import { flowSize } from '../network-marks.js';
	import { readable } from '../format.js';
	import { lineReading } from '../diagram/line-reading.js';
	import { assessLoading, isDc, isRated, gaugeText } from '../diagram/transmission-results.js';

	const ctrl = getController();
	const saved = $derived(ctrl.app.studyView);
	const active = $derived(saved ? null : ctrl.activeSolvable);
	const branch = $derived(
		saved
			? saved.network.branches.find((b) => b.id === ctrl.app.selectedBranch)
			: ctrl.selectedBranchData
	);
	const solution = $derived(
		active?.failedCalculation || active?.solving ? null : ctrl.displayCase?.solution
	);
	// An operating point a panel inspects in place of the live solution (one
	// contingency of a study): the line reads from it alone, as the map does.
	const point = $derived(ctrl.inspectedPoint);
	const mark = $derived(point && branch ? point.branches.get(branch.id) : undefined);
	const out = $derived(mark?.state === 'out');
	const flow = $derived(
		point
			? out
				? undefined
				: mark?.reading?.flow
			: solution?.flows.find((f) => f.branch === branch?.id)
	);
	// A point's flows state both ends, so none is inferred as a DC result's is.
	const dc = $derived(
		point
			? point.unit === 'MW'
			: isDc(solution?.formulation ?? ctrl.displayCase?.formulation ?? ctrl.activeFormulation)
	);
	const reading = $derived(branch && lineReading(branch, flow, dc));
	const differentRatings = $derived(
		point?.baseRatingSet && point.baseRatingSet !== point.ratingSet
	);
	const base = $derived.by(() => {
		if (point) {
			const before = mark?.reading?.before;
			return before == null || reading?.load === undefined
				? undefined
				: {
						load: before,
						change: differentRatings
							? readable(mark?.change, point.unit, true)
							: readable((reading.load - before) * 100, 'pp', true)
					};
		}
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

{#if point && branch && (out || !flow)}
	<dl class="line-reading" aria-label="Selection values">
		<div>
			<dt>{point.point}</dt>
			<dd>{out ? 'Out of service' : 'No result'}</dd>
		</div>
	</dl>
{:else if reading && branch}
	{@const r = reading}
	<dl class={['line-reading', r.state]} aria-label="Selection values">
		{#if point}
			<div>
				<dt>Operating point</dt>
				<dd>{point.point}</dd>
			</div>
		{/if}
		<div class={['loading', { metered: r.load !== undefined }]}>
			<dt>Loading</dt>
			<dd title={r.load === undefined ? undefined : readable(r.load * 100, '%').exact}>
				{#if r.state === 'warning'}{'Near rating, '}
				{:else if r.state === 'at-limit'}{'At rating, '}
				{:else if r.state === 'violation'}{'Over rating, '}
				{/if}<strong>
					{point && flow?.loading_info?.rating == null
						? dc
							? 'Unrated'
							: 'Unmonitored'
						: point && flow?.loading_info?.rating === 0
							? 'Zero rating'
							: r.loading}
				</strong>
				{#if r.load !== undefined}
					<span class="scale" aria-hidden="true">
						<i style:width={Math.min(r.load * 100, 100) + '%'}></i>
						{#if base && !differentRatings && base.load <= 1}<b style:left={base.load * 100 + '%'}
							></b>{/if}
					</span>
				{/if}
			</dd>
		</div>
		{#if r.load !== undefined}
			{#if base}
				<div>
					<dt>
						{(point ? 'Base case' : 'Base') +
							(differentRatings ? ', rating ' + point?.baseRatingSet : '') +
							' ' +
							gaugeText(base.load)}
					</dt>
					<dd title={base.change.exact + (differentRatings ? '' : ' (percentage points)')}>
						{base.change.text}
					</dd>
				</div>
			{/if}
		{/if}
		{#if branch.status === 1}
			<div>
				<dt>
					Flow{#if r.direction !== '—'}, {r.direction}{/if}
				</dt>
				<dd title={r.power.exact}>{r.power.text}</dd>
			</div>
			{#if point && flow && !dc}
				<div>
					<dt>Apparent power</dt>
					<dd>{readable(flowSize(flow), 'MVA').text}</dd>
				</div>
			{/if}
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
						Rating{point?.ratingSet ? ' ' + point.ratingSet : ''}{#if r.limitingBus != null},
							limiting end {r.limitingBus}{/if}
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
