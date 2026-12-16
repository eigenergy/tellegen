<script lang="ts">
	import { onMount } from 'svelte';
	import { LearnMore, TellegenShell, Tour, getController } from '@tellegen/svelte';
	import SeoHead from '#lib/components/SeoHead.svelte';
	import StudyWorkspace from '#lib/studies/StudyWorkspace.svelte';
	import { WORKSPACE_TOUR } from '#lib/tours.js';
	import WaterExampleLink from '#lib/components/WaterExampleLink.svelte';

	import { StudyWorkspace as Workspace } from '#lib/studies/workspace.svelte.js';
	import Start from '#lib/components/Start.svelte';
	import CaseDialog from '#lib/components/CaseDialog.svelte';

	const ctrl = getController();
	const workspace = new Workspace(ctrl);
	let studies: StudyWorkspace;
	let dialog: CaseDialog;
	let defaultMap = $state(false);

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
<TellegenShell start={defaultMap ? undefined : start} />
<StudyWorkspace {workspace} bind:this={studies} />
<CaseDialog bind:this={dialog} />
<Tour id="workspace" steps={WORKSPACE_TOUR} ready={!!ctrl.activeSolvable?.network} />
<LearnMore />
<WaterExampleLink />
