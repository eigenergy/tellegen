<script lang="ts">
	/** The water simulation dock (experimental): the shown instant, playback,
	 * and a running simulation's progress, with control and tank events as
	 * ticks on the track. */
	import { getAppState, getController } from '../context.svelte.js';
	import { durationLabel, elapsedLabel, waterStepAt } from '../water.svelte.js';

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
	const duration = $derived(run?.duration ?? 0);
	const reached = $derived(steps.at(-1)?.time ?? 0);
	const percent = (t: number) => (duration > 0 ? Math.min(100, (100 * t) / duration) : 0);
	const progress = $derived(
		run?.kind === 'schedule' && run.status === 'done' ? 100 : percent(reached)
	);
	const marks = $derived(
		(run?.events ?? []).map((e) =>
			'Control' in e
				? { key: e, t: e.Control.time, kind: 'control', label: `Control on ${e.Control.link}` }
				: {
						key: e,
						t: e.TankLimit.time,
						kind: 'tank',
						label: `Tank ${e.TankLimit.tank} ${e.TankLimit.full ? 'full' : 'empty'}`
					}
		)
	);

	/** Use a slower time scale for short runs so playback spans multiple frames. */
	const SPEEDS = [1, 3, 6, 12, 24] as const;
	const unit = $derived(duration < 600 ? 1 : duration < 3600 ? 60 : 3600);
	let speed = $state<number>(6);
	let playing = $state(false);
	let frame = 0;

	function play() {
		if (!c || steps.length < 2) return;
		if (c.stepIndex >= steps.length - 1) ctrl.water.seek(c, 0);
		playing = true;
		let t = step?.time ?? 0;
		let last = performance.now();
		const tick = (now: number) => {
			if (!playing || !c || !steps.length) return;
			t += ((now - last) / 1000) * speed * unit;
			last = now;
			const end = steps.at(-1)!.time;
			if (t >= end && run?.status !== 'running') {
				ctrl.water.seek(c, steps.length - 1);
				playing = false;
				return;
			}
			ctrl.water.seek(c, waterStepAt(steps, t));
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
			? `${elapsedLabel(step.time)} of ${durationLabel(duration)}${runStatus === 'running' ? ', still simulating' : ''}`
			: 'No instants yet'
	);

	/** Keep the range in elapsed seconds. Keyboard moves land on a reported
	 * instant even across an event or a short final period. */
	function onkey(e: KeyboardEvent) {
		if (!c || !step || e.altKey || e.ctrlKey || e.metaKey) return;
		const index = c.stepIndex;
		let next: number;
		switch (e.key) {
			case ' ':
				e.preventDefault();
				if (playing) pause();
				else play();
				return;
			case 'Home':
				next = 0;
				break;
			case 'End':
				next = steps.length - 1;
				break;
			case 'ArrowLeft':
			case 'ArrowDown':
				next = index - 1;
				break;
			case 'ArrowRight':
			case 'ArrowUp':
				next = index + 1;
				break;
			case 'PageUp':
				next = Math.max(index + 1, waterStepAt(steps, step.time + reached / 10));
				break;
			case 'PageDown':
				next = Math.min(index - 1, waterStepAt(steps, step.time - reached / 10));
				break;
			default:
				return;
		}
		e.preventDefault();
		pause();
		ctrl.water.seek(c, next);
	}
</script>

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
					{#each SPEEDS as s (s)}
						<option value={s}>{s}{unit === 1 ? '×' : unit === 60 ? ' min/s' : ' h/s'}</option>
					{/each}
				</select>
			</label>
			<output class="time" data-testid="water-time">
				<span>{step ? elapsedLabel(step.time) : '–'}</span><span class="dim">
					{#if run.status === 'running' && run.kind === 'schedule'}Optimising{run.detail
							? ` · ${run.detail}`
							: ''}{:else if run.status === 'running'}Simulating {progress > 0 && progress < 1
							? '<1'
							: Math.floor(progress)}%{run.detail
							? ` · ${run.detail}`
							: ''}{:else if run.status === 'stopped'}Stopped{steps.length
							? ` at ${elapsedLabel(reached)}`
							: ''}{:else if run.status === 'failed'}Failed{:else}{run.kind === 'schedule'
							? 'Schedule period'
							: 'Instant'}
						{c.stepIndex + 1} of {steps.length}{/if}
				</span>
			</output>
			<div class="track">
				<div class="scrub">
					<!-- The simulated part of the track while a run goes on. -->
					<div class="reached" style:width="{progress}%" aria-hidden="true"></div>
					<input
						type="range"
						min="0"
						max={duration}
						step="1"
						value={step?.time ?? 0}
						disabled={steps.length < 2}
						aria-label="Simulation time"
						aria-valuetext={valueText}
						data-testid="water-scrubber"
						onkeydown={onkey}
						oninput={(e) => {
							pause();
							const input = e.currentTarget;
							const index = waterStepAt(steps, input.valueAsNumber);
							// Even when the step is unchanged, snap the native thumb back.
							input.valueAsNumber = steps[index]!.time;
							ctrl.water.seek(c, index);
						}}
					/>
					<div class="marks" aria-hidden="true">
						{#each marks as m (m.key)}
							<span class={['mark', m.kind]} style:left="{percent(m.t)}%" title={m.label}></span>
						{/each}
					</div>
				</div>
				<span class="end">{durationLabel(duration)}</span>
			</div>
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
		grid-template-columns: minmax(0, 1fr);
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
		bottom: 8px;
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
	.controls,
	.track {
		display: flex;
		align-items: center;
		gap: 10px;
	}
	.track {
		flex: 1;
		min-width: 0;
	}
	.compact .controls {
		display: grid;
		grid-template-columns: auto auto minmax(0, 1fr) auto;
		gap: 6px;
	}
	.compact .track {
		grid-row: 2;
		grid-column: 1 / -1;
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
		grid-template-columns: minmax(0, 1fr);
		flex: none;
		width: 26ch;
		font-family: var(--font-mono);
		font-variant-numeric: tabular-nums;
		line-height: 1.2;
		white-space: nowrap;
	}
	.compact .time {
		width: auto;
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
		min-width: 0;
	}
	.scrub input {
		position: relative;
		display: block;
		margin: 0;
		width: 100%;
		height: 28px;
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
		inset: -4px 7px auto 7px;
		height: 10px;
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
