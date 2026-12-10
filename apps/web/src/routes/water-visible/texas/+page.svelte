<script lang="ts">
	import UsageObserver from '#lib/analytics/UsageObserver.svelte';
	import SeoHead from '#lib/components/SeoHead.svelte';
	import WaterDemo from '#lib/demos/shared/WaterDemo.svelte';
	import { TEXAS } from '#lib/demos/texas/region.js';
</script>

<SeoHead
	path="/water-visible/texas/"
	title="Texas water and power in tellegen"
	description="Compare electricity costs and water use for data-center cooling on the Texas7k grid and the Austin water network."
/>

<UsageObserver />
<WaterDemo regions={[TEXAS]} />
