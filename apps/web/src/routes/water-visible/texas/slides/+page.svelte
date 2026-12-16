<script lang="ts">
	import SeoHead from '#lib/components/SeoHead.svelte';
	import WaterDemo from '#lib/demos/shared/WaterDemo.svelte';
	import { TEXAS } from '#lib/demos/texas/region.js';
</script>

<!-- The Texas slides alone. -->
<SeoHead
	path="/water-visible/texas/slides/"
	title="The water and energy footprint of a data center in Texas"
	description="Slides on the live Texas7k grid and Austin's water network: what cooling a data center asks of power and water."
	socialDescription="Slides on the live Texas7k grid and Austin's water network: what cooling a data center asks of power and water."
/>

<WaterDemo regions={[TEXAS]} story />
