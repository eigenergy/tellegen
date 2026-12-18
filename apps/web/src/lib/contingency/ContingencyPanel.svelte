<script lang="ts">
	import { getController, PanelFrame, type SolvableCase } from '@tellegen/svelte';
	import { caseRevision } from '@tellegen/svelte/webmcp';
	import { contingencyAttachment } from './input.svelte.js';
	import { OutageStudy } from './session.svelte.js';
	import { initialChoices } from './study.js';

	let { c }: { c: SolvableCase } = $props();
	const ctrl = getController();
	const named = $derived(!!contingencyAttachment(c)?.deck.con);
	let open = $state(false);
	let used = $state(false);
	// Keep the form for this case revision. Changing files retires the
	// previous worker and results without losing compatible choices.
	const form = $derived.by(() => {
		if (!used) return null;
		const choices = $state(initialChoices());
		return { revision: caseRevision(c), choices };
	});
	const session = $derived(
		form && new OutageStudy(ctrl, c, form.revision, contingencyAttachment(c), form.choices)
	);
	$effect(() => {
		const current = session;
		return () => current?.dispose();
	});
</script>

<PanelFrame
	id="contingencies"
	title={named ? 'Contingency analysis' : 'N−1 analysis'}
	tabLabel={named ? 'Contingency' : 'N−1'}
	side="left"
	width={400}
	order={15}
	picking={session?.detail && session.base ? 'both' : undefined}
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
