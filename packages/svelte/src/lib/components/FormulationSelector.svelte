<script lang="ts" module>
	const STEPS: Record<string, number> = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 };

	/** The index the toolbar's roving tab stop moves to for `key`, among
	 * `count` offered buttons with the stop at `at` (-1 when it is on none of
	 * them); null for a key the toolbar does not handle. Arrows wrap. */
	export function rovingIndex(key: string, at: number, count: number): number | null {
		if (count < 1) return null;
		if (key === 'Home') return 0;
		if (key === 'End') return count - 1;
		if (!(key in STEPS)) return null;
		return (Math.max(0, at) + STEPS[key] + count) % count;
	}
</script>

<script lang="ts">
	import { calculationChoice } from '../display.js';
	import { formulationLabel } from '../format.js';
	import { getActionHandler, getController } from '../context.svelte.js';
	import type { SolvableCase } from '../state.svelte.js';
	import { FORMULATIONS, type Formulation } from '@tellegen/engine';

	const onAction = getActionHandler();

	let {
		currentCase,
		id = 'formulation-select',
		variant = 'select',
		bar = false
	}: {
		/** The case the calculation is for. Defaults to the active case. */
		currentCase?: SolvableCase | null;
		/** The control's id; give each selector on a page its own. */
		id?: string;
		/** `select` is a labelled menu; `segmented` is a compact row of buttons. */
		variant?: 'select' | 'segmented';
		/** Lay the menu and its solving status on one line, for a toolbar. */
		bar?: boolean;
	} = $props();

	const ctrl = getController();
	const c = $derived(currentCase === undefined ? ctrl.activeSolvable : currentCase);
	/** The segmented button that holds the tab stop after an arrow key moved it. */
	let focused = $state<Formulation | null>(null);

	function choose(target: SolvableCase, value: Formulation) {
		onAction?.('analysis');
		if (target.solving || value === calculationChoice(target).id) return;
		if (!ctrl.calculationOffered(target, value)) return;
		void ctrl.chooseCalculation(target, value);
	}

	/** A toolbar with a roving tab stop: arrow keys, Home and End move focus
	 * between the offered calculations; Space, Enter or a click runs one, so
	 * moving never starts a solve. */
	function move(event: KeyboardEvent, target: SolvableCase, from: Formulation) {
		const offered = FORMULATIONS.filter((f) => ctrl.calculationOffered(target, f.id));
		const next = rovingIndex(
			event.key,
			offered.findIndex((f) => f.id === from),
			offered.length
		);
		if (next === null) return;
		event.preventDefault();
		focused = offered[next].id;
		const group = (event.currentTarget as HTMLElement).parentElement;
		group?.querySelector<HTMLElement>(`[data-formulation="${focused}"]`)?.focus();
	}

	function leave(event: FocusEvent) {
		const to = event.relatedTarget;
		if (!(to instanceof Node) || !(event.currentTarget as HTMLElement).contains(to)) focused = null;
	}
</script>

{#if c}
	{@const target = c}
	{@const choice = calculationChoice(target)}
	{@const chosen = choice.id}
	{@const stop = focused ?? chosen}
	<!-- While a calculation runs, the control names it; otherwise the one on screen. -->
	<div class={['formulation', { bar, 'panel-select': bar }]}>
		{#if variant === 'segmented'}
			<div
				{id}
				class="segmented"
				role="toolbar"
				aria-label="Calculation"
				aria-busy={choice.busy}
				tabindex="-1"
				onfocusout={leave}
			>
				{#each FORMULATIONS as f (f.id)}
					{@const offered = ctrl.calculationOffered(target, f.id)}
					<button
						type="button"
						data-formulation={f.id}
						aria-pressed={f.id === chosen}
						aria-disabled={!offered || target.solving}
						title={f.hint}
						tabindex={f.id === stop ? 0 : -1}
						onclick={() => choose(target, f.id)}
						onkeydown={(event) => move(event, target, f.id)}
					>
						{formulationLabel(
							f.id,
							f.id === target.formulation ? target.solution?.objective_kind : undefined
						)}
					</button>
				{/each}
			</div>
		{:else}
			<label class="formulation-row" for={id}>
				<span class={{ 'sr-only': bar }}>Calculation</span>
				<select
					{id}
					disabled={target.solving}
					aria-busy={choice.busy}
					value={chosen}
					onchange={(e) => choose(target, e.currentTarget.value as Formulation)}
				>
					{#each FORMULATIONS as f (f.id)}
						<option value={f.id} disabled={!ctrl.calculationOffered(target, f.id)}>
							{formulationLabel(
								f.id,
								f.id === target.formulation ? target.solution?.objective_kind : undefined
							)}
						</option>
					{/each}
				</select>
			</label>
		{/if}
		<!-- Once an AC OPF reports its progress, the solve card shows it with its Stop. -->
		{#if choice.busy && !(target.acOpfProgress && target.acOpfProgress.elapsed >= 1)}
			<p class="solving" role="status">
				<span>
					{chosen === 'acopf' && ctrl.acOpfLoading
						? 'Loading…'
						: choice.starting
							? 'Starting…'
							: 'Solving…'}
				</span>
				{#if ctrl.canCancelSettings(target)}
					<button
						class="cancel"
						onclick={() => {
							onAction?.('stop');
							ctrl.cancelSettings(target);
						}}
					>
						{chosen === 'acopf' ? 'Stop' : 'Cancel'}
					</button>
				{/if}
			</p>
		{/if}
	</div>
{/if}

<style>
	.formulation {
		display: grid;
		gap: 6px;
	}

	.formulation.bar {
		display: flex;
		align-items: center;
		gap: 10px;
	}
	.bar .formulation-row {
		gap: 0;
	}
	.bar .solving {
		white-space: nowrap;
	}

	.formulation-row {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: 10px;
		font-size: var(--fs-body);
		color: var(--ink);
		white-space: nowrap;
	}

	.formulation-row select {
		min-width: 0;
		font-size: var(--fs-body);
	}

	.formulation-row select:disabled {
		opacity: 0.55;
		cursor: progress;
	}

	.segmented {
		display: flex;
		flex-wrap: wrap;
		border: 1px solid var(--line);
		border-radius: var(--radius-control);
		overflow: hidden;
	}

	.segmented button {
		flex: 1 1 auto;
		padding: 4px 8px;
		font: inherit;
		font-size: var(--fs-label);
		white-space: nowrap;
		color: var(--text-secondary);
		background: var(--surface-control);
		border: 0;
		cursor: pointer;
	}

	.segmented button + button {
		border-left: 1px solid var(--line);
	}

	.segmented button:hover:not([aria-disabled='true']) {
		color: var(--ink);
	}

	.segmented button[aria-pressed='true'] {
		background: var(--accent-soft);
		color: var(--text-accent);
	}

	.segmented button[aria-disabled='true'] {
		opacity: 0.55;
		cursor: not-allowed;
	}

	.segmented[aria-busy='true'] button {
		cursor: progress;
	}

	.segmented button:focus-visible {
		outline-offset: -3px;
	}

	.solving {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: 8px;
		margin: 0;
		font-size: var(--fs-body);
		color: var(--text-secondary);
	}

	.cancel {
		font: inherit;
		padding: 2px 8px;
		border: 1px solid var(--line);
		border-radius: var(--radius-control);
		background: var(--surface-control);
		color: var(--ink);
		cursor: pointer;
	}

	.cancel:hover {
		border-color: var(--border-strong);
	}

	@media (hover: none), (pointer: coarse) {
		/* The select is sized to its longest option, which runs off a 320px screen.
		   Let it shrink around the current value rather than truncate the label.
		   16px also keeps Safari from zooming the layout viewport on focus. */
		.formulation-row select {
			flex: 0 1 auto;
			min-width: 0;
			min-height: 44px;
			font-size: 16px;
			padding-block: 6px;
		}

		.formulation-row > span {
			flex: 0 0 auto;
		}

		.segmented button,
		.cancel {
			min-height: 44px;
		}
	}
</style>
