<script lang="ts">
	import { onMount, untrack, type Snippet } from 'svelte';
	import { showImportResult } from './controller/case-imports.js';
	import NotificationCenter from './components/NotificationCenter.svelte';
	import CommandPalette from './components/CommandPalette.svelte';
	import AppHeader from './components/AppHeader.svelte';
	import ControlPanel from './components/ControlPanel.svelte';
	import MapKey from './components/MapKey.svelte';
	import SelectionInspector from './components/SelectionInspector.svelte';
	import DropZone from './components/DropZone.svelte';
	import CollectionChooser from './components/CollectionChooser.svelte';
	import PlacementCue from './components/PlacementCue.svelte';
	import PanelHost from './components/PanelHost.svelte';
	import LogPanel from './components/LogPanel.svelte';
	import SettingsPanel from './components/SettingsPanel.svelte';
	import ShellEnvironment from './components/ShellEnvironment.svelte';
	import { ownsFileDrop } from './drop-target.js';
	import { getAppState, getController, getUiConfig } from './context.svelte.js';
	import type { LocalCase } from './state.svelte.js';
	import TellegenMap from './TellegenMap.svelte';
	import DynamicsPanel from './components/dynamics/DynamicsPanel.svelte';
	import DynamicsTimeline from './components/dynamics/DynamicsTimeline.svelte';
	import WaterToolAccess from './components/WaterToolAccess.svelte';
	import McTimeTimeline from './components/McTimeTimeline.svelte';
	import WaterTimeline from './components/WaterTimeline.svelte';
	import { getPanelLayout } from './panels.svelte.js';
	import type { Layer } from '@deck.gl/core';
	import type { BasemapStyle, MapTheme } from './basemap.js';

	let {
		start,
		headerStatus,
		onhome,
		extraLayers = [],
		flowDirections = false,
		networkPanel = {},
		offlineBasemap
	}: {
		/** Show this content in place of the map when empty. Supplying it defers
		 * default case loading to the host. Both callbacks open the header's pickers. */
		start?: Snippet<[chooseFiles: () => void, chooseFolder: () => void]>;
		/** Make the header mark a Home button. The host handles navigation. */
		onhome?: () => void;
		/** Optional host status between the case controls and tools. Keep it
		 * compact and allow it to shrink as the viewport narrows. */
		headerStatus?: Snippet;
		/** Host deck.gl layers drawn above the network, as on `TellegenMap`. */
		extraLayers?: Layer[];
		/** Mark solved MW directions on long line segments in the map. */
		flowDirections?: boolean;
		/** The map's `offlineBasemap` for a theme, such as `plainBasemap` makes: shown
		 * when the basemap cannot be loaded or is slow to arrive. */
		offlineBasemap?: (theme: MapTheme) => BasemapStyle;
		/** How the Network panel behaves: `open` (default true) when the shell mounts,
		 * and `followSelection` (default true) for an inspector beside selected
		 * map equipment. On compact screens and diagrams the panel shows it instead.
		 * `calculation`, `solveCard` and `displayControls` (each default true) are
		 * `ControlPanel`'s parts of the same names. */
		networkPanel?: {
			open?: boolean;
			followSelection?: boolean;
			/** Optional host content below a local case's statistics. */
			caseNote?: Snippet<[LocalCase]>;
			calculation?: boolean;
			solveCard?: boolean;
			displayControls?: boolean;
		};
	} = $props();

	const app = getAppState();
	const ctrl = getController();
	const config = getUiConfig();
	const layout = getPanelLayout();
	const starting = $derived(
		!!start &&
			!app.active &&
			!app.activeLocal &&
			!app.activeMulti &&
			!app.activeWater &&
			!app.studyView
	);
	const offline = $derived(offlineBasemap?.(config.theme));

	let dragDepth = 0;
	/** Height kept free above the dock for the map's control row (the zoom
	 * buttons stack two high on desktop). */
	const MAP_CONTROL_ROW = 64;
	const dyn = ctrl.dynamics;
	let timelineHeight = $state(0);
	const dynamicsShown = $derived(
		app.mode === 'dynamics' && !!dyn.current?.run && dyn.current.localId === app.activeLocal?.id
	);
	const waterShown = $derived(!app.studyView && !dynamicsShown && !!app.activeWater?.run);
	const mcTimeShown = $derived(
		!app.studyView && !dynamicsShown && !waterShown && !!app.activeMulti?.time.completed
	);
	const docked = $derived(dynamicsShown || waterShown || mcTimeShown);
	$effect(() => {
		dyn.theme = config.theme;
	});
	// Keep hidden calculations from running after Experimental is turned off.
	$effect(() => {
		if (!app.dynamicsEnabled) untrack(() => dyn.player.pause());
		if (!app.waterEnabled) untrack(() => ctrl.water.pause());
		if (!app.preferences.experimental) for (const c of untrack(() => app.multiCases)) c.time.stop();
	});
	/** Phone with a panel open: the playback bar sits flush on the bottom edge and the
	 * sheet stands on top of it, so the bar never covers the sheet's content. */
	const sheetOpen = $derived(app.compactLayout && !!layout.drawer && !app.zen);
	// What the playback dock covers, from the bottom edge (it sits 12 px up,
	// with room for each compact timeline, flush under an open sheet).
	$effect(() => {
		const gap = app.compactLayout ? (sheetOpen ? 0 : waterShown || mcTimeShown ? 8 : 40) : 12;
		app.dockInset = docked && timelineHeight > 0 ? timelineHeight + gap : 0;
	});
	// Chrome anchored at the bottom (toasts, map controls, the host app's own
	// notices outside this shell) clears the dock through this variable.
	$effect(() => {
		const root = config.element?.style;
		if (!root) return;
		if (app.dockInset > 0) root.setProperty('--tellegen-timeline-clear', `${app.dockInset + 8}px`);
		else root.removeProperty('--tellegen-timeline-clear');
		return () => root.removeProperty('--tellegen-timeline-clear');
	});
	// When the dock opens, frame the case in the map above it: the event that
	// was just simulated must not sit behind the traces.
	let dockFramed = false;
	$effect(() => {
		const open = app.dockInset > 0;
		if (open && !dockFramed) {
			const id = untrack(() => app.activeLocal?.id ?? app.activeMulti?.id);
			if (id) void app.requestFrame(id);
		}
		dockFramed = open;
	});

	// ShellEnvironment drops the affordance when no fine pointer is attached;
	// forget any drag that was in flight so the next one counts from zero.
	$effect(() => {
		if (config.caseFiles === false || !ctrl.showFileDropUi) {
			dragDepth = 0;
			app.dragOver = false;
		}
	});

	$effect(() => {
		if (app.studyView) return;
		let hasDisplayMode = false;
		for (const option of ctrl.displayOptions) {
			if (option.mode === app.displayMode) {
				hasDisplayMode = true;
				break;
			}
		}
		if (ctrl.displayOptions.length > 0 && !hasDisplayMode) {
			app.displayMode = 'price';
		}
	});

	onMount(() => {
		if (start) return;
		// If the host supplies its own cases, frame those cases on mount.
		if (config.loadDefaultCases) {
			if (!ctrl.casesLoaded) void ctrl.load();
		} else {
			void app.requestFrame('all');
		}
	});

	// Only a result for a case opened by this picker or drop can advance that import.
	$effect(() => {
		if (!config.onFileImport) return;
		const local = app.activeLocal;
		const multi = app.activeMulti;
		if (local?.solution) untrack(() => showImportResult(local));
		if (multi?.result) untrack(() => showImportResult(multi));
	});

	function dragHasFiles(e: DragEvent): boolean {
		return (
			config.caseFiles !== false &&
			ctrl.showFileDropUi &&
			(e.dataTransfer?.types.includes('Files') ?? false) &&
			ownsFileDrop(e, config.element)
		);
	}

	function onDragEnter(e: DragEvent) {
		if (!dragHasFiles(e)) return;
		e.preventDefault();
		dragDepth++;
		app.dragOver = true;
	}

	function onDragLeave(e: DragEvent) {
		if (!dragHasFiles(e)) return;
		dragDepth = Math.max(0, dragDepth - 1);
		if (dragDepth === 0) app.dragOver = false;
	}

	function onDragOver(e: DragEvent) {
		if (!dragHasFiles(e)) return;
		e.preventDefault();
	}

	function onDrop(e: DragEvent) {
		dragDepth = 0;
		app.dragOver = false;
		if (e.defaultPrevented || !dragHasFiles(e)) return;
		e.preventDefault();
		if (e.dataTransfer) ctrl.ingestDrop(e.dataTransfer, config.onFileImport);
	}
</script>

<svelte:window
	onkeydown={(e) => {
		if (e.key !== 'Escape' || e.defaultPrevented) return;
		// Escape first leaves a bus placement, then clears the selection.
		if (app.busPlacement) {
			e.preventDefault();
			app.busPlacement = null;
		} else ctrl.clearSelection();
	}}
	ondragenter={onDragEnter}
	ondragleave={onDragLeave}
	ondragover={onDragOver}
	ondrop={onDrop}
/>

<ShellEnvironment />
<CollectionChooser />

<!-- The side panels end above the map's control row (zoom, attribution,
     diagram), which sits on the dock while it is open. -->
<main
	style:--tellegen-dock-bottom={(dynamicsShown || mcTimeShown) && !app.compactLayout
		? `${app.dockInset + 8 + MAP_CONTROL_ROW}px`
		: undefined}
>
	{#if !starting}
		<TellegenMap
			onbusclick={ctrl.selectBus}
			onlocalbusclick={ctrl.selectLocalBus}
			onbranchclick={ctrl.selectBranch}
			onlocalbranchclick={ctrl.selectLocalBranch}
			onmultibusclick={ctrl.selectMultiBus}
			onmultiedgeclick={ctrl.selectMultiEdge}
			onplacecase={ctrl.placeCase}
			onmapclick={ctrl.clearSelection}
			theme={config.theme}
			cartoApiKey={config.cartoApiKey || undefined}
			hideBasemapLabels={false}
			dynamicsLayers={dyn.mapLayers}
			dynamicsTooltip={dyn.tooltip}
			{extraLayers}
			{flowDirections}
			offlineBasemap={offline}
		/>
	{/if}

	<AppHeader {onhome} {headerStatus} start={starting ? start : undefined} />
	<PanelHost />
	<NotificationCenter />
	{#if !app.studyView && app.activeWater}
		{#key app.activeWater}
			<WaterToolAccess current={app.activeWater} dialogOnly />
		{/key}
	{/if}
	<CommandPalette />
	{#if !starting}
		<MapKey {flowDirections} />
		{#if networkPanel.followSelection !== false}<SelectionInspector />{/if}
		<ControlPanel
			{flowDirections}
			caseNote={networkPanel.caseNote}
			initiallyOpen={networkPanel.open ?? true}
			followSelection={networkPanel.followSelection ?? true}
			calculation={networkPanel.calculation ?? true}
			solveCard={networkPanel.solveCard ?? true}
			displayControls={networkPanel.displayControls ?? true}
		/>
	{/if}
	{#if !app.studyView && app.dynamicsEnabled}<DynamicsPanel />{/if}
	{#if dynamicsShown}
		<DynamicsTimeline bind:dockHeight={timelineHeight} flush={sheetOpen} />
	{:else if waterShown}
		<WaterTimeline bind:dockHeight={timelineHeight} flush={sheetOpen} />
	{:else if mcTimeShown}
		<McTimeTimeline bind:dockHeight={timelineHeight} flush={sheetOpen} />
	{/if}
	<LogPanel />
	<SettingsPanel />
	{#if !app.studyView}
		{#if config.caseFiles !== false}<DropZone />{/if}
		<PlacementCue />
	{/if}
</main>

<style>
	main {
		position: fixed;
		inset: 0;
		overflow: hidden;
	}
</style>
