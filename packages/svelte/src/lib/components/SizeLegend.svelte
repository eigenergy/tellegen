<script lang="ts">
	import { busRadius } from '../colors.js';
	import { getAppState } from '../context.svelte.js';

	const app = getAppState();

	const title = 'Bus size follows the larger of demand and generation in MW.';
</script>

<div class="sizes" {title}>
	<strong>Bus size (MW)</strong>
	<!-- Phone markers also shrink with zoom, so a fixed ruler would be misleading. -->
	<span class={{ 'sr-only': !app.compactLayout }}>max(demand, generation)</span>
	{#if !app.compactLayout}
		<div class="samples">
			{#each [10, 100, 500] as mw (mw)}
				<span>
					<svg width={2 * busRadius(mw)} height="28" aria-hidden="true">
						<circle cx={busRadius(mw)} cy="14" r={busRadius(mw)} fill="currentColor" />
					</svg>{mw}
				</span>
			{/each}
		</div>
	{/if}
</div>

<style>
	.sizes,
	.samples,
	.samples span {
		display: flex;
		align-items: center;
	}
	.sizes {
		justify-content: space-between;
		flex-wrap: wrap;
		gap: 4px 12px;
		font-size: var(--fs-label);
		color: var(--text-secondary);
	}
	strong {
		color: var(--ink);
		font-weight: 600;
	}
	.samples {
		gap: 10px;
	}
	.samples span {
		gap: 4px;
	}
	.samples svg {
		opacity: 0.8;
	}
	@container scales (min-width: 505px) {
		.sizes {
			flex-direction: column;
			align-items: start;
		}
	}
</style>
