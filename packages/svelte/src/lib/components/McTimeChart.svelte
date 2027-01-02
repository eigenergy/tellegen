<script lang="ts">
	/** The selected bus over a time simulation: one line per phase, with the
	 * shown step's values beside it. */
	import { quantity } from '../format.js';
	import { phaseCss } from '../multiconductor.js';
	import type { MulticonductorCase } from '../state.svelte.js';
	import TraceChart, { type TraceSeries } from './dynamics/TraceChart.svelte';
	import { uiTheme } from './ui-theme.js';

	let { mc, height = 150 }: { mc: MulticonductorCase; height?: number } = $props();

	const theme = uiTheme();
	const sim = $derived(mc.time);
	const bus = $derived(sim.selected);
	const hours = $derived(sim.times.map((t) => t / 3600));
	const series = $derived(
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

{#if bus}
	<div class="bus" data-testid="mc-time-chart">
		<div class="head">
			<strong>Bus <span class="mono">{bus.bus}</span></strong>
			{#each bus.traces as t (t.terminal)}
				<span class="value">
					<i style:background={phaseCss(t.terminal, theme.current)}></i>{t.label}
					<span class="mono">{quantity(t.volts[sim.stepIndex], 'V')}</span>
					{#if bus.rated}<span class="dim">
							{(t.volts[sim.stepIndex] / bus.rated).toFixed(3)} pu
						</span>{/if}
				</span>
			{/each}
			{#if bus.rated && bus.traces.length}<span class="dim">
					Dashed: rated {quantity(bus.rated, 'V')}
				</span>{/if}
		</div>
		{#if bus.traces.length}
			<TraceChart
				time={hours}
				{series}
				refLines={bus.rated ? [{ value: bus.rated, label: '' }] : []}
				unit="V"
				timeUnit="h"
				xRange={[0, end]}
				playhead={hours[sim.stepIndex]}
				ariaLabel="Phase voltages at bus {bus.bus}"
				{height}
				onseek={seek}
			/>
		{:else}
			<p>This bus was not recorded. Run the simulation again to record it.</p>
		{/if}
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
	.dim,
	p {
		color: var(--text-secondary);
	}
	p {
		margin: 4px 0;
	}
</style>
