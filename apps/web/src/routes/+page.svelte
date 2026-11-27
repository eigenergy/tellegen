<script lang="ts">
	import { TellegenShell, getController } from '@tellegen/svelte';
	import { page } from '$app/state';
	import { untrack } from 'svelte';
	import UsageObserver from '#lib/analytics/UsageObserver.svelte';
	import SeoHead from '#lib/components/SeoHead.svelte';
	import StudyWorkspace from '#lib/studies/StudyWorkspace.svelte';
	const controller = getController();
	let handledCase: string | null = null;
	$effect(() => {
		const id = page.url.searchParams.get('case');
		if (!id) {
			handledCase = null;
			return;
		}
		if (!controller.casesLoaded || id === handledCase) return;
		handledCase = id;
		if (controller.app.cases.some((c) => c.id === id && !c.unavailableReason)) {
			untrack(() => void controller.activateCase(id));
		}
	});
</script>

<SeoHead
	path="/"
	title="tellegen"
	description="Power flow and OPF in the browser."
	socialDescription="Power flow and OPF in the browser."
/>

<UsageObserver />
<TellegenShell>
	{#snippet hostedCaseActions(id)}
		{#if id === 'case7000'}<a class="water-study" href="/power-water/"
				>Open power and water study ↗</a
			>{/if}
	{/snippet}
</TellegenShell>
<StudyWorkspace />

<style>
	.water-study {
		display: block;
		width: fit-content;
		margin: 5px 0;
		font: inherit;
		font-size: 13px;
		font-weight: 600;
		color: var(--text-accent);
		text-underline-offset: 2px;
	}
</style>
