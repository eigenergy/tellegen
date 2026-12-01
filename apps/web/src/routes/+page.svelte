<script lang="ts">
	import { LearnMore, TellegenShell, Tour, getController } from '@tellegen/svelte';
	import UsageObserver from '#lib/analytics/UsageObserver.svelte';
	import SeoHead from '#lib/components/SeoHead.svelte';
	import StudyWorkspace from '#lib/studies/StudyWorkspace.svelte';
	import { WORKSPACE_TOUR } from '#lib/tours.js';
	import WaterExampleLink from '#lib/components/WaterExampleLink.svelte';

	const ctrl = getController();
</script>

<SeoHead
	path="/"
	title="tellegen"
	description="Power flow and OPF in the browser."
	socialDescription="Power flow and OPF in the browser."
/>

<UsageObserver />
<TellegenShell />
<StudyWorkspace />
<Tour id="workspace" steps={WORKSPACE_TOUR} ready={!!ctrl.activeSolvable?.network} />
<LearnMore />
<WaterExampleLink />
