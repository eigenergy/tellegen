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
	const gap = 8;
	let collapsed = $state(false);
	let height = $state(0);
	$effect(() => {
		layout.mapKey = true;
		return () => (layout.mapKey = false);
	});
	$effect(() => {
		layout.keyInset = shown ? height + gap : 0;
		return () => (layout.keyInset = 0);
	});
</script>

{#if shown}
	<aside
		class={['map-key', { collapsed, short: dynamics || ctrl.inspectedPoint }]}
		aria-label="Map scales"
		style:top="{app.headerInset + gap}px"
		style:left="{layout.keyLeft}px"
		style:right="{layout.keyRight}px"
		bind:offsetHeight={height}
	>
		{#if !collapsed}
			<div class="content">
				{#if dynamics}
					<DynamicsLegend theme={config.theme} compact />
				{:else}
					<DisplayControls {flowDirections} />
				{/if}
			</div>
		{/if}
		<button
			type="button"
			aria-expanded={!collapsed}
			aria-label={collapsed ? 'Show map scales' : 'Hide map scales'}
			title={collapsed ? 'Show map scales' : 'Hide map scales'}
			onclick={() => (collapsed = !collapsed)}
		>
			{#if collapsed}Map scales{/if}
			<svg width="14" height="14" viewBox="0 0 16 16" aria-hidden="true">
				<path d="M3 10l5-5 5 5" fill="none" stroke="currentColor" stroke-width="1.5" />
			</svg>
		</button>
	</aside>
{/if}

<style>
	.map-key {
		position: fixed;
		z-index: calc(var(--z-chrome) - 1);
		box-sizing: border-box;
		display: flex;
		align-items: center;
		max-width: 850px;
		margin-left: auto;
		background: var(--panel);
		border: 1px solid var(--line);
		border-radius: var(--radius-control);
		color: var(--ink);
		font: var(--fs-label)/var(--lh-snug) var(--font-sans);
	}
	.short {
		max-width: 580px;
	}
	.content {
		flex: 1;
		min-width: 0;
		padding: 9px 12px 9px 16px;
	}
	button {
		display: flex;
		align-items: center;
		justify-content: center;
		gap: 8px;
		padding: 0 9px;
		min-height: 32px;
		color: var(--text-secondary);
		font: inherit;
		cursor: pointer;
		background: none;
		border: none;
		border-left: 1px solid var(--line);
	}
	button:hover {
		background: var(--surface-hover);
		color: var(--ink);
	}
	.collapsed {
		width: fit-content;
	}
	.collapsed button {
		border: 0;
		font-weight: 500;
	}
	.collapsed svg {
		transform: rotate(180deg);
	}
	@media (pointer: coarse) {
		button {
			min-width: 44px;
			min-height: 44px;
		}
	}
</style>
