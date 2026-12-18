<script lang="ts">
	import type { Snippet } from 'svelte';
	import { getPanelLayout } from '../panels.svelte.js';
	import { getAppState, getUiConfig } from '../context.svelte.js';

	/** A bar of the host's own controls at the foot of the map, above the phone
	 * sheet and the playback dock. It lifts the placement cue above itself. */
	let { label, children }: { label: string; children: Snippet } = $props();

	const config = getUiConfig();
	const app = getAppState();
	const panels = getPanelLayout();
	// Center the tools and the instruction together over the usable map.
	const center = $derived(
		panels.compact || app.zen
			? '50%'
			: 'calc(50% + ' + (panels.dockWidth('left') - panels.dockWidth('right')) / 2 + 'px)'
	);
	let height = $state(0);

	$effect(() => {
		panels.mapActionHeight = height;
		return () => {
			panels.mapActionHeight = 0;
		};
	});
	$effect(() => {
		const root = config.element?.style;
		if (!root || height === 0) return;
		root.setProperty('--tellegen-cue-bottom', `calc(var(--map-action-bottom) + ${height + 8}px)`);
		root.setProperty('--tellegen-cue-center', center);
		return () => {
			root.removeProperty('--tellegen-cue-bottom');
			root.removeProperty('--tellegen-cue-center');
		};
	});
</script>

<div class="map-action-bar" role="toolbar" aria-label={label} bind:offsetHeight={height}>
	{@render children()}
</div>

<style>
	:global(.tellegen) {
		--map-action-bottom: max(
			16px,
			var(--tellegen-timeline-clear, 0px),
			var(--tellegen-sheet-clear, 0px)
		);
	}
	.map-action-bar {
		position: fixed;
		left: var(--tellegen-cue-center, 50%);
		bottom: var(--map-action-bottom);
		z-index: var(--z-map-action);
		display: flex;
		align-items: center;
		gap: var(--space-md, 12px);
		max-width: calc(100vw - 32px);
		box-sizing: border-box;
		padding: 8px 8px 8px 14px;
		transform: translateX(-50%);
		background: var(--panel);
		border: 1px solid var(--line);
		border-radius: var(--radius-panel);
		box-shadow: var(--elev-menu);
		color: var(--ink);
		font-family: var(--font-display);
		transition: bottom var(--dur-med) var(--ease-out);
	}
	@media (max-width: 760px) {
		/* Clear the zoom buttons at the right edge. */
		.map-action-bar {
			left: 16px;
			max-width: calc(100vw - 88px);
			transform: none;
		}
	}
</style>
