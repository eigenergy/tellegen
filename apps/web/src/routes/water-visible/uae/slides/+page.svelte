<script lang="ts">
	import SeoHead from '#lib/components/SeoHead.svelte';
	import WaterDemo from '#lib/demos/shared/WaterDemo.svelte';
	import { UAE } from '#lib/demos/uae/region.js';
</script>

<!-- The UAE slides alone, numbered as /water-visible/slides/ was before Texas came first. -->
<SeoHead
	path="/water-visible/uae/slides/"
	title="The water and energy footprint of a data center"
	description="Seven slides on the live UAE grid: what cooling a data center asks of power and water."
	socialDescription="Seven slides on the live UAE grid: what cooling a data center asks of power and water."
/>

<WaterDemo regions={[UAE]} story event="4th Abu Dhabi Water and Energy Majlis, 8 December 2026" />
