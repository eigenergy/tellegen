<script lang="ts">
	import { getAppState } from '../context.svelte.js';

	const app = getAppState();
</script>

{#if app.placingId && !app.activeWater?.diagram}
	<div class="placement-cue">Click to place</div>
{/if}

<style>
	.placement-cue {
		position: absolute;
		left: 50%;
		bottom: 52px;
		z-index: var(--z-cue);
		transform: translateX(-50%);
		padding: 8px 12px;
		background: var(--panel);
		border: 1px solid var(--accent);
		border-radius: var(--radius-control);
		color: var(--text-accent);
		font-size: 12px;
		box-shadow: var(--elev-cue);
		pointer-events: none;
	}

	@media (max-width: 420px) {
		.placement-cue {
			bottom: 38px;
			width: calc(100% - 28px);
			text-align: center;
		}
	}
</style>
