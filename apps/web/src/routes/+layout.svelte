<script lang="ts">
	// Name the stylesheet, not the package root: a specifier with no extension
	// cannot match the ambient `*.css` declaration. Same file, via `./*.css`.
	import '@fontsource-variable/ibm-plex-sans/index.css';
	import '@fontsource/ibm-plex-sans-condensed/400.css';
	import '@fontsource/ibm-plex-sans-condensed/600.css';
	import '@tellegen/svelte/styles.css';
	import { TellegenProvider } from '@tellegen/svelte';
	import { PUBLIC_CARTO_BASEMAP_KEY, PUBLIC_TELLEGEN_EXTERNAL_MAPS } from '$app/env/public';
	import { browserAnalytics, trackUsage } from '#lib/analytics/client.js';
	import Analytics from '#lib/analytics/Analytics.svelte';
	import { PUBLIC_TELLEGEN_ACOPF_WASM_URL } from '$app/env/public';
	import { PUBLIC_TELLEGEN_WATER_WASM_URL } from '$app/env/public';
	import { PUBLIC_WEBMCP_ORIGIN_TRIAL_TOKEN } from '$app/env/public';
	import { page } from '$app/state';
	import { onMount } from 'svelte';

	// Once mounted, the provider owns live changes and resets to the system theme.
	onMount(() => {
		delete document.documentElement.dataset.theme;
	});

	let { children } = $props();
	const uae = $derived(page.route.id?.startsWith('/water-visible') ?? false);
	// Chrome and Edge run separate WebMCP trials, each with its own token, so the
	// setting may hold several, separated by commas or whitespace (tokens are base64).
	// Svelte's meta typings predate origin trials, so the attributes go through a spread.
	// Bundled water networks for the case menu (with the water engine and
	// Experimental features on). `/?example=townsville` opens one.
	const waterExamples = [
		{
			id: 'townsville',
			label: 'Townsville',
			region: 'Water, Queensland',
			url: '/examples/water/townsville.inp.gz',
			fileName: 'townsville.inp'
		}
	];
	const originTrials: Record<string, string>[] = (PUBLIC_WEBMCP_ORIGIN_TRIAL_TOKEN ?? '')
		.split(/[\s,]+/)
		.filter(Boolean)
		.map((content) => ({ 'http-equiv': 'origin-trial', content }));
</script>

<svelte:head>
	<!-- Enables WebMCP (document.modelContext) for visitors during the browser origin trials. -->
	{#each originTrials as originTrial (originTrial.content)}
		<meta {...originTrial} />
	{/each}
</svelte:head>

<Analytics />
<!-- The UAE demo solves a DC dispatch only: it loads neither the default cases nor the
     optional AC and water solvers (the AC one alone is 2.5 MB compressed), which matters on
     a phone at a venue. -->
<TellegenProvider
	apiBase="/api"
	onFileImport={() => browserAnalytics()?.beginImport()}
	onAction={(action) => trackUsage(`feature.${action}`)}
	loadDefaultCases={!uae}
	showFooter={true}
	orgHref="https://github.com/eigenergy"
	orgLabel="Eigenergy Group, University of Michigan"
	menuLinks={[
		{ label: "What's new", href: '/changelog/' },
		{ label: 'Credits', href: '/credits/' },
		{ label: 'Privacy', href: '/privacy/' }
	]}
	distributionResultsPanel="studies"
	dynamicsExample={true}
	acOpfWasmUrl={uae ? undefined : PUBLIC_TELLEGEN_ACOPF_WASM_URL}
	waterWasmUrl={uae ? undefined : PUBLIC_TELLEGEN_WATER_WASM_URL}
	{waterExamples}
	cartoApiKey={PUBLIC_CARTO_BASEMAP_KEY}
	externalMaps={PUBLIC_TELLEGEN_EXTERNAL_MAPS === 'on'}
>
	{@render children()}
</TellegenProvider>

<style>
	:global(body) {
		margin: 0;
	}
</style>
