<script lang="ts">
	// Name the stylesheet, not the package root: a specifier with no extension
	// cannot match the ambient `*.css` declaration. Same file, via `./*.css`.
	import '@fontsource-variable/ibm-plex-sans/index.css';
	import '@fontsource/ibm-plex-sans-condensed/400.css';
	import '@fontsource/ibm-plex-sans-condensed/600.css';
	import '@tellegen/svelte/styles.css';
	import { TellegenProvider } from '@tellegen/svelte';
	import { PUBLIC_CARTO_BASEMAP_KEY } from '$app/env/public';
	import Analytics from '#lib/analytics/Analytics.svelte';
	import { PUBLIC_TELLEGEN_ACOPF_WASM_URL } from '$app/env/public';
	import { PUBLIC_TELLEGEN_WATER_WASM_URL } from '$app/env/public';
	import { PUBLIC_WEBMCP_ORIGIN_TRIAL_TOKEN } from '$app/env/public';
	import { page } from '$app/state';

	let { children } = $props();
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
<TellegenProvider
	apiBase="/api"
	loadDefaultCases={!page.route.id?.startsWith('/water-visible')}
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
	acOpfWasmUrl={PUBLIC_TELLEGEN_ACOPF_WASM_URL}
	waterWasmUrl={PUBLIC_TELLEGEN_WATER_WASM_URL}
	{waterExamples}
	cartoApiKey={PUBLIC_CARTO_BASEMAP_KEY}
>
	{@render children()}
</TellegenProvider>

<style>
	:global(body) {
		margin: 0;
	}
</style>
