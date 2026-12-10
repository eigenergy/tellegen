<script lang="ts">
	import UsageObserver from '#lib/analytics/UsageObserver.svelte';
	import SeoHead from '#lib/components/SeoHead.svelte';
	import WaterDemo from '#lib/demos/shared/WaterDemo.svelte';
	import { UAE } from '#lib/demos/uae/region.js';
</script>

<SeoHead
	path="/water-visible/uae/"
	title="UAE water and power in tellegen"
	description="Compare electricity costs and water use for data-center cooling on the UAE grid and at its desalination plants."
/>

<UsageObserver />
<WaterDemo regions={[UAE]} />
