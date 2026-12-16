<script lang="ts">
	import { onMount } from 'svelte';
	import { browserAnalytics } from './client.js';

	onMount(() => browserAnalytics()?.visit());
</script>

<svelte:window
	onstorage={(event) => browserAnalytics()?.onStorage(event.key)}
	onpageshow={() => browserAnalytics()?.visit()}
/>
