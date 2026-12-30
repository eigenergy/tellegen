<script lang="ts">
	import { getAppState } from '../context.svelte.js';

	const app = getAppState();
	// The cues are for the map: none while a water diagram covers it.
	const cue = $derived(
		app.activeWater?.diagram
			? null
			: app.placingId
				? 'Click to place'
				: (app.busPlacement?.cue ?? null)
	);
</script>

{#if cue}
	<div class="placement-cue glass" role="status">{cue}</div>
{/if}

<style>
	/* A host with its own controls at the foot of the map lifts the cue above
	   them through --tellegen-cue-bottom. */
	.placement-cue {
		position: absolute;
		left: var(--tellegen-cue-center, 50%);
		bottom: var(--tellegen-cue-bottom, 52px);
		z-index: var(--z-cue);
		transform: translateX(-50%);
		padding: 8px 12px;
		background: var(--panel);
		border: 1px solid var(--accent);
		border-radius: var(--radius-control);
		color: var(--text-accent);
		font-size: 12px;
		box-shadow: var(--elev-1);
		pointer-events: none;
		animation: cue-in var(--dur-fast) ease-out;
	}
	@keyframes cue-in {
		from {
			opacity: 0;
			transform: translate(-50%, 4px);
		}
	}
	@media (prefers-reduced-motion: reduce) {
		.placement-cue {
			animation: none;
		}
	}

	@media (max-width: 420px) {
		.placement-cue {
			bottom: var(--tellegen-cue-bottom, 38px);
			width: calc(100% - 28px);
			text-align: center;
		}
	}
</style>
