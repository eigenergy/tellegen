<script lang="ts">
	import { getAppState, getController } from '../context.svelte.js';
	import { resultStats } from '../diagram/verdict.js';
	import { flowSummary } from '../diagram/transmission-results.js';
	import { formulationLabel, objectiveKind } from '../format.js';
	import LearnMoreButton from './learn/LearnMoreButton.svelte';
	import BusPicker from './BusPicker.svelte';
	import { getPanelLayout } from '../panels.svelte.js';
	import DisplayControls from './DisplayControls.svelte';
	import PowerFlowDetails from './PowerFlowDetails.svelte';
	import ModelDetails from './ModelDetails.svelte';
	import SolveCard from './SolveCard.svelte';
	import StatBoxes from './StatBoxes.svelte';

	let {
		flowDirections = false,
		calculation = true,
		solveCard = true,
		displayControls = true
	}: {
		flowDirections?: boolean;
		/** Show the Learn more button beside the saved calculation. */
		calculation?: boolean;
		/** Show the saved result's `SolveCard`. */
		solveCard?: boolean;
		/** Show the display controls under the result. */
		displayControls?: boolean;
	} = $props();
	const app = getAppState();
	const ctrl = getController();
	const layout = getPanelLayout();
	const saved = $derived(app.studyView);
	const name = $derived(ctrl.savedNetworkName);

	/** The same boxes as the live result: an OPF's operational cost and lines at limit, a power
	 * flow's losses, heaviest line and voltage range. */
	const stats = $derived.by(() => {
		const solution = saved?.solution;
		const result = ctrl.displayCase?.solution;
		if (!saved || !solution || !result) return [];
		const rule = flowSummary(
			saved.formulation,
			{
				...result,
				branch_constraints: solution.branch_constraints,
				diagnostics: solution.diagnostics
			},
			saved.network.topology?.branches ?? saved.network.branches
		);
		return resultStats({
			formulation: saved.formulation,
			objective: solution.objective ?? null,
			objectiveKind: objectiveKind(solution),
			binding: rule.reportedCount,
			...rule.stats
		});
	});

	function live() {
		app.studyView = null;
		app.selectedBus = null;
		app.selectedBranch = null;
	}
</script>

{#if saved}
	<section aria-label="Saved network details">
		<h2>
			{name[0]}{#if name[1]}<span class="region">{name[1]}</span>{/if}
		</h2>
		<StatBoxes {stats} />
		{#if !layout.selectionOnMap && ctrl.selectionTarget}
			<div class="selection-lead"><PowerFlowDetails /></div>
		{/if}
		<dl>
			<div>
				<dt>Saved state</dt>
				<dd>{saved.label}</dd>
			</div>
			<div>
				<dt>Calculation</dt>
				<dd>
					{formulationLabel(saved.formulation, objectiveKind(saved.solution))}
					{#if calculation}<LearnMoreButton compact />{/if}
				</dd>
			</div>
			<div>
				<dt>Buses</dt>
				<dd>{saved.network.buses.length.toLocaleString()}</dd>
			</div>
			<div>
				<dt>Lines</dt>
				<dd>{saved.network.branches.length.toLocaleString()}</dd>
			</div>
		</dl>
		{#if solveCard}<SolveCard embedded />{/if}
		<button class="reset live" onclick={live}>Return to live case</button>
		<ModelDetails details={saved.network.model_details} />
		<BusPicker inline />
		{#if displayControls && saved.solution && ctrl.drawnOnMap && !layout.keyOnMap}
			<div class="values"><DisplayControls {flowDirections} /></div>
		{/if}
	</section>
{/if}

<style>
	h2 {
		margin: 0 0 var(--space-lg);
		font-family: var(--font-wide);
		font-size: var(--fs-heading);
		font-weight: 600;
		line-height: var(--lh-snug);
		font-weight: 600;
	}
	dl {
		margin: 0;
		font-size: var(--fs-body);
		font-variant-numeric: tabular-nums;
	}
	dl > div {
		display: flex;
		justify-content: space-between;
		align-items: baseline;
		gap: var(--space-lg);
		padding: var(--space-3xs) 0;
	}
	dt {
		color: var(--text-secondary);
	}
	dd {
		margin: 0;
		text-align: right;
	}
	.live {
		margin: 0 0 16px;
	}
	.values {
		margin: 16px 0;
	}
	.selection-lead {
		margin: var(--space-lg) 0;
	}
</style>
