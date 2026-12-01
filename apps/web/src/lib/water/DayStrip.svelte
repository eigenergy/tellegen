<script lang="ts">
	import type { HourTotals } from './day.js';
	import { whole } from './numbers.js';

	/** The modelled day, hour by hour: the grid's demand with the data centers on it, and
	 * the solar the sun allows. Both from zero on one scale. */
	let { hours, addedMw }: { hours: readonly HourTotals[]; addedMw: number } = $props();

	const W = 320;
	const H = 104;
	const TOP = 4;
	const BOTTOM = 18;
	const plotH = H - TOP - BOTTOM;
	const n = $derived(hours.length);
	/** Room on the left for the levels. */
	const L = 42;
	const x = (h: number) => L + (h / n) * (W - L);
	const top = $derived(
		Math.max(1, ...hours.map((h) => h.demandMw + addedMw), ...hours.map((h) => h.solarMw)) * 1.08
	);
	const y = (v: number) => TOP + plotH * (1 - v / top);
	/** Round levels for the grid lines: 1, 2 or 5 times a power of ten, two or three of them. */
	const levels = $derived.by(() => {
		const peak = top / 1.08;
		let step = 10 ** Math.floor(Math.log10(peak));
		if (peak / step < 2) step /= 2;
		const out = [];
		for (let v = step; v <= peak * 1.04; v += step) out.push(v);
		return out;
	});
	const gw = (v: number) => `${+(v / 1000).toFixed(1)} GW`;
	/** A step line through each hour's value, held across the hour. */
	const steps = (value: (h: HourTotals) => number) =>
		hours.map((h, i) => `${i ? 'L' : 'M'}${x(i)} ${y(value(h))} H${x(i + 1)}`).join(' ');
	const demand = $derived(steps((h) => h.demandMw + addedMw));
	const solar = $derived(`${steps((h) => h.solarMw)} V${y(0)} H${x(0)} Z`);

	let hover = $state<number | null>(null);
	function move(event: PointerEvent) {
		const box = (event.currentTarget as SVGElement).getBoundingClientRect();
		const h = Math.floor((((event.clientX - box.left) / box.width) * W - L) / ((W - L) / n));
		hover = Math.max(0, Math.min(n - 1, h));
	}
	const clock = (h: number) => `${String(h).padStart(2, '0')}:00`;
	const shown = $derived(hover === null ? null : hours[hover]);
</script>

<figure class="day">
	<figcaption>
		{#if shown && hover !== null}
			<span class="hour">{clock(hover)}</span>
			<span><i class="demand"></i>Demand {whole(shown.demandMw + addedMw)} MW</span>
			<span><i class="solar"></i>Solar {whole(shown.solarMw)} MW</span>
		{:else}
			<span><i class="demand"></i>Demand</span>
			<span><i class="solar"></i>Solar</span>
			<span class="added">Data centers {whole(addedMw)} MW all day</span>
		{/if}
	</figcaption>
	<svg
		viewBox="0 0 {W} {H}"
		role="img"
		aria-label="Demand and solar through the day"
		onpointermove={move}
		onpointerleave={() => (hover = null)}
	>
		{#each levels as v (v)}
			<line class="grid" x1={L} x2={W} y1={y(v)} y2={y(v)} />
			<text class="level" x={L - 4} y={y(v) + 4}>{gw(v)}</text>
		{/each}
		<path class="solar-area" d={solar} />
		<path class="demand-line" d={demand} />
		<line class="axis" x1={L} x2={W} y1={y(0)} y2={y(0)} />
		{#if hover !== null}
			<rect class="hover" x={x(hover)} y={TOP} width={(W - L) / n} height={plotH} />
		{/if}
		{#each [0, 6, 12, 18] as h (h)}
			<text x={x(h) + 1} y={H - 4}>{h === 12 ? 'Noon' : clock(h)}</text>
		{/each}
	</svg>
</figure>

<style>
	.day {
		--power: #a87400;
		margin: 0;
	}
	:global([data-theme='dark']) .day {
		--power: #f2c14e;
	}
	figcaption {
		display: flex;
		flex-wrap: wrap;
		gap: 2px var(--space-lg);
		min-height: 1.4em;
		margin-bottom: 4px;
		font-size: var(--fs-label);
		color: var(--text-secondary);
		font-variant-numeric: tabular-nums;
	}
	.hour {
		font-weight: 600;
		color: var(--text-primary);
	}
	.added {
		margin-left: auto;
	}
	i {
		display: inline-block;
		width: 10px;
		margin-right: 5px;
		vertical-align: middle;
	}
	i.demand {
		height: 2px;
		background: var(--text-primary);
	}
	i.solar {
		height: 8px;
		border-radius: 2px;
		background: var(--power);
		opacity: 0.6;
	}
	svg {
		display: block;
		width: 100%;
		height: auto;
		touch-action: pan-y;
	}
	.grid {
		stroke: var(--line);
		stroke-width: 1;
		stroke-dasharray: 2 3;
	}
	.axis {
		stroke: var(--border-strong);
		stroke-width: 1;
	}
	.solar-area {
		fill: var(--power);
		opacity: 0.45;
	}
	.demand-line {
		fill: none;
		stroke: var(--text-primary);
		stroke-width: 2;
		stroke-linejoin: round;
	}
	.hover {
		fill: var(--text-primary);
		opacity: 0.08;
	}
	text {
		fill: var(--text-secondary);
		font-size: 11px;
	}
	.level {
		text-anchor: end;
	}
</style>
