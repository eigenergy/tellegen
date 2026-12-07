<script lang="ts">
	import type { Region } from './region.js';

	let { region }: { region: Region } = $props();
</script>

<!-- What the region's grid is, and where it comes from, as its licences ask. -->
<p class="attribution">
	<span class="synthetic">{region.synthetic}</span>
	{#each region.credit as part, i (i)}{#if part.href}<a href={part.href}>
				{part.text}
			</a>{:else}{part.text}{/if}{/each}
</p>

<style>
	.attribution {
		margin: 0;
		font-size: var(--fs-label, 12px);
		color: var(--text-secondary);
	}
	.synthetic {
		display: block;
	}
	a {
		color: inherit;
	}
	a:focus-visible {
		outline: 2px solid var(--focus-ring);
		outline-offset: 2px;
	}
</style>
