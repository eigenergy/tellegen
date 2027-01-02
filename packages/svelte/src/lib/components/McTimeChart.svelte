<script lang="ts">
	/** A time simulation over its whole length. The selected bus has one line
	 * per phase, over the range of all buses. Without one, all buses show. */
	import { quantity } from '../format.js';
	import { phaseCss } from '../multiconductor.js';
	import { durationLabel } from '../water.svelte.js';
	import type { MulticonductorCase } from '../state.svelte.js';
	import TraceChart, { type TraceBand, type TraceSeries } from './dynamics/TraceChart.svelte';
	import { uiTheme } from './ui-theme.js';

	let { mc, height = 150 }: { mc: MulticonductorCase; height?: number } = $props();

	const theme = uiTheme();
	const sim = $derived(mc.time);
	const bus = $derived(sim.selected);
	const hours = $derived(sim.times.map((t) => t / 3600));
	const pu = (value: number) => value.toFixed(3);
	/** What the chart's axis counts in: volts for a bus with a rated voltage. */
	const scale = $derived(bus ? bus.rated : 1);
	const feeder = $derived(scale === null ? null : sim.feeder);
	const bands = $derived.by((): TraceBand[] => {
		if (!feeder || scale === null) return [];
		const volts = (values: Float32Array) => (scale === 1 ? values : values.map((v) => v * scale));
		const shade = { color: '--ink', label: 'All buses', alpha: 0.1 };
		return [
			{ ...shade, lo: volts(feeder.lowest), hi: volts(feeder.highest) },
			{ ...shade, lo: volts(feeder.p5), hi: volts(feeder.p95) }
		];
	});
	const refLines = $derived.by(() => {
		if (scale === null) return [];
		const { low, high } = sim.limits ?? { low: -Infinity, high: Infinity };
		return [
			{ value: scale, label: '', color: '--text-tertiary' },
			...[low, high]
				.filter(Number.isFinite)
				.map((v) => ({ value: v * scale, label: '', color: '--alarm' }))
		];
	});
	const limitsText = $derived.by(() => {
		const { lowLimit: low, highLimit: high } = sim;
		if (!sim.limits) return '';
		if (low === null) return `above ${high} pu`;
		return high === null ? `below ${low} pu` : `outside ${low} to ${high} pu`;
	});
	const median = $derived.by((): TraceSeries[] =>
		feeder
			? [{ key: 'median', label: 'Median', data: feeder.median, color: '--accent', width: 1.8 }]
			: []
	);
	const phases = $derived(
		(bus?.traces ?? []).map((t): TraceSeries => ({
			key: t.terminal,
			label: t.label,
			data: t.volts,
			color: phaseCss(t.terminal, theme.current),
			width: 1.8
		}))
	);
	const end = $derived(sim.duration / 3600);

	function seek(t: number) {
		const at = sim.stepAt(t * 3600);
		const next = Math.min(at + 1, hours.length - 1);
		sim.seek(t - hours[at] > hours[next] - t ? next : at);
	}
</script>

{#snippet chart(series: TraceSeries[], unit: string, ariaLabel: string)}
	<TraceChart
		time={hours}
		{series}
		band={bands}
		{refLines}
		{unit}
		timeUnit="h"
		xRange={[0, end]}
		playhead={hours[sim.stepIndex]}
		{ariaLabel}
		{height}
		onseek={seek}
	/>
{/snippet}

{#if bus}
	<div class="bus" data-testid="mc-time-chart">
		<div class="head">
			<strong>Bus <span class="mono">{bus.bus}</span></strong>
			{#each bus.traces as t (t.terminal)}
				<span class="value">
					<i style:background={phaseCss(t.terminal, theme.current)}></i>{t.label}
					<span class="mono">{quantity(t.volts[sim.stepIndex], 'V')}</span>
					{#if bus.rated}<span class="dim">{pu(t.volts[sim.stepIndex] / bus.rated)} pu</span>{/if}
				</span>
			{/each}
			{#if bus.range}
				<span class="dim">
					Whole run {pu(bus.range.lowest)} to {pu(bus.range.highest)} pu{#if sim.outside},
						{durationLabel(sim.outside.buses.get(bus.bus) ?? 0)}
						{limitsText}{/if}
				</span>
			{/if}
			{#if feeder}<span class="dim">Shaded: all buses</span>{/if}
			{#if bus.rated && bus.traces.length}
				<span class="dim">Dashed: rated {quantity(bus.rated, 'V')}</span>
			{/if}
			{#if sim.feeder}
				<button type="button" onclick={() => (mc.selectedBusId = null)}>Show all buses</button>
			{/if}
		</div>
		{#if bus.traces.length}
			{@render chart(phases, 'V', `Phase voltages at bus ${bus.bus}`)}
		{:else}
			<p>This bus was not recorded. Run the simulation again to record it.</p>
		{/if}
	</div>
{:else if feeder}
	<div class="bus" data-testid="mc-time-overview">
		<div class="head">
			<strong>All buses</strong>
			<span class="value">
				Lowest <span class="mono">{pu(feeder.lowest[sim.stepIndex])}</span>
			</span>
			<span class="value">
				<i style:background="var(--accent)"></i>Median
				<span class="mono">{pu(feeder.median[sim.stepIndex])}</span>
			</span>
			<span class="value">
				Highest <span class="mono">{pu(feeder.highest[sim.stepIndex])}</span> pu
			</span>
			<span class="dim">Shaded: lowest to highest phase voltage, darker for the middle 90%</span>
			{#if sim.outside}
				<span class="dim">{durationLabel(sim.outside.total)} {limitsText}</span>
			{/if}
		</div>
		{@render chart(median, 'pu', 'Voltages of all buses')}
	</div>
{/if}

<style>
	.bus {
		min-width: 0;
	}
	.head {
		display: flex;
		flex-wrap: wrap;
		gap: 4px 16px;
		align-items: baseline;
		margin-bottom: 4px;
	}
	.value {
		white-space: nowrap;
		font-variant-numeric: tabular-nums;
	}
	i {
		display: inline-block;
		width: 12px;
		height: 3px;
		margin-right: 5px;
		vertical-align: middle;
	}
	button {
		margin-left: auto;
		padding: 0;
		font: inherit;
		color: var(--ink);
		text-decoration: underline;
		text-underline-offset: 2px;
		cursor: pointer;
		background: none;
		border: 0;
	}
	button:focus-visible {
		outline: 2px solid var(--accent);
		outline-offset: 2px;
	}
	.dim,
	p {
		color: var(--text-secondary);
	}
	p {
		margin: 4px 0;
	}
</style>
