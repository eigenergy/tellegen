<script lang="ts">
	import { onDestroy, tick, untrack, type Component } from 'svelte';
	import { getAppState, getController } from '../../context.svelte.js';
	import { getCommandRegistry } from '../../commands.svelte.js';
	import { focusFirst, getPanelLayout } from '../../panels.svelte.js';
	import { answerShow, getLearnMore } from '../../learn/state.svelte.js';
	import { LEARN_NOTES } from '../../learn/notes.js';
	import type { LearnNote, LearnNoteEntry } from '../../learn/types.js';
	import PanelFrame from '../PanelFrame.svelte';

	let {
		notes = [],
		note
	}: {
		/** Notes of the page's own, beside the ones the package ships. */
		notes?: readonly LearnNoteEntry[];
		/** The note to show whatever the calculation; by default, the calculation's. */
		note?: string;
	} = $props();

	const app = getAppState();
	const ctrl = getController();
	const layout = getPanelLayout();
	const commands = getCommandRegistry();
	const learn = getLearnMore();

	$effect(() => {
		learn.notes = [
			...notes,
			...LEARN_NOTES.filter((entry) => !notes.some((n) => n.id === entry.id))
		];
		learn.pinned = note ?? null;
	});
	onDestroy(() => {
		learn.notes = [];
		learn.pinned = null;
		learn.showing = null;
		learn.asked = false;
		learn.open = false;
	});

	const id = $derived(learn.noteFor(ctrl.displayCase?.formulation));

	// `show` opens the panel once it has registered, then moves focus to the panel's
	// title, or to its dock or sheet where the title takes no focus.
	$effect(() => {
		if (!answerShow(learn, layout, id)) return;
		untrack(() => {
			if (app.zen) app.zen = false;
		});
		void tick().then(() => {
			const panel = document.querySelector<HTMLElement>('[data-panel="learn-more"]');
			focusFirst([
				panel?.querySelector<HTMLElement>('.title'),
				panel?.closest<HTMLElement>('[data-panel-dock], [data-panel-drawer]')
			]);
		});
	});

	onDestroy(
		commands.registerSource(() =>
			id
				? [
						{
							id: 'learn-more',
							title: 'Learn more: the mathematics',
							keywords: ['math', 'equations', 'explain', 'formulation', 'symbols', 'help'],
							run: () => {
								if (app.zen) app.zen = false;
								layout.show('learn-more');
							}
						}
					]
				: []
		)
	);

	// The note and its view load the first time the panel opens.
	let View = $state.raw<Component<{ note: LearnNote }> | null>(null);
	let loaded = $state.raw<LearnNote | null>(null);
	$effect(() => {
		const entry = learn.open && id ? learn.notes.find((n) => n.id === id) : undefined;
		if (!entry || loaded?.id === entry.id) return;
		let current = true;
		Promise.all([entry.load(), View ?? import('./LearnNoteView.svelte').then((m) => m.default)])
			.then(([value, view]) => {
				if (!current) return;
				View = view;
				loaded = value;
			})
			.catch((error: unknown) => app.reportError(error, { title: 'Learn more did not load' }));
		return () => {
			current = false;
		};
	});
	const shown = $derived(loaded && loaded.id === id ? loaded : null);
</script>

{#if id}
	<PanelFrame
		id="learn-more"
		title="Learn more"
		side="right"
		order={30}
		width={440}
		bind:open={learn.open}
	>
		{#if View && shown}
			<View note={shown} />
		{:else}
			<p class="loading">Loading&hellip;</p>
		{/if}
	</PanelFrame>
{/if}

<style>
	.loading {
		margin: 0;
		padding: var(--space-xl);
		color: var(--text-secondary);
	}
</style>
