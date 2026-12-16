<script lang="ts">
	import { getController, PanelFrame, type SolvableCase } from '@tellegen/svelte';
	import { caseRevision } from '@tellegen/svelte/webmcp';
	import { contingencyAttachment } from './input.svelte.js';
	import { OutageStudy } from './session.svelte.js';

	let { c }: { c: SolvableCase } = $props();
	const ctrl = getController();
	let open = $state(false);
	let used = $state(false);
	const session = $derived(
		used ? new OutageStudy(ctrl, c, caseRevision(c), contingencyAttachment(c)) : null
	);
	$effect(() => {
		const current = session;
		return () => current?.dispose();
	});
</script>

<PanelFrame
	id="contingencies"
	title="N−1 analysis"
	side="left"
	width={400}
	order={15}
	bind:open
	onopen={() => (used = true)}
>
	{#if session}
		{#key session}
			{#await import('./StudyForm.svelte')}
				<p role="status">Opening contingency analysis…</p>
			{:then module}
				<module.default {session} />
			{:catch}
				<p role="alert">The analysis panel could not load. Close and reopen it to retry.</p>
			{/await}
		{/key}
	{/if}
</PanelFrame>
