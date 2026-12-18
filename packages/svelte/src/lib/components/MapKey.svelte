<script lang="ts">
	import { resultPendingOrFailed } from '../controller/case-revision.js';
	import { getAppState, getController, getUiConfig } from '../context.svelte.js';
	import { getPanelLayout } from '../panels.svelte.js';
	import DisplayControls from './DisplayControls.svelte';
	import DynamicsLegend from './dynamics/DynamicsLegend.svelte';

	/** Scales along the map's top edge. If the docks leave too little room,
	 * the same controls stay in the Network panel. */
	let { flowDirections = false }: { flowDirections?: boolean } = $props();

	const app = getAppState();
	const ctrl = getController();
	const config = getUiConfig();
	const layout = getPanelLayout();
	const dynamics = $derived(!app.studyView && ctrl.dynamics.mapLayers.length > 0);
	const shown = $derived(
		layout.keyOnMap &&
			!app.zen &&
			ctrl.drawnOnMap &&
			(app.studyView
				? !!ctrl.activeDisplay && !!ctrl.displayStats
				: !!ctrl.networkStats &&
					!app.activeMulti &&
					!app.activeWater &&
					(dynamics ||
						ctrl.inspectedPoint ||
						(ctrl.activeSolvable?.solution && !resultPendingOrFailed(ctrl.activeSolvable))))
	);
	let height = $state(0);
	$effect(() => {
		layout.mapKey = true;
		return () => (layout.mapKey = false);
	});
	$effect(() => {
		layout.keyInset = shown ? height : 0;
		return () => (layout.keyInset = 0);
	});
</script>

{#if shown}
	<aside
		class="map-key"
		aria-label="Map scales"
		style:top="{app.headerInset}px"
		style:left="{layout.keyLeft}px"
		style:right="{layout.keyRight}px"
		bind:offsetHeight={height}
	>
		{#if dynamics}
			<DynamicsLegend theme={config.theme} compact />
		{:else}
			<DisplayControls {flowDirections} />
		{/if}
	</aside>
{/if}

<style>
	.map-key {
		position: fixed;
		z-index: calc(var(--z-chrome) - 1);
		box-sizing: border-box;
		background: var(--panel);
		padding: 8px 18px 9px;
		border: 1px solid var(--line);
		border-top: 0;
		border-radius: 0 0 var(--radius-panel) var(--radius-panel);
		color: var(--ink);
		font: var(--fs-label)/var(--lh-snug) var(--font-sans);
	}
</style>
