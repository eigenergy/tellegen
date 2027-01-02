<script lang="ts">
	import { getAppState, getController } from '../../context.svelte.js';
	import { markers, sinceEvent } from '../../dynamics/events.js';
	import { SPEEDS, type Speed } from '../../dynamics/player.svelte.js';
	import TimelineDock from '../TimelineDock.svelte';
	import DynamicsTraces from './DynamicsTraces.svelte';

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
	const dyn = ctrl.dynamics;
	const player = dyn.player;
	const record = $derived(dyn.current);
	const run = $derived(record?.run ?? null);
	const f0 = $derived(run?.meta.base_frequency ?? 60);
	const tEnd = $derived(run ? run.time[run.time.length - 1] : 0);
	const marks = $derived(
		(record ? markers(record.events, f0) : []).map((m, key) => ({
			...m,
			key,
			at: (100 * m.t) / tEnd
		}))
	);
	const speeds = SPEEDS.map((value) => ({ value, label: `${value}×` }));
	const step = $derived(run?.outputStep ?? 0.01);
	let showTraces = $state(true);
	let traceHeight = $state(160);

	/** The nearest event at or before t, and how long after it, in cycles. */
	const after = $derived.by(() => {
		const t = player.t;
		const prior = marks.filter((m) => m.t <= t + 1e-9);
		const m = prior.at(-1);
		if (!m) return null;
		const cycles = (t - m.t) * f0;
		const what =
			m.kind === 'fault'
				? 'fault'
				: m.kind === 'clear'
					? 'clearing'
					: m.kind === 'trip'
						? 'trip'
						: 'load step';
		return { cycles, since: sinceEvent(t - m.t, f0), what, label: m.label };
	});
	const valueText = $derived.by(() => {
		const s = dyn.summary;
		const a = after;
		const parts = [`${player.t.toFixed(3)} seconds`];
		if (a) parts[0] += `, ${a.cycles.toFixed(1)} cycles after ${a.what}`;
		if (s?.coiHz != null) parts.push(`system frequency ${s.coiHz.toFixed(2)} Hz`);
		if (s && Number.isFinite(s.minV))
			parts.push(`lowest voltage ${s.minV.toFixed(2)} pu at bus ${s.minBus}`);
		return parts.join('; ');
	});

	function onkey(e: KeyboardEvent) {
		const target = e.target as HTMLElement | null;
		if (target?.closest('input:not([type=range]), select, textarea, [contenteditable]')) return;
		if (!run || app.mode !== 'dynamics') return;
		const k = e.key;
		const move = (d: number) => {
			e.preventDefault();
			player.pause();
			player.seek(player.t + d);
		};
		if (k === ' ' && target?.closest('[data-dyn-timeline]')) {
			e.preventDefault();
			player.toggle();
		} else if (k === '[') {
			e.preventDefault();
			player.jump(-1);
		} else if (k === ']') {
			e.preventDefault();
			player.jump(1);
		} else if (target?.closest('[data-dyn-timeline]')) {
			if (k === 'ArrowLeft') move(e.shiftKey ? -0.1 : -step);
			else if (k === 'ArrowRight') move(e.shiftKey ? 0.1 : step);
			else if (k === 'Home') move(-player.t);
			else if (k === 'End') move(tEnd - player.t);
		}
	}
</script>

<svelte:window onkeydown={onkey} />
<svelte:document onvisibilitychange={() => document.hidden && player.pause()} />

{#if run && record}
	<TimelineDock
		id="dyn"
		label="Dynamics playback"
		data-dyn-timeline
		bind:dockHeight
		{flush}
		compactLayout="inline"
		playing={player.playing}
		ontoggle={() => player.toggle()}
		speed={player.speed}
		{speeds}
		onspeed={(value) => (player.speed = value as Speed)}
		max={tEnd}
		{step}
		value={player.t}
		{valueText}
		{marks}
		endLabel={`${tEnd} s`}
		onscrub={(t) => {
			player.pause();
			player.seek(t);
		}}
	>
		{#snippet options()}
			{#if !app.compactLayout}
				<label class="slow" title="0.25× from 0.1 s before to 1.5 s after each event">
					<input type="checkbox" bind:checked={player.slowAroundEvents} /> Slow at events
				</label>
			{/if}
		{/snippet}
		{#snippet readout()}
			<span>Time {player.t.toFixed(3)} s</span>{#if after}<span class="dim">
					{after.since} after {after.what}
				</span>{/if}
		{/snippet}
		{#snippet actions()}
			{#if !app.compactLayout}
				<button
					class="toggle"
					aria-expanded={showTraces}
					onclick={() => (showTraces = !showTraces)}
				>
					{showTraces ? 'Hide traces' : 'Traces'}
				</button>
			{/if}
		{/snippet}
		{#if showTraces && !app.compactLayout}
			<button
				class="resize"
				aria-label="Resize traces (up and down arrows)"
				onkeydown={(e) => {
					if (e.key === 'ArrowUp') traceHeight = Math.min(innerHeight * 0.5, traceHeight + 20);
					if (e.key === 'ArrowDown') traceHeight = Math.max(160, traceHeight - 20);
				}}
				onpointerdown={(e) => {
					const y0 = e.clientY;
					const h0 = traceHeight;
					const move = (ev: PointerEvent) =>
						(traceHeight = Math.max(160, Math.min(innerHeight * 0.5, h0 + (y0 - ev.clientY))));
					const up = () => {
						removeEventListener('pointermove', move);
						removeEventListener('pointerup', up);
					};
					addEventListener('pointermove', move);
					addEventListener('pointerup', up);
				}}
			></button>
			<DynamicsTraces {run} events={record.events} height={traceHeight} />
		{/if}
	</TimelineDock>
{/if}

<style>
	.slow {
		display: flex;
		align-items: center;
		gap: 4px;
		font-size: var(--fs-label);
		color: var(--text-secondary);
		white-space: nowrap;
	}
	.resize {
		display: block;
		width: 100%;
		padding: 0;
		background: none;
		border: none;
		height: 6px;
		margin: -4px 0;
		cursor: ns-resize;
		border-top: 2px solid transparent;
	}
	.resize:hover,
	.resize:focus-visible {
		border-top-color: var(--accent);
	}
</style>
