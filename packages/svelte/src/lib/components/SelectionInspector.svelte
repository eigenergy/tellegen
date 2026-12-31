<script lang="ts">
	import { tick } from 'svelte';
	import { getAppState, getController } from '../context.svelte.js';
	import { getPanelLayout } from '../panels.svelte.js';
	import { inspectorBounds, placeInspector } from '../selection-anchor.js';
	import SelectionDetails from './SelectionDetails.svelte';

	const app = getAppState();
	const ctrl = getController();
	const layout = getPanelLayout();
	const free = $derived(inspectorBounds(layout, app));
	const span = $derived(free.right - free.left);
	// Leave a column for the selected mark whenever there is room for two columns.
	const width = $derived(
		span >= 568 ? Math.min(320, Math.floor(span / 2) - 24) : Math.min(312, span)
	);
	const active = $derived(
		!layout.compact &&
			ctrl.drawnOnMap &&
			(!!app.studyView ||
				(!app.activeMulti &&
					!app.activeWater &&
					!!ctrl.networkStats &&
					!(app.mode === 'dynamics' && !!app.activeLocal))) &&
			span >= 248 &&
			free.bottom - free.top >= 180 &&
			(!ctrl.inspectedPoint || span >= 568)
	);

	$effect(() => {
		layout.selectionOnMap = active;
		return () => (layout.selectionOnMap = false);
	});

	const shown = $derived(active && !app.zen && !!ctrl.selectionTarget);
	$effect(() => {
		layout.selectionInspectorShown = shown;
		return () => (layout.selectionInspectorShown = false);
	});

	const picking = $derived.by(() => {
		const panel = layout.panels.find((p) => p.id === 'network');
		return panel && layout.picking(app.selectedBus !== null ? 'bus' : 'branch', panel);
	});
	let height = $state(0);
	let expanded = $state.raw<typeof ctrl.selectionTarget>(null);
	const at = $derived(placeInspector(app.selectionAnchor, width, height, free));
	const folded = $derived(
		(span < 480 || picking) && !ctrl.inspectedPoint && expanded !== ctrl.selectionTarget
	);
	async function expand(event: MouseEvent & { currentTarget: HTMLButtonElement }) {
		const body = event.currentTarget.parentElement;
		const target = ctrl.selectionTarget;
		expanded = target;
		await tick();
		if (body?.isConnected && ctrl.selectionTarget === target)
			body.querySelector<HTMLElement>('[data-selection-title]')?.focus({ preventScroll: true });
	}
	function frame() {
		app.selectionFocus++;
	}
</script>

{#if shown}
	<aside
		class="selection-inspector glass"
		aria-label="Selection"
		data-testid="selection-inspector"
		data-place={at.side}
		style:width="{width}px"
		style:transform="translate({at.x}px, {at.y}px)"
		style:--tip="{at.tip}px"
		bind:offsetHeight={height}
	>
		{#key ctrl.selectionTarget}
			<div class="body" class:folded class:mode={folded} style:max-height="{at.limit}px">
				{#if folded}
					<button type="button" data-selection-title onclick={expand}>
						Inspect {app.selectedBus !== null
							? 'bus ' + app.selectedBus
							: 'branch ' + app.selectedBranch}
					</button>
					<button type="button" onclick={ctrl.clearSelection} aria-keyshortcuts="Escape">
						Clear
					</button>
				{:else if ctrl.inspectedPoint}
					<section aria-label="Selected equipment">
						<SelectionDetails onframe={!at.side && app.selectionAnchor ? frame : undefined} />
					</section>
				{:else}
					<SelectionDetails onframe={!at.side && app.selectionAnchor ? frame : undefined} />
				{/if}
			</div>
		{/key}
	</aside>
{/if}

<style>
	.selection-inspector {
		position: fixed;
		top: 0;
		left: 0;
		z-index: var(--z-chrome);
		background: var(--panel);
		border-radius: var(--radius-panel);
		box-shadow: var(--elev-1);
		color: var(--ink);
		font-family: var(--font-sans);
	}
	.body {
		box-sizing: border-box;
		padding: var(--space-lg) var(--space-xl);
		overflow: auto;
		overscroll-behavior: contain;
		border: 1px solid var(--line);
		border-radius: inherit;
	}
	.folded {
		display: flex;
		justify-content: space-between;
		gap: var(--space-sm);
		padding: var(--space-sm);
	}
	.folded button:first-child {
		margin-left: 0;
		color: var(--ink);
		font-weight: 600;
		overflow-wrap: anywhere;
	}
	.selection-inspector:not([data-place=''])::before {
		content: '';
		position: absolute;
		pointer-events: none;
		width: 12px;
		height: 12px;
		background: var(--panel);
		border: solid var(--line);
		border-width: 1px 0 0 1px;
		transform: translate(-50%, -50%) rotate(var(--angle));
	}
	[data-place='right']::before {
		left: 1px;
		top: var(--tip);
		--angle: -45deg;
	}
	[data-place='left']::before {
		left: calc(100% - 1px);
		top: var(--tip);
		--angle: 135deg;
	}
	[data-place='above']::before {
		left: var(--tip);
		top: calc(100% - 1px);
		--angle: 225deg;
	}
	[data-place='below']::before {
		left: var(--tip);
		top: 1px;
		--angle: 45deg;
	}
</style>
