<script lang="ts">
	import type { RmsLinearResult } from '@tellegen/engine';
	import StatBoxes from '../StatBoxes.svelte';
	import { modeGenerators } from '../../dynamics/verdict.js';

	let {
		result,
		selected = $bindable(null)
	}: { result: RmsLinearResult; selected?: number | null } = $props();

	const W = 340;
	const H = 200;
	/** Plot area: room on the left for frequency ticks, above for the axis title, and
	 * below for the damping ticks and their title. */
	const L = 30;
	const R = 12;
	const T = 22;
	const B = 40;
	/** Count real modes and one of each conjugate pair before limiting the plot.
	 * Keep the original index for selection on the network. */
	const allModes = $derived(
		result.modes.map((m, i) => ({ ...m, i, unstable: m.re > 1e-6 })).filter((m) => m.im >= 0)
	);
	const unstable = $derived(allModes.filter((m) => m.unstable).length);
	const MIN_HZ = 0.05;
	const modes = $derived(allModes.filter((m) => m.freq_hz > MIN_HZ && Number.isFinite(m.damping)));
	const plottedUnstable = $derived(modes.filter((m) => m.unstable).length);
	/** Damping in percent along x, up to 30%: better damped modes sit on the right edge. */
	const CAP = 30;
	const dMin = $derived(Math.min(0, ...modes.map((m) => Math.floor(m.damping * 100))));
	const fMax = $derived(Math.ceil(Math.max(2, ...modes.map((m) => m.freq_hz))));
	const x = (pct: number) => L + ((Math.min(pct, CAP) - dMin) / (CAP - dMin)) * (W - L - R);
	const y = (f: number) => H - B - (f / fMax) * (H - B - T);
	/** Tick values, leaving out 0 when a negative minimum would crowd it. */
	const ticks = $derived(
		dMin < 0 && dMin > -4 ? [dMin, 5, 10, CAP] : [...new Set([dMin, 0, 5, 10, CAP])]
	);
	const table = $derived([...modes].sort((a, b) => a.damping - b.damping).slice(0, 12));
	const pct = (z: number) => `${(z * 100).toFixed(1)}%`;
	const stats = $derived([
		{
			label: 'Unstable modes',
			value: unstable.toLocaleString(),
			title: 'Includes real modes. Each conjugate pair counts once.',
			sub: modes.length && plottedUnstable < unstable ? `${plottedUnstable} plotted` : undefined,
			tone: unstable ? ('failure' as const) : undefined
		},
		{
			label: 'Lowest damping',
			value: table.length ? pct(table[0].damping) : '—',
			sub: table.length ? 'plotted modes' : undefined
		}
	]);
</script>

<StatBoxes {stats} label="Modes" />
{#if modes.length}
	<figure>
		<figcaption>Oscillatory modes above {MIN_HZ} Hz</figcaption>
		<svg
			viewBox="0 0 {W} {H}"
			role="img"
			aria-label="Oscillatory modes above {MIN_HZ} Hz ({modes.length} plotted, {plottedUnstable} unstable)"
		>
			<text class="title" x={L} y="12">Frequency (Hz)</text>
			{#each [5, 10] as d (d)}
				<line class="guide" x1={x(d)} x2={x(d)} y1={T} y2={H - B} />
			{/each}
			<line class="axis" x1={L} x2={L} y1={T} y2={H - B} />
			<line class="axis" x1={L} x2={W - R} y1={H - B} y2={H - B} />
			{#each modes as m (m.i)}
				<circle
					class={['pt', { sel: selected === m.i, bad: m.unstable }]}
					cx={x(m.damping * 100)}
					cy={y(m.freq_hz)}
					r={selected === m.i ? 4.5 : 3}
					role="button"
					tabindex="-1"
					aria-label="{m.freq_hz.toFixed(2)} Hz, damping {pct(m.damping)}"
					onclick={() => (selected = m.i)}
					onkeydown={(e) => e.key === 'Enter' && (selected = m.i)}
				/>
			{/each}
			<text class="tick" x={L - 5} y={y(fMax) + 4} text-anchor="end">{fMax}</text>
			<text class="tick" x={L - 5} y={y(0) + 4} text-anchor="end">0</text>
			{#each ticks as d (d)}
				<text
					class="tick"
					x={x(d)}
					y={H - B + 15}
					text-anchor={d === CAP ? 'end' : d === dMin && d < 0 ? 'start' : 'middle'}
				>
					{d}%{d === CAP ? '+' : ''}
				</text>
			{/each}
			<text class="title" x={(L + W - R) / 2} y={H - 6} text-anchor="middle">Damping</text>
		</svg>
	</figure>
	<table>
		<thead><tr><th>Frequency</th><th>Damping</th><th>Main generators</th></tr></thead>
		<tbody>
			{#each table as m (m.i)}
				<tr class={{ sel: selected === m.i }} onclick={() => (selected = m.i)}>
					<td class="num">{m.freq_hz.toFixed(2)} Hz</td>
					<td class={['num', { bad: m.unstable }]}>{pct(m.damping)}</td>
					<td>{modeGenerators(m.participation)}</td>
				</tr>
			{/each}
		</tbody>
	</table>
{:else}
	<p>No oscillatory modes above {MIN_HZ} Hz.</p>
{/if}

<style>
	figure {
		margin: 0;
	}
	figcaption,
	p {
		margin: 0;
		font-size: var(--fs-label);
		color: var(--text-secondary);
	}
	svg {
		display: block;
		width: 100%;
		height: auto;
		font-family: var(--font-sans);
	}
	.axis {
		stroke: var(--text-tertiary);
		stroke-width: 1;
	}
	.guide {
		stroke: var(--caution);
		stroke-dasharray: 3 3;
	}
	.tick,
	.title {
		fill: var(--text-secondary);
		font-size: var(--fs-label);
		font-variant-numeric: tabular-nums;
	}
	.pt {
		fill: var(--series-1);
		cursor: pointer;
	}
	.pt.bad {
		fill: var(--alarm);
	}
	.pt.sel {
		stroke: var(--ink);
		stroke-width: 1.5;
	}
	table {
		width: 100%;
		border-collapse: collapse;
		font-size: var(--fs-label);
		font-variant-numeric: tabular-nums;
	}
	th {
		font-weight: 600;
		color: var(--text-secondary);
		font-size: var(--fs-label);
	}
	th,
	td {
		text-align: left;
		padding: 4px 6px 4px 0;
		border-bottom: 1px solid var(--line);
		vertical-align: top;
	}
	.num {
		white-space: nowrap;
	}
	td.bad {
		color: var(--alarm);
	}
	tr.sel {
		background: var(--accent-soft);
	}
	tbody tr {
		cursor: pointer;
	}
</style>
