<script lang="ts">
	import { resultPendingOrFailed } from '../controller/case-revision.js';
	import { getAppState, getController } from '../context.svelte.js';
	import BusColorLegend from './BusColorLegend.svelte';
	import LoadingScale from './LoadingScale.svelte';
	import SizeLegend from './SizeLegend.svelte';

	let {
		flowDirections = false,
		linesOnly = false
	}: {
		flowDirections?: boolean;
		/** For a host that provides its own bus scale. */
		linesOnly?: boolean;
	} = $props();
	const app = getAppState();
	const ctrl = getController();
	const point = $derived(ctrl.inspectedPoint);
	const c = $derived(app.studyView ? null : ctrl.activeSolvable);
	const failed = $derived(!!c && !c.solving && resultPendingOrFailed(c));
	const unit = $derived(point?.unit ?? (ctrl.displayCase?.formulation === 'dcopf' ? 'MW' : 'MVA'));
	const overloads = $derived.by(() => {
		if (!point) return 0;
		let count = 0;
		for (const mark of point.branches.values()) if (mark.state === 'over') count++;
		return count;
	});
</script>

{#if !ctrl.drawnOnMap}
	<!-- The diagram carries its own key. -->
{:else if !point && c?.solving}
	<p class="dim small">Solving…</p>
{:else if point || (!failed && ctrl.activeDisplay && ctrl.displayStats)}
	<div class="scales">
		<div class={['variables', { inspected: point, linesOnly }]}>
			{#if point && !linesOnly}
				<div class="operating">
					<strong>{point.point}</strong>
					<span>Rating {point.ratingSet} ({unit})</span>
				</div>
				{#if overloads}
					<strong class="over">
						{overloads}
						{overloads === 1 ? 'branch' : 'branches'} over rating
					</strong>
				{/if}
			{:else if !linesOnly}
				<div class="choice display-mode" role="group" aria-label="Bus color variable">
					<strong>Bus color</strong>
					<div class="modes">
						{#each ctrl.displayOptions as option (option.mode)}
							<button
								type="button"
								class={{ active: ctrl.activeDisplay?.mode === option.mode }}
								aria-pressed={ctrl.activeDisplay?.mode === option.mode}
								onclick={() => (app.displayMode = option.mode)}
							>
								{option.label}
							</button>
						{/each}
					</div>
				</div>
				<label class="narrow panel-select">
					<strong>Bus color</strong>
					<select
						value={ctrl.activeDisplay?.mode}
						onchange={(e) => (app.displayMode = e.currentTarget.value as typeof app.displayMode)}
					>
						{#each ctrl.displayOptions as option (option.mode)}
							<option value={option.mode}>{option.label}</option>
						{/each}
					</select>
				</label>
				<div class="color">
					<BusColorLegend compact showResponse={!app.studyView} />
				</div>
				{#if app.busSizing === 'power'}<SizeLegend />{/if}
			{/if}
			<div class="line">
				<LoadingScale
					flowDirections={flowDirections && (!!app.studyView || !!point || !ctrl.previewing)}
					{unit}
				/>
			</div>
		</div>
	</div>
{:else if !failed}
	<p class="dim small">No result</p>
{/if}

<style>
	.scales {
		container: scales / inline-size;
		color: var(--text-secondary);
		font-size: var(--fs-label);
	}
	.variables {
		display: grid;
		gap: 16px;
		align-items: center;
		font-variant-numeric: tabular-nums;
	}
	strong {
		font-weight: 600;
		color: var(--ink);
	}
	.over {
		color: var(--text-danger);
	}
	.choice {
		display: flex;
		align-items: center;
		flex-wrap: wrap;
		gap: 4px 10px;
	}
	.narrow {
		display: none;
	}
	.operating {
		display: grid;
		gap: 4px;
	}
	.modes {
		display: flex;
		flex-wrap: wrap;
		gap: 14px;
	}
	.modes button {
		padding: 3px 0;
		border: none;
		border-bottom: 2px solid transparent;
		background: none;
		color: var(--text-secondary);
		font: 500 var(--fs-body)/1.5 var(--font-sans);
		cursor: pointer;
	}
	.modes button:hover,
	.modes button.active {
		color: var(--text-accent);
		border-color: currentColor;
	}
	@media (pointer: coarse) {
		.modes button {
			min-height: 44px;
		}
	}
	.color,
	.line {
		min-width: 0;
	}
	@container scales (min-width: 505px) {
		.variables {
			display: flex;
			gap: clamp(14px, 2.7cqi, 24px);
			align-items: flex-start;
			margin-inline: auto;
			max-width: 1220px;
			justify-content: space-between;
		}
		.choice {
			flex-direction: column;
			align-items: start;
			gap: 5px;
		}
		.color {
			flex: 1 1 200px;
			max-width: 320px;
		}
		.line {
			flex: 1 1 210px;
			max-width: 300px;
		}
		.linesOnly .line {
			max-width: none;
		}
		.inspected {
			justify-content: center;
			column-gap: 5cqi;
		}
	}
	@container scales (min-width: 505px) and (max-width: 775px) {
		.choice {
			display: none;
		}
		.narrow {
			display: grid;
			gap: 3px;
		}
		.narrow select {
			font: inherit;
			padding: 3px 22px 3px 6px;
		}
	}
	@container scales (min-width: 505px) and (max-width: 619px) {
		.variables {
			gap: 10px;
		}
		.line {
			flex: 1 1 192px;
		}
		.color {
			flex: 1 1 175px;
		}
	}
</style>
