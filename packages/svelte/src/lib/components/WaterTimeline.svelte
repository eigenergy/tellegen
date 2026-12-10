<script lang="ts">
	/** The water simulation dock (experimental): the shown instant, playback,
	 * and a running simulation's progress, with control and tank events as
	 * ticks on the track. */
	import { getAppState, getController } from '../context.svelte.js';
	import { durationLabel, elapsedLabel } from '../water.svelte.js';

	let {
		dockHeight = $bindable(0),
		flush = false
	}: {
		dockHeight?: number;
		/** Sit flush on the bottom edge, under an open phone sheet. */
		flush?: boolean;
	} = $props();

	const app = getAppState();
	const ctrl = getController();
	const c = $derived(app.activeWater);
	const run = $derived(c?.run ?? null);
	const steps = $derived(run?.steps ?? []);
	const step = $derived(c?.step ?? null);
	const duration = $derived(Math.max(run?.duration ?? 0, 1));
	const reached = $derived(steps.at(-1)?.time ?? 0);
	const marks = $derived(
		(run?.events ?? []).map((e) =>
			'Control' in e
				? { t: e.Control.time, kind: 'control', label: `Control on ${e.Control.link}` }
				: {
						t: e.TankLimit.time,
						kind: 'tank',
						label: `Tank ${e.TankLimit.tank} ${e.TankLimit.full ? 'full' : 'empty'}`
					}
		)
	);

	/** Simulated hours per second of playback. */
	const SPEEDS = [1, 3, 6, 12, 24] as const;
	let speed = $state<number>(6);
	let playing = $state(false);
	let frame = 0;

	/** The last step at or before `t` seconds. */
	function indexAt(t: number): number {
		let lo = 0;
		let hi = steps.length - 1;
		while (lo < hi) {
			const mid = (lo + hi + 1) >> 1;
			if (steps[mid]!.time <= t) lo = mid;
			else hi = mid - 1;
		}
		return lo;
	}

	function play() {
		if (!c || steps.length < 2) return;
		if (c.stepIndex >= steps.length - 1) ctrl.water.seek(c, 0);
		playing = true;
		let t = step?.time ?? 0;
		let last = performance.now();
		const tick = (now: number) => {
			if (!playing || !c) return;
			t += ((now - last) / 1000) * speed * 3600;
			last = now;
			const end = steps.at(-1)!.time;
			if (t >= end && !c.running) {
				ctrl.water.seek(c, steps.length - 1);
				playing = false;
				return;
			}
			ctrl.water.seek(c, indexAt(Math.min(t, end)));
			frame = requestAnimationFrame(tick);
		};
		frame = requestAnimationFrame(tick);
	}
	function pause() {
		playing = false;
		cancelAnimationFrame(frame);
	}
	// Primitives, so a progress flush (a new run object, same run) does not
	// count as a new run.
	const caseId = $derived(c?.id);
	const runKind = $derived(run?.kind);
	const runStatus = $derived(run?.status);
	$effect(() => {
		// A different case, or another run or a run's new status, stops
		// playback.
		void caseId;
		void runKind;
		void runStatus;
		return pause;
	});

	const valueText = $derived(
		step
			? `${elapsedLabel(step.time)} of ${durationLabel(duration)}${c?.running ? ', still simulating' : ''}`
			: 'No instants yet'
	);

	function onkey(e: KeyboardEvent) {
		const target = e.target as HTMLElement | null;
		if (!c || !target?.closest('[data-water-timeline]')) return;
		if (target.closest('input:not([type=range]), select, textarea')) return;
		if (e.key === ' ') {
			e.preventDefault();
			if (playing) pause();
			else play();
		} else if (e.key === 'ArrowLeft' || e.key === 'ArrowRight') {
			e.preventDefault();
			pause();
			ctrl.water.seek(c, c.stepIndex + (e.key === 'ArrowLeft' ? -1 : 1));
		}
	}
</script>

<svelte:window onkeydown={onkey} />

{#if c && run}
	<section
		class={['timeline', { compact: app.compactLayout, flush }]}
		aria-label={run.kind === 'schedule' ? 'Pump schedule' : 'Water simulation'}
		data-water-timeline
		data-testid="water-timeline"
		bind:offsetHeight={dockHeight}
	>
		<div class="controls">
			<button
				class="play"
				aria-label={playing ? 'Pause' : 'Play'}
				disabled={steps.length < 2}
				onclick={() => (playing ? pause() : play())}
			>
				{playing ? '❚❚' : '▶'}
			</button>
			<label class="speed">
				<span class="sr-only">Playback speed</span>
				<select bind:value={speed}>
					{#each SPEEDS as s (s)}<option value={s}>{s} h/s</option>{/each}
				</select>
			</label>
			<output class="time" data-testid="water-time">
				<span>{step ? elapsedLabel(step.time) : '–'}</span><span class="dim">
					{#if run.status === 'running' && run.kind === 'schedule'}Optimising{run.detail
							? ` · ${run.detail}`
							: ''}{:else if run.status === 'running'}Simulating {Math.round(
							(100 * reached) / duration
						)}%{run.detail
							? ` · ${run.detail}`
							: ''}{:else if run.status === 'stopped'}Stopped{steps.length
							? ` at ${elapsedLabel(reached)}`
							: ''}{:else if run.status === 'failed'}Failed{:else}{run.kind === 'schedule'
							? 'Schedule period'
							: 'Instant'}
						{c.stepIndex + 1} of {steps.length}{/if}
				</span>
			</output>
			<div class="scrub">
				<!-- The simulated part of the track while a run goes on. -->
				<div class="reached" style:width="{(100 * reached) / duration}%" aria-hidden="true"></div>
				<input
					type="range"
					min="0"
					max={duration}
					step="1"
					value={step?.time ?? 0}
					disabled={!steps.length}
					aria-label="Simulation time"
					aria-valuetext={valueText}
					data-testid="water-scrubber"
					oninput={(e) => {
						pause();
						const t = Math.min(Number(e.currentTarget.value), reached);
						ctrl.water.seek(c, indexAt(t));
					}}
				/>
				<div class="marks" aria-hidden="true">
					{#each marks as m, i (i)}
						<span class={['mark', m.kind]} style:left="{(100 * m.t) / duration}%" title={m.label}
						></span>
					{/each}
				</div>
			</div>
			<span class="end">{durationLabel(duration)}</span>
			{#if run.status === 'running'}
				<button class="toggle" onclick={() => ctrl.water.stop(c)} data-testid="water-stop">
					Stop
				</button>
			{/if}
		</div>
	</section>
{/if}

<style>
	.timeline {
		position: fixed;
		left: var(--tellegen-dock-left, 20px);
		right: var(--tellegen-dock-right, 20px);
		bottom: 12px;
		z-index: var(--z-dock);
		display: grid;
		gap: 6px;
		padding: 8px 12px 10px;
		border: 1px solid var(--border-default);
		border-radius: var(--radius-sm);
		background: var(--panel);
		backdrop-filter: blur(6px);
		box-shadow: var(--elev-2, 0 4px 24px rgb(0 0 0 / 0.12));
		color: var(--ink);
		font-size: var(--fs-label);
	}
	.timeline.compact {
		left: 8px;
		right: 8px;
		bottom: 40px;
		padding: 4px 8px;
	}
	.timeline.compact.flush {
		left: 0;
		right: 0;
		bottom: 0;
		border-width: 1px 0 0;
		border-radius: 0;
		box-shadow: none;
		backdrop-filter: none;
	}
	.controls {
		display: flex;
		align-items: center;
		gap: 10px;
	}
	.play {
		width: 34px;
		height: 30px;
		border: 1px solid var(--accent-fill);
		border-radius: var(--radius-sm);
		background: var(--accent-fill);
		color: var(--on-accent);
		cursor: pointer;
		font-size: 12px;
	}
	.play:disabled {
		opacity: 0.5;
		cursor: default;
	}
	select {
		padding: 2px 4px;
		border: 1px solid var(--line);
		border-radius: var(--radius-control);
		background: var(--surface-control);
		color: var(--ink);
		font: inherit;
	}
	.time {
		display: grid;
		flex: none;
		width: 26ch;
		font-family: var(--font-mono);
		font-variant-numeric: tabular-nums;
		line-height: 1.2;
		white-space: nowrap;
	}
	.dim {
		overflow: hidden;
		text-overflow: ellipsis;
		color: var(--text-tertiary);
		font-size: var(--fs-meta);
	}
	.scrub {
		position: relative;
		flex: 1;
		min-width: 120px;
	}
	.scrub input {
		position: relative;
		width: 100%;
		accent-color: var(--accent-fill);
	}
	.reached {
		position: absolute;
		left: 7px;
		top: 50%;
		max-width: calc(100% - 14px);
		height: 4px;
		transform: translateY(-50%);
		border-radius: 2px;
		background: color-mix(in srgb, var(--accent-fill) 25%, transparent);
		pointer-events: none;
	}
	.marks {
		position: absolute;
		inset: -10px 7px auto 7px;
		height: 12px;
		pointer-events: none;
	}
	/* A control action is an ink tick; a tank at a limit a teal one. */
	.mark {
		position: absolute;
		width: 2px;
		height: 10px;
		transform: translateX(-50%);
		background: var(--ink);
	}
	.mark.tank {
		background: rgb(30 150 150);
	}
	.end {
		color: var(--text-tertiary);
		font-family: var(--font-mono);
	}
	.toggle {
		border: 1px solid var(--border-default);
		border-radius: var(--radius-sm);
		background: var(--surface-chip);
		color: var(--ink);
		font: inherit;
		cursor: pointer;
	}
	.sr-only {
		position: absolute;
		width: 1px;
		height: 1px;
		overflow: hidden;
		clip: rect(0 0 0 0);
	}
</style>
