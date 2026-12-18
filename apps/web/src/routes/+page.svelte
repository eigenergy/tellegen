<script lang="ts">
	import { onMount, tick } from 'svelte';
	import type { TellegenToolActivityEvent } from '@tellegen/webmcp';
	import AgentStatus from '#lib/webmcp/AgentStatus.svelte';
	import TellegenWebMcp from '#lib/webmcp/TellegenWebMcp.svelte';
	import { replaceState } from '$app/navigation';
	import { page } from '$app/state';
	import { LearnMore, TellegenShell, Tour, getController, getPanelLayout } from '@tellegen/svelte';
	import SeoHead from '#lib/components/SeoHead.svelte';
	import ContingencyPanel from '#lib/contingency/ContingencyPanel.svelte';
	import StudyWorkspace from '#lib/studies/StudyWorkspace.svelte';
	import { WORKSPACE_TOUR } from '#lib/tours.js';

	import { StudyWorkspace as Workspace } from '#lib/studies/workspace.svelte.js';
	import Start from '#lib/components/Start.svelte';
	import { generatedGrid } from '#lib/generated-grid.js';
	import CaseDialog from '#lib/components/CaseDialog.svelte';

	const ctrl = getController();
	const panels = getPanelLayout();
	const generated = generatedGrid();
	const grid = $derived(generated.visible());
	const workspace = new Workspace(ctrl);
	let activities = $state.raw<TellegenToolActivityEvent[]>([]);
	let studies = $state<StudyWorkspace>();
	const suggestion = $derived(generated.suggestion());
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
		else if (params.has('example') && !params.has('study') && !params.has('case'))
			void dialog.waterLink(params.get('example')!);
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
		openSaved={(id) => studies!.openSaved(id)}
		generate={() => dialog.generate()}
		examples={() => dialog.examples()}
	/>
{/snippet}

{#snippet caseNote()}
	{#if suggestion}
		{@const example = suggestion}
		{@const prepare = studies?.siteSuggestion(example.sites, example.delta)}
		{#if prepare}
			<button
				class="example"
				type="button"
				onclick={async () => {
					prepare();
					await tick();
					requestAnimationFrame(() => generated.fit());
				}}
			>
				<strong>Compare two sites</strong>
				<span>+{example.delta} MW in {example.sites.join(' or ')}</span>
				<svg width="14" height="14" viewBox="0 0 14 14" aria-hidden="true">
					<path d="M2 7h10m-5-5 5 5-5 5" stroke="currentColor" fill="none" stroke-width="1.4" />
				</svg>
			</button>
		{/if}
	{/if}
{/snippet}
{#snippet headerStatus()}<AgentStatus {activities} />{/snippet}
<TellegenShell
	{headerStatus}
	networkPanel={{ caseNote }}
	flowDirections
	onhome={home}
	start={defaultMap ? undefined : start}
/>
{#if grid}
	<button
		class={['fit', { compact: panels.compact }]}
		type="button"
		aria-label="Fit grid"
		style:top={panels.compact ? panels.top + 'px' : undefined}
		style:right={panels.compact ? '12px' : undefined}
		onclick={generated.fit}
		title="Fit the synthetic grid to the visible map"
	>
		<svg
			width="14"
			height="14"
			viewBox="0 0 14 14"
			aria-hidden="true"
			stroke="currentColor"
			fill="none"
			stroke-width="1.4"
		>
			<path d="M1 5V1h4m4 0h4v4m0 4v4H9m-4 0H1V9" />
		</svg>
		{#if panels.compact}Fit grid{/if}
	</button>
	<p class="sr-only" role="status">
		Geographic map of the synthetic grid. The single-line diagram also offers a schematic layout.
	</p>
{/if}
<TellegenWebMcp {workspace} bind:activities />
<StudyWorkspace {workspace} bind:this={studies} />
<CaseDialog bind:this={dialog} openGenerated={generated.open} />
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

<style>
	.example {
		display: grid;
		grid-template-columns: 1fr auto;
		width: 100%;
		margin: var(--space-sm) 0;
		padding: var(--space-sm) 0;
		background: none;
		color: var(--accent);
		border: 0;
		border-block: 1px solid var(--line);
		text-align: left;
		cursor: pointer;
	}
	.example strong {
		font-size: var(--fs-body);
		font-weight: 600;
	}
	.example span {
		grid-column: 1;
		font-size: var(--fs-label);
		color: var(--text-secondary);
	}
	.example svg {
		grid-column: 2;
		grid-row: 1/3;
		align-self: center;
		margin-right: var(--space-xs);
	}
	.example:hover strong {
		text-decoration: underline;
		text-underline-offset: 2px;
	}
	.fit {
		position: fixed;
		z-index: calc(var(--z-chrome) - 1);
		display: inline-flex;
		align-items: center;
		gap: var(--space-xs);
		padding: 6px 10px;
		border: 1px solid var(--line);
		background: var(--paper);
		color: var(--ink);
		border-radius: var(--radius-sm);
		cursor: pointer;
		font-size: var(--fs-label);
		font-weight: 500;
	}
	.fit:not(.compact) {
		right: 20px;
		bottom: calc(max(12px, var(--tellegen-timeline-clear, 0px)) + 37px);
		width: 31px;
		height: 31px;
		justify-content: center;
		padding: 0;
		background: var(--panel);
		border-radius: var(--radius-control);
	}
	.fit:hover {
		color: var(--accent);
		border-color: var(--accent);
	}
	@media (hover: none), (pointer: coarse) {
		.fit {
			min-height: 44px;
		}
		.fit:not(.compact) {
			width: 46px;
			height: 46px;
			bottom: calc(max(12px, var(--tellegen-timeline-clear, 0px)) + 52px);
		}
	}
</style>
