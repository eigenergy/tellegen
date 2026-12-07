<script lang="ts">
	import SeoHead from '#lib/components/SeoHead.svelte';
	import { TEXAS } from '#lib/demos/texas/region.js';
	import { UAE } from '#lib/demos/uae/region.js';

	/** Texas first, then the UAE. */
	const DEMOS = [
		{ region: TEXAS, title: 'Texas', grid: 'Texas7k grid, Austin water network' },
		{ region: UAE, title: 'United Arab Emirates', grid: 'UAE grid and water plants' }
	];
</script>

<SeoHead
	path="/water-visible/"
	title="Water and power in tellegen"
	description="Place a data center on a power grid and compare what each way of cooling it asks of power and water, in Texas and in the UAE."
	socialDescription="Place a data center on a power grid and compare what each way of cooling it asks of power and water, in Texas and in the UAE."
/>

<main class="landing">
	<h1>Water and power</h1>
	<ol class="demos">
		{#each DEMOS as demo (demo.region.id)}
			<li>
				<a href={demo.region.path}>
					<span class="name">{demo.title}</span>
					<span class="grid">{demo.grid}</span>
				</a>
				<p class="synthetic">{demo.region.synthetic}</p>
			</li>
		{/each}
	</ol>
	<a class="slides" href="/water-visible/slides/">Slides</a>
</main>

<style>
	.landing {
		min-height: 100dvh;
		max-width: 720px;
		margin: 0 auto;
		padding: 40px 16px 60px;
		box-sizing: border-box;
		color: var(--ink);
	}
	h1 {
		margin: 0 0 24px;
		font-family: var(--font-display);
		font-size: 34px;
		letter-spacing: 0;
	}
	.demos {
		display: grid;
		gap: 16px;
		margin: 0 0 28px;
		padding: 0;
		list-style: none;
	}
	.demos li {
		display: grid;
		gap: 8px;
	}
	.demos a {
		display: grid;
		gap: 4px;
		padding: 18px 20px;
		border: 1px solid var(--line);
		border-radius: var(--radius-panel, 10px);
		background: var(--panel);
		color: inherit;
		text-decoration: none;
	}
	.demos a:hover {
		border-color: var(--accent);
	}
	.demos a:focus-visible,
	.slides:focus-visible {
		outline: 2px solid var(--focus-ring);
		outline-offset: 2px;
	}
	.name {
		font-size: 22px;
		font-weight: 600;
	}
	.grid {
		font-size: 15px;
		color: var(--text-secondary);
	}
	.synthetic {
		margin: 0 4px;
		font-size: 13px;
		color: var(--text-secondary);
	}
	.slides {
		color: var(--accent);
		font-size: 16px;
	}
</style>
