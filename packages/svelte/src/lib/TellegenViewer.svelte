<script lang="ts">
	import TellegenProvider from './TellegenProvider.svelte';
	import TellegenShell from './TellegenShell.svelte';
	import type { TellegenUiOptions } from './context.svelte.js';

	let {
		apiBase,
		acOpfWasmUrl,
		loadDefaultCases,
		docsHref,
		orgHref,
		orgLabel,
		showFooter,
		menuLinks,
		distributionResultsPanel,
		dynamicsExample,
		theme,
		cartoApiKey,
		externalMaps
	}: TellegenUiOptions = $props();
</script>

<TellegenProvider
	{apiBase}
	{acOpfWasmUrl}
	{loadDefaultCases}
	{docsHref}
	{orgHref}
	{orgLabel}
	{showFooter}
	{menuLinks}
	{distributionResultsPanel}
	{dynamicsExample}
	{theme}
	{cartoApiKey}
	{externalMaps}
>
	<TellegenShell />
</TellegenProvider>
