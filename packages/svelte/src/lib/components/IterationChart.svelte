<script lang="ts">
	import { iterationPlot, plotBounds, type IterationSample } from '../iteration-trace.js';

	let {
		iterations,
		constraintTolerance,
		live,
		selectedIndex,
		metric = 'inf_pr'
	}: {
		iterations: readonly IterationSample[];
		constraintTolerance?: number;
		live?: boolean;
		selectedIndex?: number;
		metric?: 'inf_pr' | 'inf_du';
	} = $props();

	const { hasTolerance, first, last, ordered, top, floor, segments, phases, xAt } = $derived(
		iterationPlot(iterations, constraintTolerance, metric)
	);
	const streaming = $derived(live ?? hasTolerance);
	const cursor = $derived(selectedIndex === undefined ? undefined : iterations[selectedIndex]);
	const axis = $derived(ordered ? 'iteration' : 'report');
	const quantity = $derived(
		metric === 'inf_du' ? 'Dual infeasibility' : hasTolerance ? 'Infeasibility' : 'Error'
	);
	const marked = $derived(phases.length > 1 || phases[0]?.name !== 'Regular');
	const description = $derived(
		hasTolerance
			? `${streaming ? 'Live ' + quantity.toLowerCase() : quantity} from ${axis} ${first} to ${last}, ${metric === 'inf_pr' ? 'solver tolerance' : 'floor'} ${floor.toExponential()}`
			: `${quantity} by ${axis}, ${iterations.length} ${axis}s`
	);
	const W = 300;
	const H = 104;
	const { left: L, right: R, top: T, bottom: B } = plotBounds;
</script>

{#if iterations.length >= 2 && segments.length}
	<svg
		viewBox="0 0 {W} {H}"
		role="img"
		aria-label={description +
			(marked ? ', ' + phases.map((p) => `${p.name} at ${axis} ${p.at}`).join(', ') : '')}
	>
		<text class="label" x={L} y="11">{quantity} by {axis}</text>
		<line class="axis" x1={L} y1={T} x2={L} y2={B} />
		<line class="axis" x1={L} y1={B} x2={R} y2={B} />
		<text class="label" x={L - 5} y={T + 4} text-anchor="end">{top ? `1e${top}` : '1'}</text>
		<text class="label" x={L - 5} y={B + 4} text-anchor="end">
			{hasTolerance ? floor.toExponential() : '10⁻⁹'}
		</text>
		<text class="label" x={L} y={H - 6} text-anchor="middle">{first}</text>
		<text class="label" x={R} y={H - 6} text-anchor="end">{last}</text>
		{#each phases.slice(1) as phase}
			<line class="transition" x1={phase.x} x2={phase.x} y1={T} y2={B}>
				<title>{phase.name} at {axis} {phase.at}</title>
			</line>
		{/each}
		{#each segments as segment}
			{#if segment.points.length === 1}
				<circle cx={segment.x} cy={segment.y} r="2.3" />
			{:else}
				<polyline
					class={{ live: streaming || selectedIndex !== undefined }}
					points={segment.points.join(' ')}
					pathLength="1"
				/>
			{/if}
		{/each}
		{#if cursor && selectedIndex !== undefined}
			<line class="cursor" x1={xAt(selectedIndex)} x2={xAt(selectedIndex)} y1={T} y2={B} />
		{/if}
	</svg>
	{#if marked}
		<div class="phases" aria-hidden="true">
			{phases.map((p) => `${p.at} · ${p.name}`).join(' → ')}
		</div>
	{/if}
{/if}

<style>
	svg {
		display: block;
		width: 100%;
		height: auto;
		margin-bottom: var(--space-xs);
	}

	.cursor {
		stroke: var(--accent, currentColor);
		stroke-width: 1.5;
	}

	.transition {
		stroke: var(--text-secondary, currentColor);
		stroke-dasharray: 3 2;
	}

	circle {
		fill: var(--series-1, currentColor);
	}

	.phases {
		color: var(--text-secondary, currentColor);
		font-size: var(--fs-label, 12px);
		font-variant-numeric: tabular-nums;
		overflow-wrap: anywhere;
	}

	.axis {
		stroke: var(--line, currentColor);
		stroke-width: 1;
	}

	.label {
		fill: var(--text-secondary, currentColor);
		font-family: var(--font-narrow, system-ui);
		font-size: var(--fs-label, 12px);
		font-variant-numeric: tabular-nums;
	}

	polyline {
		fill: none;
		stroke: var(--series-1, currentColor);
		stroke-width: 1.8;
		stroke-linejoin: round;
	}

	:global(.tellegen[data-motion]) polyline:not(.live) {
		stroke-dasharray: 1;
		stroke-dashoffset: 1;
		animation: sparkline-draw var(--dur-slow, 0s) var(--ease-out, ease-out) forwards;
	}

	@keyframes sparkline-draw {
		to {
			stroke-dashoffset: 0;
		}
	}

	@media (prefers-reduced-motion: reduce) {
		:global(.tellegen[data-motion]) polyline:not(.live) {
			animation: none;
			stroke-dashoffset: 0;
		}
	}
</style>
