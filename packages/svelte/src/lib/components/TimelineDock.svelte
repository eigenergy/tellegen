<script lang="ts" module>
	export interface TimelineMark {
		/** Identity of the mark in the list. */
		key: unknown;
		/** Position along the track, in percent. */
		at: number;
		/** Picks the tick's colour. A kind without its own rule is ink. */
		kind: string;
		label: string;
	}
</script>

<script lang="ts">
	/** The playback dock on the bottom edge, shared by every simulation with a
	 * time axis: play, pace, time readout, slider with marks, and stop. It holds
	 * no playback state. The caller owns the clock and says what its keys do. */
	import type { Snippet } from 'svelte';
	import type { HTMLAttributes } from 'svelte/elements';
	import { getAppState } from '../context.svelte.js';

	let {
		id,
		label,
		dockHeight = $bindable(0),
		flush = false,
		compactLayout,
		playing,
		ontoggle,
		speed,
		speeds,
		onspeed,
		max,
		step,
		value,
		valueText,
		disabled = false,
		reached,
		marks,
		endLabel,
		onscrub,
		onscrubkey,
		onstop,
		readout,
		options,
		actions,
		children,
		...rest
	}: {
		/** Prefix of the test ids, e.g. `water` in `water-scrubber`. */
		id: string;
		label: string;
		dockHeight?: number;
		/** Sit flush on the bottom edge, under an open phone sheet. */
		flush?: boolean;
		/** On a phone, `stacked` gives the slider a row of its own; `inline`
		 * keeps one row and drops the options, the end label and the readout's
		 * second line. */
		compactLayout: 'stacked' | 'inline';
		playing: boolean;
		ontoggle: () => void;
		speed: number;
		speeds: readonly { value: number; label: string }[];
		onspeed: (speed: number) => void;
		/** The end of the time axis. It starts at 0. */
		max: number;
		step: number;
		value: number;
		/** The shown time as a screen reader says it. */
		valueText: string;
		/** Nothing to play or seek yet. */
		disabled?: boolean;
		/** How much of the track has results, in percent, for a run that fills it. */
		reached?: number;
		marks: readonly TimelineMark[];
		endLabel: string;
		/** The slider moved to `t`. Return a time to snap the thumb to it. */
		onscrub: (t: number) => number | void;
		/** Keys pressed on the slider, when it does not use the native steps. */
		onscrubkey?: (e: KeyboardEvent) => void;
		/** Shows a Stop button while given. */
		onstop?: () => void;
		/** The time, with a second line in a `dim` span. */
		readout: Snippet;
		/** Playback options beside the speed. */
		options?: Snippet;
		/** Buttons at the end of the row, with the class `toggle`. */
		actions?: Snippet;
		/** Content under the controls. */
		children?: Snippet;
	} & Omit<HTMLAttributes<HTMLElement>, 'id' | 'class' | 'children'> = $props();

	const app = getAppState();
</script>

<section
	{...rest}
	class={['timeline', compactLayout, { compact: app.compactLayout, flush }]}
	aria-label={label}
	data-testid="{id}-timeline"
	bind:offsetHeight={dockHeight}
>
	<div class="controls">
		<button
			class="play"
			aria-label={playing ? 'Pause' : 'Play'}
			{disabled}
			onclick={ontoggle}
			data-testid="{id}-play"
		>
			{playing ? '❚❚' : '▶'}
		</button>
		<label>
			<span class="sr-only">Playback speed</span>
			<select value={String(speed)} onchange={(e) => onspeed(Number(e.currentTarget.value))}>
				{#each speeds as s (s.value)}<option value={String(s.value)}>{s.label}</option>{/each}
			</select>
		</label>
		{@render options?.()}
		<!-- Fixed width: the slider beside it must not move as the readout grows. -->
		<output class="time" data-testid="{id}-time">{@render readout()}</output>
		<div class="track">
			<div class="scrub">
				{#if reached !== undefined}
					<div class="reached" style:width="{reached}%" aria-hidden="true"></div>
				{/if}
				<input
					type="range"
					min="0"
					{max}
					{step}
					{value}
					{disabled}
					aria-label="Simulation time"
					aria-valuetext={valueText}
					data-testid="{id}-scrubber"
					onkeydown={onscrubkey}
					oninput={(e) => {
						const input = e.currentTarget;
						const shown = onscrub(input.valueAsNumber);
						// Even when the shown time is unchanged, snap the native thumb back.
						if (shown !== undefined) input.valueAsNumber = shown;
					}}
				/>
				<div class="marks" aria-hidden="true">
					{#each marks as m (m.key)}
						<span class={['mark', m.kind]} style:left="{m.at}%" title={m.label}></span>
					{/each}
				</div>
			</div>
			<span class="end">{endLabel}</span>
		</div>
		{#if onstop}
			<button class="toggle" onclick={onstop} data-testid="{id}-stop">Stop</button>
		{/if}
		{@render actions?.()}
	</div>
	{@render children?.()}
</section>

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
		border: 1px solid var(--line);
		border-radius: var(--radius-sm);
		background: var(--panel);
		backdrop-filter: blur(6px);
		box-shadow: var(--elev-1, 0 4px 24px rgb(0 0 0 / 0.12));
		color: var(--ink);
		font-size: var(--fs-label);
	}
	.timeline.inline {
		grid-template-columns: none;
	}
	.timeline.compact {
		left: 8px;
		right: 8px;
		bottom: 8px;
		padding: 4px 8px;
	}
	.timeline.compact.inline {
		bottom: 40px;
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
	.inline .track {
		min-width: min-content;
	}
	.compact.stacked .controls {
		display: grid;
		grid-template-columns: auto auto minmax(0, 1fr) auto;
		gap: 6px;
	}
	.compact.stacked .track {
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
		border: 1px solid var(--border-strong);
		border-radius: var(--radius-control);
		background: var(--raised);
		color: var(--ink);
		font: inherit;
	}
	.time {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		flex: none;
		width: 26ch;
		font-family: var(--font-sans);
		font-variant-numeric: tabular-nums;
		line-height: 1.2;
		white-space: nowrap;
	}
	.inline .time {
		width: 22ch;
	}
	.compact.stacked .time {
		width: auto;
	}
	.compact.inline .time {
		width: 14ch;
	}
	.time > :global(.dim) {
		overflow: hidden;
		text-overflow: ellipsis;
		color: var(--text-tertiary);
		font-size: var(--fs-label);
	}
	.scrub {
		position: relative;
		flex: 1;
		min-width: 0;
	}
	.inline .scrub {
		min-width: 120px;
	}
	.scrub input {
		position: relative;
		display: block;
		margin: 0;
		width: 100%;
		height: 28px;
		accent-color: var(--accent-fill);
	}
	.inline .scrub input {
		display: inline-block;
		margin: 2px;
		height: auto;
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
	.inline .marks {
		top: -10px;
	}
	/* A short tick on the track. Ink for an action; teal for a tank at a limit;
	   red for a fault and grey for its clearing. */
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
	.mark.fault {
		background: var(--alarm);
	}
	.mark.clear {
		background: var(--text-tertiary);
	}
	.end {
		color: var(--text-tertiary);
		font-family: var(--font-sans);
	}
	.compact.inline .end,
	.compact.inline .time > :global(.dim) {
		display: none;
	}
	/* The wrappers' own buttons in the row match Stop. */
	.controls > :global(.toggle) {
		border: 1px solid var(--border-strong);
		border-radius: var(--radius-sm);
		background: var(--raised);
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
