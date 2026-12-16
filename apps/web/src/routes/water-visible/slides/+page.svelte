<script lang="ts">
	import SeoHead from '#lib/components/SeoHead.svelte';
	import WaterDemo from '#lib/demos/shared/WaterDemo.svelte';
	import { TEXAS } from '#lib/demos/texas/region.js';
	import { UAE } from '#lib/demos/uae/region.js';
</script>

<SeoHead
	path="/water-visible/slides/"
	title="The water and energy footprint of a data center"
	description="Slides on the live Texas7k and UAE grids: what cooling a data center asks of power and water."
	socialDescription="Slides on the live Texas7k and UAE grids: what cooling a data center asks of power and water."
/>

<WaterDemo
	regions={[TEXAS, UAE]}
	story
	event="4th Abu Dhabi Water and Energy Majlis, 8 December 2026"
/>
