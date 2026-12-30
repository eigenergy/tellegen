<script lang="ts">
	import TellegenProvider from './TellegenProvider.svelte';
	import TellegenShell from './TellegenShell.svelte';
	import type { TellegenUiOptions } from './context.svelte.js';

	let {
		onFileImport,
		onAction,
		apiBase,
		acOpfWasmUrl,
		waterWasmUrl,
		waterExamples,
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
		externalMaps,
		emptyMapTiles,
		caseFiles
	}: TellegenUiOptions = $props();
</script>

<TellegenProvider
	{onFileImport}
	{onAction}
	{apiBase}
	{acOpfWasmUrl}
	{waterWasmUrl}
	{waterExamples}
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
	{emptyMapTiles}
	{caseFiles}
>
	<TellegenShell />
</TellegenProvider>
