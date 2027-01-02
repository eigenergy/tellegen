<script lang="ts">
	/** A time simulation over its whole length. The selected bus has one line
	 * per phase, over the range of all buses. Without one, all buses show. */
	import { tick } from 'svelte';
	import { quantity } from '../format.js';
	import { durationCurve, type PhaseTrace } from '../mc-time-voltages.js';
	import { phaseCss } from '../multiconductor.js';
	import { durationLabel } from '../water.svelte.js';
	import type { MulticonductorCase } from '../state.svelte.js';
	import TraceChart, { type TraceBand, type TraceSeries } from './dynamics/TraceChart.svelte';
	import { uiTheme } from './ui-theme.js';

	let { mc, height = 150 }: { mc: MulticonductorCase; height?: number } = $props();

	const theme = uiTheme();
	let select = $state.raw<HTMLSelectElement | null>(null);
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
			...[low, high].filter(Number.isFinite).map((v) => ({
				value: v * scale,
				label: `Limit ${v} pu`,
				color: '--alarm',
				labelColor: '--text-danger'
			}))
		];
	});
	const limitsText = $derived.by(() => {
		const { lowLimit: low, highLimit: high } = sim;
		if (!sim.limits) return '';
		if (low === null) return `above ${high} pu`;
		return high === null ? `below ${low} pu` : `outside ${low} to ${high} pu`;
	});
	const compared = $derived(sim.comparison);
	const byDuration = $derived(sim.chart === 'duration');
	const line = (key: string, data: ArrayLike<number>, color: string): TraceSeries => ({
		key,
		label: key,
		data: byDuration ? durationCurve(data, hours.length) : data,
		color,
		width: 1.8
	});
	const other = (series: TraceSeries): TraceSeries => ({
		...series,
		key: `other ${series.key}`,
		dashed: true,
		width: 1.3,
		alpha: 0.8
	});
	const all = $derived.by((): TraceSeries[] => {
		if (!feeder) return [];
		const theirs = compared?.step === null ? compared.sim.feeder : null;
		return [
			line('median', feeder.median, '--accent'),
			...(theirs ? [other(line('median', theirs.median, '--accent'))] : []),
			...(byDuration
				? [line('highest', feeder.highest, '--ink'), line('lowest', feeder.lowest, '--ink')]
				: [])
		];
	});
	const phases = $derived.by((): TraceSeries[] => {
		const lines = (traces: PhaseTrace[]) =>
			traces.map((t) => line(t.terminal, t.volts, phaseCss(t.terminal, theme.current)));
		return [...lines(bus?.traces ?? []), ...lines(sim.comparedTraces).map(other)];
	});
	/** How far a phase is from the comparison at the shown step, per unit. */
	function change(trace: PhaseTrace): string {
		if (!compared || !bus?.rated) return '';
		const base = compared.step === null ? sim.comparedTraces : bus.traces;
		const was = base.find((t) => t.terminal === trace.terminal)?.volts[
			compared.step ?? sim.stepIndex
		];
		if (was === undefined) return '';
		const by = (trace.volts[sim.stepIndex] - was) / bus.rated;
		return ` (${by < 0 ? '−' : '+'}${Math.abs(by).toFixed(3)})`;
	}
	const share = $derived(hours.map((_, k) => (100 * (k + 1)) / hours.length));
	const end = $derived(sim.duration / 3600);

	function seek(t: number) {
		const at = sim.stepAt(t * 3600);
		const next = Math.min(at + 1, hours.length - 1);
		sim.seek(t - hours[at] > hours[next] - t ? next : at);
	}
</script>

{#snippet chart(series: TraceSeries[], unit: string, ariaLabel: string)}
	{#if byDuration}
		<TraceChart
			time={share}
			{series}
			{refLines}
			{unit}
			timeUnit="%"
			xRange={[0, 100]}
			playhead={null}
			ariaLabel="{ariaLabel}, as duration curves"
			{height}
		/>
	{:else}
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
	{/if}
{/snippet}

{#snippet kind()}
	<label>
		Chart
		<select bind:this={select} bind:value={sim.chart}>
			<option value="time">Over time</option>
			<option value="duration">Duration curve</option>
		</select>
	</label>
{/snippet}
{#snippet reading()}
	{#if byDuration}
		<span class="dim">Share of the run at or above each voltage</span>
	{/if}
	{#if compared?.step === null}<span class="dim">Dashed lines: {compared.label}</span>{/if}
{/snippet}

{#if bus}
	<div class="bus" data-testid="mc-time-chart">
		<div class="head">
			<strong>Bus <span class="mono">{bus.bus}</span></strong>
			{#each bus.traces as t (t.terminal)}
				<span class="value">
					<i style:background={phaseCss(t.terminal, theme.current)}></i>{t.label}
					{#if !byDuration}
						<span class="mono">{quantity(t.volts[sim.stepIndex], 'V')}</span>
						{#if bus.rated}<span class="dim">
								{pu(t.volts[sim.stepIndex] / bus.rated)} pu{change(t)}
							</span>{/if}
					{/if}
				</span>
			{/each}
			{#if bus.range}
				<span class="dim">
					Whole run {pu(bus.range.lowest)} to {pu(bus.range.highest)} pu{#if sim.outside},
						{durationLabel(sim.outside.buses.get(bus.bus) ?? 0)}
						{limitsText}{/if}
				</span>
			{/if}
			{@render reading()}
			{#if feeder && !byDuration}<span class="dim">Shaded: all buses</span>{/if}
			{#if bus.rated && bus.traces.length}
				<span class="dim">Rated {quantity(bus.rated, 'V')}</span>
			{/if}
			<span class="tools">
				{@render kind()}
				{#if sim.feeder}
					<button
						type="button"
						onclick={async () => {
							mc.selectedBusId = null;
							// The button is gone: go on from the control beside it.
							await tick();
							select?.focus();
						}}
					>
						Show all buses
					</button>
				{/if}
			</span>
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
			{#if byDuration}
				<span class="dim">
					Highest, <i style:background="var(--accent)"></i>median and lowest phase voltage
				</span>
			{:else}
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
			{/if}
			{@render reading()}
			{#if sim.outside}
				<span class="dim">{durationLabel(sim.outside.total)} {limitsText}</span>
			{/if}
			<span class="tools">{@render kind()}</span>
		</div>
		{@render chart(all, 'pu', 'Voltages of all buses')}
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
	.tools {
		display: inline-flex;
		gap: 16px;
		align-items: baseline;
		margin-left: auto;
	}
	label {
		display: inline-flex;
		gap: 6px;
		align-items: baseline;
		color: var(--text-secondary);
	}
	select {
		padding: 2px 4px;
		font: inherit;
		color: var(--ink);
		background: var(--panel-bg);
		border: 1px solid var(--line);
		border-radius: var(--radius-control);
	}
	button {
		padding: 0;
		font: inherit;
		color: var(--ink);
		text-decoration: underline;
		text-underline-offset: 2px;
		cursor: pointer;
		background: none;
		border: 0;
	}
	button:focus-visible,
	select:focus-visible {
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
