<script lang="ts">
	import { onMount, tick } from 'svelte';
	import { replaceState } from '$app/navigation';
	import { page } from '$app/state';
	import { LearnMore, TellegenShell, Tour, getController, getPanelLayout } from '@tellegen/svelte';
	import SeoHead from '#lib/components/SeoHead.svelte';
	import ContingencyPanel from '#lib/contingency/ContingencyPanel.svelte';
	import StudyWorkspace from '#lib/studies/StudyWorkspace.svelte';
	import { WORKSPACE_TOUR } from '#lib/tours.js';
	import WaterExampleLink from '#lib/components/WaterExampleLink.svelte';

	import { StudyWorkspace as Workspace } from '#lib/studies/workspace.svelte.js';
	import Start from '#lib/components/Start.svelte';
	import { michiganMap } from '#lib/michigan/map.js';
	import CaseDialog from '#lib/components/CaseDialog.svelte';

	const ctrl = getController();
	const panels = getPanelLayout();
	const michigan = michiganMap();
	const layers = $derived(michigan.layers());
	const workspace = new Workspace(ctrl);
	let studies: StudyWorkspace;
	let dialog: CaseDialog;
	let defaultMap = $state(false);

	async function home() {
		ctrl.deactivateCase();
		defaultMap = false;
		for (const panel of panels.panels) {
			if (panel.open || panels.drawer === panel.id) panels.hide(panel);
		}
		const url = new URL(location.href);
		for (const key of ['case', 'study', 'examples', 'example', 'sel', 'view'])
			url.searchParams.delete(key);
		if (url.href !== location.href) replaceState(url, page.state);
		await tick();
		document.getElementById('start-title')?.focus();
	}

	onMount(() => {
		const params = new URL(location.href).searchParams;
		if (params.get('study')) return;
		const id = params.get('case');
		if (id === 'default') {
			defaultMap = true;
			if (!ctrl.casesLoaded) void ctrl.load();
		} else if (id || params.has('examples')) void dialog.examples(id);
	});
</script>

<SeoHead
	path="/"
	title="tellegen"
	description="Power flow and OPF in the browser."
	socialDescription="Power flow and OPF in the browser."
/>

{#snippet start(chooseFiles: () => void, chooseFolder: () => void)}
	<Start
		{chooseFiles}
		{chooseFolder}
		{workspace}
		openSaved={(id) => studies.openSaved(id)}
		generate={() => dialog.generate()}
		examples={() => dialog.examples()}
	/>
{/snippet}
<TellegenShell
	flowDirections
	onhome={home}
	extraLayers={layers}
	start={defaultMap ? undefined : start}
/>
{#if layers.length}
	<p class="sr-only" role="status">
		Geographic map of the synthetic grid in southern Michigan and nearby Ontario. The single-line
		diagram also offers a schematic layout.
	</p>
{/if}
<StudyWorkspace {workspace} bind:this={studies} />
<CaseDialog bind:this={dialog} openGenerated={michigan.open} />
{#if ctrl.activeSolvable?.network && !ctrl.app.studyView && !ctrl.app.activeMulti}
	{#key ctrl.activeSolvable}
		<ContingencyPanel c={ctrl.activeSolvable} />
	{/key}
{/if}
<Tour
	id="workspace"
	steps={WORKSPACE_TOUR}
	autoStart={defaultMap}
	ready={!!ctrl.activeSolvable?.network}
/>
<LearnMore />
<WaterExampleLink />
