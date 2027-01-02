<script lang="ts">
	/** The dock of a distribution time simulation (experimental): the shown
	 * step, playback, the map's voltage scale and the selected bus. */
	import { getAppState } from '../context.svelte.js';
	import { outsideGradient, sensGradient } from '../colors.js';
	import type { McTimeView } from '../controller/mc-time.svelte.js';
	import { durationLabel, elapsedLabel } from '../water.svelte.js';
	import McTimeChart from './McTimeChart.svelte';
	import TimelineDock, { type TimelineMark } from './TimelineDock.svelte';

	let {
		dockHeight = $bindable(0),
		flush = false
	}: {
		dockHeight?: number;
		/** Sit flush on the bottom edge, under an open phone sheet. */
		flush?: boolean;
	} = $props();

	const app = getAppState();
	const mc = $derived(app.activeMulti);
	const sim = $derived(mc?.time ?? null);
	const count = $derived(sim?.completed ?? 0);
	const total = $derived(sim?.info?.step_count ?? 0);
	const time = $derived(sim?.times[sim.stepIndex] ?? 0);
	const running = $derived(sim?.phase === 'running');
	const totals = $derived(sim?.progress?.totals);

	/** Steps per second, so that a day and a year both play. */
	const SPEEDS = [2, 10, 30, 120].map((value) => ({ value, label: `${value} steps/s` }));
	let speed = $state(30);
	let playing = $state(false);
	let frame = 0;

	function play() {
		if (!sim || count < 2) return;
		if (sim.stepIndex >= count - 1 && !running) sim.seek(0);
		playing = true;
		// Stop showing each new step of a run, and note the shown one.
		sim.seek(sim.stepIndex);
		let shown = sim.stepIndex;
		let at = shown;
		let last = performance.now();
		const tick = (now: number) => {
			if (!playing || !sim) return;
			// The chart or the panel moved the time.
			if (sim.stepIndex !== shown) return pause();
			at = Math.min(at + ((now - last) / 1000) * speed, count - 1);
			last = now;
			if (Math.floor(at) !== shown) {
				sim.seek(Math.floor(at));
				shown = sim.stepIndex;
			}
			if (at >= count - 1 && !running) playing = false;
			else frame = requestAnimationFrame(tick);
		};
		frame = requestAnimationFrame(tick);
	}
	function pause() {
		playing = false;
		cancelAnimationFrame(frame);
	}
	// Another case stops playback. So does closing the dock.
	const caseId = $derived(mc?.id);
	$effect(() => {
		void caseId;
		return pause;
	});

	function onkey(e: KeyboardEvent) {
		if (!sim || e.altKey || e.ctrlKey || e.metaKey) return;
		const page = Math.max(1, Math.round(count / 10));
		const index = sim.stepIndex;
		const moves: Record<string, number> = {
			Home: 0,
			End: count - 1,
			ArrowLeft: index - 1,
			ArrowDown: index - 1,
			ArrowRight: index + 1,
			ArrowUp: index + 1,
			PageUp: index + page,
			PageDown: index - page
		};
		if (e.key === ' ') {
			if (playing) pause();
			else play();
		} else if (e.key in moves) {
			pause();
			sim.seek(moves[e.key]);
		} else return;
		e.preventDefault();
	}

	const pu = (value: number) => value.toFixed(3);
	const marks = $derived.by(() => {
		if (!sim) return [];
		const out: TimelineMark[] = [];
		const mark = (key: string, seconds: number, label: string) =>
			out.push({ key, at: (100 * seconds) / sim.duration, kind: key, label });
		if (sim.failure)
			mark('failed', sim.failure.sample_time_s, `Step ${sim.failure.step_index + 1} did not solve`);
		const compared = sim.comparison;
		if (compared && compared.step !== null)
			mark('compared', sim.times[compared.step], `Compared with ${compared.label}`);
		return out;
	});
</script>

<svelte:document onvisibilitychange={() => document.hidden && pause()} />

{#if mc && sim?.info && count}
	<TimelineDock
		id="mc-time"
		label="Time simulation"
		bind:dockHeight
		{flush}
		compactLayout="stacked"
		{playing}
		ontoggle={() => (playing ? pause() : play())}
		{speed}
		speeds={SPEEDS}
		onspeed={(value) => (speed = value)}
		max={sim.duration}
		step={Math.min(1, sim.info.step_s)}
		value={time}
		valueText="{elapsedLabel(time)}, step {sim.stepIndex + 1} of {total}{running
			? ', still simulating'
			: ''}"
		disabled={count < 2}
		reached={(100 * count) / total}
		{marks}
		endLabel={durationLabel(sim.duration)}
		onscrubkey={onkey}
		onscrub={(t) => {
			pause();
			sim.seek(sim.stepAt(t));
			return sim.times[sim.stepIndex];
		}}
		onstop={running ? () => sim.stop() : undefined}
	>
		{#snippet readout()}
			<span>{elapsedLabel(time)}</span><span class="dim">
				{#if running}Simulating {Math.floor((100 * count) / total)}%{:else}Step {sim.stepIndex + 1} of
					{total}{/if}
			</span>
		{/snippet}
		<div class="scale">
			{#if sim.spread !== null}
				<label>
					Bus colours
					<select bind:value={() => sim.view, (view: McTimeView) => (sim.view = view)}>
						<option value="step">At the shown time</option>
						<option value="lowest">Lowest in the run</option>
						<option value="highest">Highest in the run</option>
						<option value="outside" disabled={!sim.limits}>Time outside limits</option>
						<option value="change" disabled={!sim.comparison}>Change from comparison</option>
					</select>
				</label>
				<span class="key" data-testid="mc-time-scale">
					{#if sim.view === 'outside'}
						{#if sim.outside?.most}
							Less <i style:background={outsideGradient}></i>
							<span class="mono">{durationLabel(sim.outside.most)}</span> (grey: none)
						{:else}
							No bus is outside the limits
						{/if}
					{:else if sim.view === 'change'}
						{@const most = sim.comparison!.spread.toFixed(3)}
						<span class="mono">−{most}</span>
						<i style:background={sensGradient}></i>
						<span class="mono">+{most}</span> pu from {sim.comparison!.label}
					{:else}
						<span class="mono">{pu(1 - sim.spread)}</span>
						<i style:background={sensGradient}></i>
						<span class="mono">{pu(1 + sim.spread)}</span> pu of rated
					{/if}
				</span>
			{/if}
			{#if totals?.lowest_load_voltage}
				{@const lowest = totals.lowest_load_voltage}
				<button
					onclick={() => {
						pause();
						sim.show(lowest);
					}}
				>
					Go to lowest
				</button>
			{/if}
			{#if totals?.highest_load_voltage}
				{@const highest = totals.highest_load_voltage}
				<button
					onclick={() => {
						pause();
						sim.show(highest);
					}}
				>
					Go to highest
				</button>
			{/if}
			{#if sim.outside?.total}
				<button
					onclick={() => {
						pause();
						sim.showNextOutside();
					}}
				>
					Next outside limits
				</button>
			{/if}
		</div>
		{#if !app.compactLayout}<McTimeChart {mc} />{/if}
	</TimelineDock>
{/if}

<style>
	.scale {
		display: flex;
		flex-wrap: wrap;
		gap: 4px 12px;
		align-items: center;
	}
	.key {
		display: inline-flex;
		gap: 6px;
		align-items: center;
		margin-right: auto;
		color: var(--text-secondary);
	}
	label {
		display: inline-flex;
		gap: 6px;
		align-items: center;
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
	i {
		width: 90px;
		height: 8px;
		border-radius: 2px;
	}
	button {
		padding: 3px 9px;
		font: inherit;
		color: var(--ink);
		cursor: pointer;
		background: none;
		border: 1px solid var(--line);
		border-radius: var(--radius-control);
	}
	button:hover {
		background: var(--surface-hover);
	}
	button:focus-visible,
	select:focus-visible {
		outline: 2px solid var(--accent);
		outline-offset: 1px;
	}
</style>
