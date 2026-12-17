<script lang="ts">
	import { getAppState, getController, getUiConfig } from '../context.svelte.js';
	import { getPanelLayout } from '../panels.svelte.js';
	import DisplayControls from './DisplayControls.svelte';
	import DynamicsLegend from './dynamics/DynamicsLegend.svelte';
	import SizeLegend from './SizeLegend.svelte';

	/** The key to the map's colours, line channels and bus sizes, drawn over the
	 * map's top right corner. While it is mounted on a layout wide enough for it
	 * (`PanelLayout.keyOnMap`) the panels leave the key out; a narrower window
	 * and a phone keep the key in the Network panel. */
	let { flowDirections = false }: { flowDirections?: boolean } = $props();

	const app = getAppState();
	const ctrl = getController();
	const config = getUiConfig();
	const layout = getPanelLayout();

	$effect(() => {
		layout.mapKey = true;
		return () => (layout.mapKey = false);
	});

	const dynamicsKey = $derived(ctrl.dynamics.mapLayers.length > 0);
	/** A selection whose readout has recoloured the buses by their response. */
	const readout = $derived(
		(app.selectedBus !== null || app.selectedBranch !== null) &&
			!!(ctrl.selectedSensitivity || app.sensitivityLoading)
	);
	const shown = $derived(
		layout.keyOnMap &&
			!app.zen &&
			!app.studyView &&
			!!ctrl.networkStats &&
			!ctrl.singleLineShown &&
			!app.activeMulti &&
			!app.activeWater
	);
	const dock = $derived(app.zen ? 0 : layout.dockWidth('right'));
	let open = $state(true);
	const WIDTH = 236;
	// The camera frames a network clear of the open key.
	$effect(() => {
		layout.keyInset = shown && open ? WIDTH + 12 : 0;
		return () => (layout.keyInset = 0);
	});
</script>

{#if shown}
	<aside
		class="map-key"
		aria-label="Map key"
		style:top="{layout.top + 44}px"
		style:right="{dock + 16}px"
		style:width="{WIDTH}px"
	>
		<button class="toggle" aria-expanded={open} onclick={() => (open = !open)}>
			Key
			<svg width="12" height="12" viewBox="0 0 12 12" aria-hidden="true">
				<path d="m3 4.5 3 3 3-3" fill="none" stroke="currentColor" stroke-width="1.5" />
			</svg>
		</button>
		{#if open}
			<div class="body">
				{#if dynamicsKey}
					<DynamicsLegend theme={config.theme} />
				{:else}
					<DisplayControls {flowDirections} linesOnly={readout} />
					{#if app.busSizing === 'power'}
						<div class="sizes"><SizeLegend /></div>
					{/if}
				{/if}
			</div>
		{/if}
	</aside>
{/if}

<style>
	/* Top right of the map, under the row where a host puts its own map
	   button: the corner the left panels and the map's zoom row leave free. */
	.map-key {
		position: fixed;
		z-index: var(--z-chrome);
		max-width: calc(100vw - 32px);
		box-sizing: border-box;
		background: var(--panel);
		border: 1px solid var(--line);
		border-radius: var(--radius-panel);
		box-shadow: var(--elev-2);
		color: var(--ink);
		font-family: var(--font-sans);
		transition: right var(--dur-med) var(--ease-out);
	}
	.toggle {
		display: flex;
		align-items: center;
		justify-content: space-between;
		width: 100%;
		padding: 7px 12px;
		border: 0;
		background: none;
		color: var(--text-secondary);
		font: inherit;
		font-size: var(--fs-label);
		cursor: pointer;
	}
	.toggle:hover {
		color: var(--ink);
	}
	.toggle svg {
		transition: transform var(--dur-fast) var(--ease-out);
	}
	.toggle[aria-expanded='false'] svg {
		transform: rotate(180deg);
	}
	.body {
		padding: 0 12px 12px;
	}
	.sizes {
		margin-top: 12px;
		padding-top: 10px;
		border-top: 1px solid var(--line);
	}
	@media (prefers-reduced-motion: reduce) {
		.map-key,
		.toggle svg {
			transition: none;
		}
	}
</style>
