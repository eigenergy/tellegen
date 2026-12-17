<script lang="ts">
	const title = 'Bus size increases with the larger of active demand and generation at that bus.';
</script>

<div class="sizes" {title}>
	<strong>Bus size <span>(MW)</span></strong>
	<span>max(demand, generation)</span>
</div>

<style>
	.sizes {
		display: flex;
		justify-content: space-between;
		flex-wrap: wrap;
		column-gap: var(--space-sm);
		line-height: 1.5;
		font-size: var(--fs-label);
		color: var(--text-secondary);
	}
	strong {
		color: var(--ink);
		font-weight: 600;
	}
	span {
		white-space: nowrap;
	}
	strong span {
		font-weight: 400;
	}
	@container scales (min-width: 505px) {
		.sizes {
			flex-direction: column;
		}
	}
</style>
