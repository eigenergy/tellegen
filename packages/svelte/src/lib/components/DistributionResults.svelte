<script lang="ts">
	import { getController, useDistributionView } from '../context.svelte.js';
	import type { MulticonductorCase } from '../state.svelte.js';
	import McWorkbench from './McWorkbench.svelte';
	import McResults from './McResults.svelte';
	import McDispatchInsights from './McDispatchInsights.svelte';
	import McDispatchResult from './McDispatchResult.svelte';
	let { caseState }: { caseState: MulticonductorCase } = $props();
	const ctrl = getController();
	const views = useDistributionView('results');
	const opf = $derived(caseState.dispatch.active);
</script>

{#if opf && caseState.dispatch.report}
	<McDispatchResult study={caseState.dispatch} report={caseState.dispatch.report} />
	<McDispatchInsights mc={caseState} report={caseState.dispatch.report} />
{/if}
{#if (opf ? caseState.dispatch.report : caseState.result) && caseState.graph && caseState.overviewInputs && caseState.overviewSearch}<McWorkbench
		snapshot={caseState.overviewSnapshot}
		graph={caseState.graph}
		inputs={caseState.overviewInputs}
		search={caseState.overviewSearch}
		loading={!opf && caseState.overviewLoading}
		selectedBus={caseState.selectedBusId}
		selectedEdge={caseState.selectedEdgeId}
		onselectbus={(id) => ctrl.selectMultiBus(caseState.id, id)}
		onselectedge={(id) => ctrl.selectMultiEdge(caseState.id, id)}
		label={caseState.label}
		schematic={caseState.schematic}
		sourceView={caseState.coordsKind === 'geographic' ? 'map' : 'drawing'}
		onschematic={views.maps ? (show) => (caseState.schematic = show) : undefined}
		hovered={caseState.hovered}
		onhover={(h) => (caseState.hovered = h)}
		onreveal={() => caseState.revealSeq++}
		onanalyse={!opf && ctrl.overviewOnRequest(caseState)
			? () => ctrl.readOverview(caseState)
			: undefined}
	/>{/if}
{#if !opf && caseState.result}<McResults
		result={caseState.result}
		excludedIslands={caseState.mcExcludedIslands}
		detail={(query) => ctrl.multiResultDetail(caseState, query)}
		timing={caseState.mcTiming}
		elapsedMs={caseState.solveMs}
		selectedBus={caseState.selectedBusId}
		selectedEdge={caseState.selectedEdgeId}
		graph={caseState.graph}
		searchIndex={caseState.overviewSearch}
	/>{/if}
