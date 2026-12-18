<script lang="ts">
	import { resultPendingOrFailed } from '../controller/case-revision.js';
	import { getAppState, getController } from '../context.svelte.js';
	import { formulationLabel } from '../format.js';
	import { resultStats } from '../diagram/verdict.js';
	import StatBoxes from './StatBoxes.svelte';
	import BindingLines from './BindingLines.svelte';

	/** The network summary's key numbers for the active result. */
	const ctrl = getController();
	const app = getAppState();
	// A failed switch leaves the accepted case intact. Retain its
	// objective with the calculation named. An infeasible edit to the
	// current model must not leave that number beside the edited inputs.
	const previous = $derived.by(() => {
		const c = ctrl.activeSolvable;
		if (
			!c?.solution ||
			c.solving ||
			!c.failedCalculation ||
			c.failedCalculation === c.formulation ||
			c.solution.objective == null ||
			c.solution.objective_kind === 'feasibility' ||
			(c.solveMs == null && (c.perturbed || c.solution !== c.baseSolution))
		)
			return null;
		return formulationLabel(c.formulation, c.solution.objective_kind);
	});
	const stats = $derived.by(() => {
		const network = ctrl.networkStats;
		const c = ctrl.activeSolvable;
		if (!network || !c) return [];
		const solution = c.solution;
		return resultStats({
			formulation: ctrl.activeFormulation,
			solving: c.solving,
			objective: network.objective,
			objectiveKind: solution?.objective_kind,
			binding: network.binding,
			...ctrl.bindingRule?.stats
		});
	});
</script>

<!-- The steady-state result keeps its numbers in dynamics mode too, as on every other case. -->
{#if !ctrl.inspectedPoint && ctrl.activeSolvable?.solution && !resultPendingOrFailed(ctrl.activeSolvable)}
	<StatBoxes {stats} inline />
	{#if !app.placingLocalId && ctrl.activeSolvable?.solution?.objective_kind !== 'feasibility'}<BindingLines
		/>{/if}
{:else if !ctrl.inspectedPoint && previous && stats[0]}
	<StatBoxes
		stats={[{ ...stats[0], label: 'Previous ' + previous + ' ' + stats[0].label.toLowerCase() }]}
		inline
	/>
{/if}
