<script lang="ts">
	import { MediaQuery } from 'svelte/reactivity';
	interface Series {
		name: string;
		color: string;
		values: (number | null)[];
		dashed?: boolean;
	}
	let {
		series,
		hour,
		label,
		precision = 1
	}: {
		series: Series[];
		hour: number;
		label: string;
		precision?: number;
	} = $props();
	const compact = new MediaQuery('(max-width: 480px)', false);
	const width = $derived(compact.current ? 350 : 610);
	const right = $derived(width - 17);
	const left = 52,
		top = 12,
		bottom = 89;
	const limits = $derived.by(() => {
		const values = series.flatMap((s) => s.values).filter((value) => value !== null);
		const min = Math.min(...values),
			max = Math.max(...values);
		const pad = Math.max((max - min) * 0.14, 0.5 * 10 ** -precision);
		return { low: Math.max(min >= 0 ? 0 : -Infinity, min - pad), high: max + pad };
	});
	const x = (h: number) => left + (h / 24) * (right - left);
	const y = (v: number) =>
		bottom - ((v - limits.low) / (limits.high - limits.low)) * (bottom - top);
	const ticks = $derived([limits.high, (limits.high + limits.low) / 2, limits.low]);
	function path(values: Array<number | null>) {
		const segments: string[] = [];
		for (const [i, value] of values.entries()) {
			if (value === null) continue;
			const start = i === 0 || values[i - 1] === null ? 'M' + x(i) + ' ' : 'V';
			segments.push(start + y(value) + 'H' + x(i + 1));
		}
		return segments.join(' ');
	}
</script>

<svg class="plot" viewBox={'0 0 ' + width + ' 112'} role="img" aria-label={label}>
	<rect x={x(hour)} y={top} width={x(1) - x(0)} height={bottom - top} fill="var(--selected-hour)" />
	{#each ticks as tick (tick)}
		<line x1={left} x2={right} y1={y(tick)} y2={y(tick)} stroke="var(--gridline)" />
		<text x={left - 6} y={y(tick) + 3.3} text-anchor="end">{tick.toFixed(precision)}</text>
	{/each}
	{#each [0, 6, 12, 18, 24] as tick (tick)}
		<text x={x(tick)} y="106" text-anchor="middle">{String(tick).padStart(2, '0')}</text>
	{/each}
	{#each series as s (s.name)}
		<path
			d={path(s.values)}
			fill="none"
			stroke={s.color}
			stroke-width={s.dashed ? 1.8 : 2.3}
			stroke-dasharray={s.dashed ? '5 3' : undefined}
			stroke-linejoin="round"
			vector-effect="non-scaling-stroke"
		/>
	{/each}
	<line
		x1={x(hour + 0.5)}
		x2={x(hour + 0.5)}
		y1={top}
		y2={bottom}
		stroke="var(--cursor)"
		stroke-dasharray="2 3"
	/>
</svg>
<div class="series-legend">
	{#each series as s (s.name)}
		<span><i class={{ dashed: s.dashed }} style:border-color={s.color}></i>{s.name}</span>
	{/each}
</div>

<style>
	.plot {
		display: block;
		width: 100%;
		height: auto;
		overflow: visible;
		margin: 3px 0;
	}
	.plot text {
		font: 11px var(--font-sans);
		fill: var(--muted);
	}
	.series-legend {
		display: flex;
		flex-wrap: wrap;
		gap: 4px 17px;
		margin: 0 0 0 4px;
	}
	.series-legend span {
		display: inline-flex;
		align-items: center;
		gap: 6px;
		color: var(--muted);
		font-size: 12px;
	}
	i {
		display: inline-block;
		width: 17px;
		border-top: 2px solid;
	}
	i.dashed {
		border-top-style: dashed;
	}
	@media (max-width: 480px) {
		.plot text {
			font-size: 11px;
		}
	}
</style>
