<script lang="ts">
	import UsageObserver from '#lib/analytics/UsageObserver.svelte';
	import SeoHead from '#lib/components/SeoHead.svelte';
	import WaterDemo from '#lib/demos/shared/WaterDemo.svelte';
	import { UAE } from '#lib/demos/uae/region.js';
</script>

<SeoHead
	path="/water-visible/uae/"
	title="UAE water and power in tellegen"
	description="Place a data center on the UAE grid and compare what each way of cooling it asks of power and water."
	socialDescription="Place a data center on the UAE grid and compare what each way of cooling it asks of power and water."
/>

<UsageObserver />
<WaterDemo regions={[UAE]} />
