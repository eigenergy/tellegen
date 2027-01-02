<script lang="ts">
	/** The water simulation dock (experimental): the shown instant, playback,
	 * and a running simulation's progress, with control and tank events as
	 * ticks on the track. */
	import { getAppState, getController } from '../context.svelte.js';
	import { durationLabel, elapsedLabel, waterStepAt } from '../water.svelte.js';
	import TimelineDock from './TimelineDock.svelte';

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
				? {
						key: e,
						at: percent(e.Control.time),
						kind: 'control',
						label: `Control on ${e.Control.link}`
					}
				: {
						key: e,
						at: percent(e.TankLimit.time),
						kind: 'tank',
						label: `Tank ${e.TankLimit.tank} ${e.TankLimit.full ? 'full' : 'empty'}`
					}
		)
	);

	/** Use a slower time scale for short runs so playback spans multiple frames. */
	const SPEEDS = [1, 3, 6, 12, 24] as const;
	const unit = $derived(duration < 600 ? 1 : duration < 3600 ? 60 : 3600);
	const speeds = $derived(
		SPEEDS.map((value) => ({
			value,
			label: `${value}${unit === 1 ? '×' : unit === 60 ? ' min/s' : ' h/s'}`
		}))
	);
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
	<TimelineDock
		id="water"
		label={run.kind === 'schedule' ? 'Pump schedule' : 'Water simulation'}
		data-water-timeline
		bind:dockHeight
		{flush}
		compactLayout="stacked"
		{playing}
		ontoggle={() => (playing ? pause() : play())}
		{speed}
		{speeds}
		onspeed={(value) => (speed = value)}
		max={duration}
		step={1}
		value={step?.time ?? 0}
		{valueText}
		disabled={steps.length < 2}
		reached={progress}
		{marks}
		endLabel={durationLabel(duration)}
		onscrubkey={onkey}
		onscrub={(t) => {
			pause();
			const index = waterStepAt(steps, t);
			ctrl.water.seek(c, index);
			return steps[index]!.time;
		}}
		onstop={run.status === 'running' ? () => ctrl.water.stop(c) : undefined}
	>
		{#snippet readout()}
			<span>{step ? elapsedLabel(step.time) : '–'}</span><span class="dim">
				{#if run.status === 'running' && run.kind === 'schedule'}Optimising{run.detail
						? `: ${run.detail}`
						: ''}{:else if run.status === 'running'}Simulating {progress > 0 && progress < 1
						? '<1'
						: Math.floor(progress)}%{run.detail
						? `: ${run.detail}`
						: ''}{:else if run.status === 'stopped'}Stopped{steps.length
						? ` at ${elapsedLabel(reached)}`
						: ''}{:else if run.status === 'failed'}Failed{:else}{run.kind === 'schedule'
						? 'Schedule period'
						: 'Instant'}
					{c.stepIndex + 1} of {steps.length}{/if}
			</span>
		{/snippet}
	</TimelineDock>
{/if}
