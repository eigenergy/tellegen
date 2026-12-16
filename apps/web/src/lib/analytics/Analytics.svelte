<script lang="ts">
	import { onMount } from 'svelte';
	import { browserAnalytics, listenForWithdrawal } from './client.js';

	onMount(() => {
		const disconnect = listenForWithdrawal();
		browserAnalytics()?.visit();
		return disconnect;
	});
</script>

<svelte:window
	onstorage={(event) => browserAnalytics()?.onStorage(event.key, event.newValue)}
	onpageshow={() => browserAnalytics()?.visit()}
/>
