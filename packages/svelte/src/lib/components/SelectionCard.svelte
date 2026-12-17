<script lang="ts">
	import { getAppState, getController } from '../context.svelte.js';
	import { getPanelLayout } from '../panels.svelte.js';
	import { placeCard } from '../selection-anchor.js';
	import DemandSlider from './DemandSlider.svelte';
	import PowerFlowDetails from './PowerFlowDetails.svelte';
	import RatingSlider from './RatingSlider.svelte';
	import ResponseTrace from './ResponseTrace.svelte';
	import SensitivityReadout from './SensitivityReadout.svelte';
	import TopMovers from './TopMovers.svelte';

	/** The selected bus or line's values and its demand or rating slider, on
	 * the map beside the element. While it is mounted on a layout that is not
	 * compact, and the network is drawn on the map, the Network panel leaves the
	 * selection out and does not open for one (`PanelLayout.selectionOnMap`). A
	 * phone, a single-line diagram and a dynamics study keep the selection in
	 * the panel. */
	const app = getAppState();
	const ctrl = getController();
	const layout = getPanelLayout();

	const WIDTH = 312;

	/** The card is where this layout shows a selection. */
	const active = $derived(
		!layout.compact &&
			!app.studyView &&
			!app.activeMulti &&
			!app.activeWater &&
			ctrl.drawnOnMap &&
			!!ctrl.networkStats &&
			!(app.mode === 'dynamics' && !!app.activeLocal)
	);
	$effect(() => {
		layout.selectionOnMap = active;
		return () => (layout.selectionOnMap = false);
	});

	const acpf = $derived(ctrl.activeFormulation === 'acpf');
	const sensitivity = $derived(!!(ctrl.selectedSensitivity || app.sensitivityLoading));
	const bus = $derived(app.selectedBus !== null && (acpf || sensitivity));
	const line = $derived(
		app.selectedBranch !== null && (acpf || sensitivity || !!ctrl.selectedBranchData)
	);
	const shown = $derived(active && !app.zen && (bus || line));
	$effect(() => {
		layout.selectionCardShown = shown;
		return () => (layout.selectionCardShown = false);
	});

	let height = $state(0);
	/** The map between the docks, clear of the header, the key and the playback dock. */
	const free = $derived({
		left: layout.dockWidth('left') + 28,
		top: app.headerInset + 12,
		right: layout.viewportWidth - layout.dockWidth('right') - layout.keyInset - 16,
		bottom: layout.viewportHeight - Math.max(app.dockInset, 0) - 16
	});
	const at = $derived(placeCard(app.selectionAnchor, WIDTH, height, free));
</script>

{#if shown}
	<aside
		class="selection-card"
		aria-label="Selection"
		data-testid="selection-card"
		bind:clientHeight={height}
		style:width="{WIDTH}px"
		style:max-height="{Math.max(160, free.bottom - free.top)}px"
		style:transform="translate({at.x}px, {at.y}px)"
	>
		{#if acpf}
			<PowerFlowDetails />
		{:else if bus}
			<SensitivityReadout />
			<DemandSlider />
			<ResponseTrace />
			{#if ctrl.showMoverSlot}<TopMovers />{/if}
		{:else}
			<SensitivityReadout />
			{#if sensitivity}<RatingSlider />{/if}
			{#if ctrl.showMoverSlot}<TopMovers />{/if}
		{/if}
	</aside>
{/if}

<style>
	/* A card that follows its element as the map moves, so it is placed by a
	   transform and never animates between positions. */
	.selection-card {
		position: fixed;
		top: 0;
		left: 0;
		z-index: var(--z-chrome);
		box-sizing: border-box;
		padding: 14px 16px;
		overflow: auto;
		overscroll-behavior: contain;
		background: var(--panel);
		border: 1px solid var(--line);
		border-radius: var(--radius-panel);
		box-shadow: var(--elev-2);
		color: var(--ink);
		font-family: var(--font-sans);
		animation: arrive var(--dur-fast) var(--ease-out);
	}
	@keyframes arrive {
		from {
			opacity: 0;
		}
	}
	@media (prefers-reduced-motion: reduce) {
		.selection-card {
			animation: none;
		}
	}
</style>
