<script lang="ts">
	import { getAppState, getController } from '../context.svelte.js';
	import { plain, signed } from '../format.js';
	import { sliderKeyValue, thumbAlignedPos } from '../slider.js';

	const app = getAppState();
	const ctrl = getController();
	const disabled = $derived(ctrl.sliderDisabled);
	const editFormat = new Intl.NumberFormat('en-US', { maximumSignificantDigits: 8 });

	// The pointer moves by tenths of a MW. The numeric field accepts
	// finer edits without rounding the solver input.
	function demandStep(value: number) {
		if (Math.abs(value - ctrl.committedDelta) < 1e-9) return ctrl.committedDelta;
		const min = Math.ceil(ctrl.sliderMin * 10);
		const max = Math.floor(ctrl.sliderMax * 10);
		return Math.max(min, Math.min(max, Math.round(value * 10))) / 10;
	}
	function preview(value: number | undefined) {
		if (value !== undefined) ctrl.setSliderPreview(demandStep(value));
	}
	function finish(event: Event & { currentTarget: HTMLInputElement }) {
		ctrl.finishDemandInput(demandStep(event.currentTarget.valueAsNumber));
	}

	// Fill from the committed demand to the live thumb. The local number line stays
	// stable after release; only the committed tick moves.
	const thumbSizePx = 14;
	const sliderSpan = $derived(Math.max(ctrl.sliderMax - ctrl.sliderMin, 1e-9));
	const valFrac = $derived(
		Math.max(0, Math.min(1, (ctrl.sliderValue - ctrl.sliderMin) / sliderSpan))
	);
	const neutralFrac = $derived(
		Math.max(0, Math.min(1, (ctrl.committedDelta - ctrl.sliderMin) / sliderSpan))
	);
	const valPos = $derived(thumbAlignedPos(valFrac, thumbSizePx));
	const neutralPos = $derived(thumbAlignedPos(neutralFrac, thumbSizePx));
	const fillLo = $derived(valFrac < neutralFrac ? valPos : neutralPos);
	const fillHi = $derived(valFrac < neutralFrac ? neutralPos : valPos);
</script>

{#if ctrl.activeSolvable}
	{@const c = ctrl.activeSolvable}
	<div class="slider-block">
		<div class="slider-head">
			<span>Demand change</span>
			<span class="val mono">{signed(ctrl.sliderValue, editFormat)} MW</span>
		</div>
		{#key c.id + ':' + app.selectedBus}
			<form
				class="exact-demand"
				onsubmit={(event) => {
					event.preventDefault();
					const field = event.currentTarget.elements.namedItem('delta') as HTMLInputElement;
					try {
						ctrl.commitExactDemand(field.valueAsNumber);
					} catch (error) {
						field.setCustomValidity(error instanceof Error ? error.message : String(error));
						field.reportValidity();
					}
				}}
			>
				<label>
					Exact change (MW)
					<input
						name="delta"
						type="number"
						min={-Math.max(0, ctrl.selectedBusData?.demand_mw ?? 0)}
						step="any"
						required
						{disabled}
						value={ctrl.sliderValue}
						oninput={(event) => event.currentTarget.setCustomValidity('')}
					/>
				</label>
				<button type="submit" {disabled}>Set demand</button>
			</form>
		{/key}
		<div class="range-mode">
			<div class="segment" role="group" aria-label="Demand range">
				<button
					type="button"
					class={{ active: app.demandRangeMode === 'local' }}
					aria-pressed={app.demandRangeMode === 'local'}
					{disabled}
					onclick={() => ctrl.setDemandRangeMode('local')}
				>
					Nearby
				</button>
				<button
					type="button"
					class={{ active: app.demandRangeMode === 'full' }}
					aria-pressed={app.demandRangeMode === 'full'}
					{disabled}
					onclick={() => ctrl.setDemandRangeMode('full')}
				>
					Wider range
				</button>
			</div>
			{#if disabled}
				<span class="dim">Not adjustable</span>
			{:else}
				<span class="mono dim">{plain(ctrl.sliderMin)} to {plain(ctrl.sliderMax)} MW</span>
			{/if}
		</div>
		<div
			class="slider-track"
			style="--fill-lo:{fillLo}; --fill-hi:{fillHi}; --neutral-pos:{neutralPos}"
			title={disabled ? 'Fixed' : undefined}
		>
			<input
				type="range"
				min={ctrl.sliderMin}
				max={ctrl.sliderMax}
				step="any"
				{disabled}
				bind:value={ctrl.sliderCurrent, preview}
				aria-label="Demand delta at selected bus"
				onpointerdown={() => ctrl.setSliderPreview(ctrl.sliderValue)}
				onkeydown={(e) => {
					const next = sliderKeyValue(e.key, ctrl.sliderValue, ctrl.sliderMin, ctrl.sliderMax);
					if (next === null) return;
					// Arrow keys step from the exact entry, off the pointer's tenths grid.
					e.preventDefault();
					ctrl.setSliderPreview(next);
				}}
				onpointerup={finish}
				onkeyup={(event) => {
					if (event.key.startsWith('Arrow')) ctrl.finishDemandInput(ctrl.sliderValue);
				}}
				onchange={finish}
			/>
		</div>
		<div class="demand-feedback">
			{#if ctrl.predictedDeltaObj !== null && ctrl.previewing}
				<p class="pred dim">
					Predicted <span class="mono">{signed(ctrl.predictedDeltaObj)}</span> $/h
				</p>
			{:else if !ctrl.previewing && ctrl.solvedChange !== null && ctrl.isPerturbed(c)}
				<p class="score">
					{#if ctrl.gradientScore}
						<span>Predicted <span class="mono">{signed(ctrl.gradientScore.pred)}</span> $/h</span>
					{/if}
					<span>Solved <span class="mono">{signed(ctrl.solvedChange)}</span> $/h</span>
				</p>
			{/if}
			{#if ctrl.committedDelta !== 0}
				<button class="reset" onclick={() => ctrl.resetDemand(c)}>Reset demand</button>
			{/if}
		</div>
	</div>
{/if}

<style>
	.slider-block {
		margin-top: 14px;
	}

	.slider-head {
		display: flex;
		justify-content: space-between;
		font-size: 13px;
		color: var(--text-secondary);
		margin-bottom: 4px;
	}

	.slider-head .val {
		color: var(--ink);
	}

	.range-mode {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: 8px;
		margin: 6px 0 7px;
		font-size: 13px;
	}

	.exact-demand,
	.exact-demand label {
		display: flex;
		align-items: center;
		gap: var(--space-xs);
		flex-wrap: wrap;
	}
	.exact-demand {
		margin: var(--space-sm) 0;
		font-size: var(--fs-label);
	}
	.exact-demand label {
		flex: 1 1 11em;
		justify-content: space-between;
		color: var(--text-secondary);
	}
	.exact-demand input,
	.exact-demand button {
		font: inherit;
		color: var(--ink);
		background: var(--panel);
		border: 1px solid var(--border-strong);
		border-radius: var(--radius-sm);
		padding: 4px 7px;
		min-height: 30px;
	}
	.exact-demand input {
		width: 6.5em;
		min-width: 0;
		flex: 1 1 5.5em;
		font-variant-numeric: tabular-nums;
		text-align: right;
	}
	.exact-demand button {
		color: var(--accent);
		font-weight: 500;
	}
	.exact-demand button:not(:disabled):hover {
		border-color: var(--accent);
		background: var(--accent-soft);
	}
	.exact-demand :disabled {
		opacity: 0.5;
	}
	@media (hover: none), (pointer: coarse) {
		.exact-demand button,
		.exact-demand input {
			min-height: 44px;
		}
		.exact-demand input {
			font-size: 16px;
		}
	}
	.range-mode {
		flex-wrap: wrap;
	}
	.slider-track {
		position: relative;
		margin: 6px 0;
		isolation: isolate;
	}

	.slider-track::before {
		content: '';
		position: absolute;
		top: 50%;
		left: var(--neutral-pos, 50%);
		z-index: 0;
		width: 2px;
		height: 16px;
		background: var(--ink);
		border-radius: 1px;
		box-shadow: 0 0 0 1px rgb(var(--panel-rgb) / 0.72);
		transform: translate(-50%, -50%);
		pointer-events: none;
	}

	input[type='range'] {
		-webkit-appearance: none;
		appearance: none;
		position: relative;
		z-index: 1;
		width: 100%;
		height: 4px;
		padding: 7px 0;
		box-sizing: content-box;
		background:
			linear-gradient(
				90deg,
				transparent 0 var(--fill-lo, 0%),
				rgb(var(--accent-rgb) / 0.32) var(--fill-lo, 0%) var(--fill-hi, 0%),
				transparent var(--fill-hi, 0%) 100%
			),
			var(--line);
		background-clip: content-box;
		border-radius: var(--radius-sm);
		outline-offset: 4px;
		margin: 0;
	}

	input[type='range']:disabled {
		opacity: 0.45;
	}

	.range-mode button:disabled {
		cursor: default;
		opacity: 0.45;
	}

	input[type='range']::-webkit-slider-thumb {
		-webkit-appearance: none;
		appearance: none;
		width: 14px;
		height: 14px;
		border-radius: 50%;
		background: var(--accent);
		border: 2px solid var(--panel);
		box-shadow: var(--shadow-thumb);
		cursor: ew-resize;
		transition:
			transform var(--dur-fast) var(--ease-out),
			box-shadow var(--dur-fast) var(--ease-out);
	}

	input[type='range']::-moz-range-thumb {
		width: 14px;
		height: 14px;
		border-radius: 50%;
		background: var(--accent);
		border: 2px solid var(--panel);
		box-shadow: var(--shadow-thumb);
		cursor: ew-resize;
		transition:
			transform var(--dur-fast) var(--ease-out),
			box-shadow var(--dur-fast) var(--ease-out);
	}

	input[type='range']:active::-webkit-slider-thumb,
	input[type='range']:focus-visible::-webkit-slider-thumb {
		transform: scale(1.15);
		box-shadow: 0 2px 7px rgb(var(--ink-rgb) / 0.35);
	}

	input[type='range']:active::-moz-range-thumb,
	input[type='range']:focus-visible::-moz-range-thumb {
		transform: scale(1.15);
		box-shadow: 0 2px 7px rgb(var(--ink-rgb) / 0.35);
	}

	/* Coarse pointers: a larger track and thumb for a comfortable touch target.
	   The input's own border box grows to a 44px tap target (padding is symmetric,
	   so the thumb -- centered on the input's box by default -- stays centered on
	   the thinner painted line); background-clip keeps the visible line itself thin. */
	@media (hover: none), (pointer: coarse) {
		input[type='range'] {
			height: 6px;
			padding: 19px 0;
			box-sizing: content-box;
			background-clip: content-box;
		}

		input[type='range']::-webkit-slider-thumb {
			width: 20px;
			height: 20px;
		}

		input[type='range']::-moz-range-thumb {
			width: 20px;
			height: 20px;
		}
	}

	.pred,
	.score {
		margin: 2px 0 0;
		font-size: 13px;
	}

	.score {
		display: flex;
		gap: 16px;
		color: var(--ink);
	}

	/* A forecast enters under the thumb. Keep its line in the measured
       inspector height so a bottom-aligned editor stays under the pointer. */
	:global(.selection-inspector) .demand-feedback {
		font-size: 13px;
		min-height: calc(1lh + 2px);
	}

	.demand-feedback {
		display: grid;
		justify-items: start;
		gap: 6px;
	}
</style>
