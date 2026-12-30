<script lang="ts">
	import type { SolveIteration } from '../api.js';

	let {
		iterations,
		constraintTolerance
	}: {
		iterations: readonly Pick<SolveIteration, 'iter' | 'inf_pr'>[];
		constraintTolerance?: number;
	} = $props();

	const live = $derived(constraintTolerance !== undefined);
	const first = $derived(live ? (iterations[0]?.iter ?? 0) : 1);
	const last = $derived(live ? (iterations.at(-1)?.iter ?? 0) : iterations.length);

	/** Drawn at its own aspect ratio, so the text keeps its shape at any panel width. */
	const W = 300;
	const H = 104;
	const T = 20;
	const R = 8;
	const B = 22;
	const L = 46;
	const PLOT_W = W - L - R;
	const PLOT_H = H - T - B;
	// Starting violations can exceed one. Round the live scale up to a decade.
	const top = $derived(
		live ? Math.ceil(Math.log10(Math.max(1, ...iterations.map((it) => it.inf_pr)))) : 0
	);
	const bottom = $derived(constraintTolerance ? Math.log10(constraintTolerance) : -9);

	const points = $derived.by(() => {
		if (iterations.length < 2 || last <= first) return '';
		const span = top - bottom;
		return iterations
			.map((it, k) => {
				const v = Number(it.inf_pr);
				const logv = Number.isFinite(v) && v > 0 ? Math.log10(v) : bottom;
				const clamped = Math.min(top, Math.max(bottom, logv));
				// Throttled reports can skip steps. Keep the solver's horizontal scale.
				const offset = live ? it.iter - first : k;
				const x = (L + (offset / (last - first)) * PLOT_W).toFixed(1);
				const y = (T + ((top - clamped) / span) * PLOT_H).toFixed(1);
				return `${x},${y}`;
			})
			.join(' ');
	});
</script>

{#if points}
	<svg
		viewBox="0 0 {W} {H}"
		role="img"
		aria-label={constraintTolerance
			? `Live infeasibility from iteration ${first} to ${last}, solver tolerance ${constraintTolerance.toExponential()}`
			: `Error by iteration, ${iterations.length} iterations`}
	>
		<text class="label" x={L} y="11">{live ? 'Infeasibility by iteration' : 'Error by iteration'}</text>
		<line class="axis" x1={L} y1={T} x2={L} y2={H - B} />
		<line class="axis" x1={L} y1={H - B} x2={W - R} y2={H - B} />
		<text class="label" x={L - 5} y={T + 4} text-anchor="end">{top ? `1e${top}` : '1'}</text>
		<text class="label" x={L - 5} y={H - B + 4} text-anchor="end">
			{constraintTolerance?.toExponential() ?? '10⁻⁹'}
		</text>
		<text class="label" x={L} y={H - 6} text-anchor="middle">{first}</text>
		<text class="label" x={W - R} y={H - 6} text-anchor="end">{last}</text>
		<polyline class={{ live }} {points} pathLength="1" />
	</svg>
{/if}

<style>
	svg {
		display: block;
		width: 100%;
		height: auto;
		margin-bottom: var(--space-xs);
	}

	.axis {
		stroke: var(--line);
		stroke-width: 1;
	}

	.label {
		fill: var(--text-secondary);
		font-family: var(--font-sans);
		font-size: var(--fs-label);
		font-variant-numeric: tabular-nums;
	}

	polyline {
		fill: none;
		stroke: var(--accent);
		stroke-width: 1.8;
		stroke-linejoin: round;
		stroke-dasharray: 1;
		stroke-dashoffset: 1;
		animation: sparkline-draw var(--dur-slow) var(--ease-out) forwards;
	}

	polyline.live {
		animation: none;
		stroke-dashoffset: 0;
	}

	@keyframes sparkline-draw {
		to {
			stroke-dashoffset: 0;
		}
	}

	:global(.tellegen:not([data-motion])) polyline {
		animation: none;
		stroke-dashoffset: 0;
	}

	@media (prefers-reduced-motion: reduce) {
		polyline {
			animation: none;
			stroke-dashoffset: 0;
		}
	}
</style>
