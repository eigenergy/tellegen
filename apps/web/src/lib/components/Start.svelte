<script lang="ts">
	import { localSolverReady } from '../offline.js';
	import { onMount } from 'svelte';
	import { errorText, getAppState, getPanelLayout } from '@tellegen/svelte';
	import type { StudyWorkspace } from '../studies/workspace.svelte.js';

	let {
		chooseFiles,
		chooseFolder,
		generate,
		examples,
		workspace,
		openSaved
	}: {
		chooseFiles: () => void;
		chooseFolder: () => void;
		generate: () => void;
		examples: () => void;
		workspace: StudyWorkspace;
		openSaved: (id?: string) => void;
	} = $props();

	const app = getAppState();
	const panels = getPanelLayout();
	const inset = (side: 'left' | 'right') =>
		panels.compact || app.zen ? 0 : panels.dockWidth(side);
	const saved = $derived([
		...workspace.saved.map(({ id, title }) => ({
			id,
			title,
			key: 'study:' + id,
			kind: 'Transmission'
		})),
		...workspace.mcSaved.map(({ id, title }) => ({
			id,
			title,
			key: 'mc:' + id,
			kind: 'Distribution'
		})),
		...workspace.savedComparisons.map(({ id, title }) => ({
			id,
			title,
			key: 'cmp:' + id,
			kind: 'Comparison'
		}))
	]);
	let showAll = $state(false);
	let deleteError = $state('');
	async function remove(study: (typeof saved)[number]) {
		if (workspace.busy || !window.confirm('Delete “' + study.title + '” from this browser?'))
			return;
		deleteError = '';
		try {
			if (study.kind === 'Comparison') await workspace.manageComparison(study.id);
			else await workspace.deleteSaved(study.id, study.kind === 'Distribution');
		} catch (error) {
			deleteError = errorText(error);
		}
	}

	let ready = $state(false);
	let folders = $state(false);
	let offline = $state(false);
	onMount(() => {
		folders = 'webkitdirectory' in document.createElement('input');
		ready = true;
		void localSolverReady().then((cached) => (offline = cached));
	});
</script>

<div
	class="canvas"
	style:--left="{inset('left')}px"
	style:--right="{inset('right')}px"
	style:--top="{app.headerInset}px"
	style:--bottom="{app.sheetInset}px"
>
	<div class="workspace">
		<section class="drop" aria-labelledby="start-title">
			<svg
				width="130"
				height="52"
				viewBox="0 0 130 52"
				stroke="currentColor"
				stroke-width="1.6"
				fill="none"
				aria-hidden="true"
			>
				<circle cx="15" cy="26" r="11" />
				<path d="M8 26q3.5-8 7 0t7 0M26 26H39M39 13H91M39 39H91M91 26H115V40" />
				<path d="M39 6V46M91 6V46" stroke-width="3.5" />
				<g fill="var(--accent)" stroke="var(--accent)">
					<circle cx="65" cy="13" r="3" />
					<circle cx="65" cy="39" r="3" />
					<path d="M109 39H121L115 48Z" />
				</g>
			</svg>
			<h2 id="start-title" tabindex="-1">Drop your case here</h2>
			<p id="file-types">
				Open MATPOWER, PSS/E, OpenDSS{app.waterEnabled ? ', EPANET' : ''} or PowerIO files in your browser.
			</p>
			<div class="pick">
				<button
					class="primary"
					onclick={chooseFiles}
					disabled={!ready || app.parsingFile}
					aria-describedby="file-types companions"
				>
					<svg
						width="18"
						height="18"
						viewBox="0 0 20 20"
						stroke="currentColor"
						stroke-width="1.5"
						fill="none"
						aria-hidden="true"
					>
						<path d="M2 16V4H8L10 6H17V9M2 16L5 9H19L16 16Z" />
					</svg>
					Choose files
				</button>
				{#if folders}
					<button onclick={chooseFolder} disabled={app.parsingFile}>Choose folder</button>
				{/if}
			</div>
			<p id="companions">
				Select companion files together. Use a {folders ? 'folder or ' : ''}ZIP to keep paths
				intact.
			</p>
			<div class="privacy" role="status">
				{#if app.parsingFile}
					Opening files…
				{:else}
					<span class="local">
						<svg
							width="14"
							height="14"
							viewBox="0 0 16 16"
							fill="none"
							stroke="currentColor"
							stroke-width="1.4"
							aria-hidden="true"
						>
							<rect x="3" y="7" width="10" height="7" rx="1" />
							<path d="M5 7V5a3 3 0 0 1 6 0V7" />
						</svg>
						Files stay on this device
					</span>
					{#if offline}<span class="offline">Local solver ready offline</span>{/if}
				{/if}
			</div>
		</section>

		<div class="alternatives">
			<button
				onclick={generate}
				disabled={!ready}
				aria-describedby="gen-hint"
				aria-label="Generate"
				aria-haspopup="dialog"
			>
				<svg viewBox="0 0 24 24" aria-hidden="true">
					<path d="M4 17L10 5L20 12L4 17L14 20L20 12" />
					<circle cx="4" cy="17" r="2.5" /><circle cx="10" cy="5" r="2.5" />
					<circle cx="20" cy="12" r="2.5" /><circle cx="14" cy="20" r="2" />
				</svg>
				<span>Generate<small id="gen-hint">Build a synthetic grid</small></span>
			</button>
			<button
				onclick={examples}
				disabled={!ready}
				aria-describedby="examples-hint"
				aria-label="Examples"
				aria-haspopup="dialog"
			>
				<svg viewBox="0 0 24 24" aria-hidden="true">
					<path d="M3 5H7V20H3ZM10 5H14V20H10ZM16 5L20 4L23 19L19 20Z" />
				</svg>
				<span>Examples<small id="examples-hint">Power and water networks</small></span>
			</button>
		</div>

		{#if saved.length}
			<section aria-labelledby="saved-title" class="saved">
				<h3 id="saved-title">Saved in this browser</h3>
				{#each showAll ? saved : saved.slice(0, 3) as study (study.key)}
					<div class="entry">
						<button disabled={workspace.busy} onclick={() => openSaved(study.key)}>
							<span>{study.title}</span> <small>{study.kind}</small>
						</button>
						<button
							class="remove"
							disabled={workspace.busy}
							aria-label={'Delete ' + study.kind.toLowerCase() + ' “' + study.title + '”'}
							onclick={() => remove(study)}
						>
							Delete
						</button>
					</div>
				{/each}
				{#if saved.length > 3}
					<button aria-expanded={showAll} onclick={() => (showAll = !showAll)}>
						{showAll ? 'Show fewer' : 'View all ' + saved.length + ' saved analyses'}
					</button>
				{/if}
				{#if deleteError}<p role="alert">{deleteError}</p>{/if}
			</section>
		{/if}
	</div>
</div>

<style>
	.canvas {
		position: absolute;
		inset: var(--top) 0 0;
		display: flex;
		flex-direction: column;
		overflow: auto;
		padding: 64px calc(var(--right) + 24px) max(64px, calc(var(--bottom) + 12px))
			calc(var(--left) + 24px);
		background: radial-gradient(circle, rgb(var(--ink-rgb) / 0.09) 0.8px, transparent 1px) center /
			20px 20px var(--panel);
		container-type: inline-size;
	}
	.workspace {
		width: min(100%, 600px);
		margin: auto;
		text-align: center;
		color: var(--ink);
		font: 14px/1.5 var(--font-sans);
	}
	.drop {
		padding: 40px 20px 26px;
		border: 1.5px dashed var(--border-strong);
		background: var(--raised);
		border-radius: var(--radius-panel);
	}
	h2 {
		font-size: var(--fs-display-lg);
		margin: 14px 0 6px;
		letter-spacing: -0.02em;
	}
	h2,
	h3,
	button {
		font-weight: 600;
	}
	p,
	.privacy,
	small {
		margin: 0;
		color: var(--text-secondary);
	}
	.pick,
	button,
	.privacy,
	.alternatives {
		display: flex;
		align-items: center;
		justify-content: center;
		gap: 10px;
	}
	.pick {
		margin: 24px 0 16px;
		flex-wrap: wrap;
	}
	button {
		background: var(--raised);
		border: 1px solid var(--line);
		border-radius: var(--radius-control);
		min-height: 44px;
		color: inherit;
		font-family: inherit;
		font-size: inherit;
		padding: 8px 18px;
		cursor: pointer;
	}
	button:hover {
		color: var(--text-accent);
		border-color: var(--accent);
	}
	.primary {
		border-color: var(--accent-fill);
		background: var(--accent-fill);
		color: var(--on-accent);
	}
	.primary:hover {
		background: color-mix(in srgb, var(--accent-fill), black 15%);
		color: var(--on-accent);
	}
	button:disabled {
		opacity: 0.65;
		cursor: wait;
	}
	.privacy,
	#companions {
		font-size: var(--fs-body);
	}
	.privacy {
		gap: 6px;
		margin-top: 6px;
	}
	.local {
		display: inline-flex;
		align-items: center;
		gap: 6px;
	}
	.offline::before {
		content: '·';
		margin-right: 6px;
	}
	@container (max-width: 360px) {
		.privacy {
			flex-direction: column;
			gap: 0;
		}
		.offline::before {
			display: none;
		}
	}
	.alternatives {
		margin: 12px 0;
	}
	.alternatives button {
		flex: 1;
		align-self: stretch;
		justify-content: start;
		text-align: left;
		padding: 14px 20px;
		gap: 14px;
	}
	.alternatives svg {
		width: 24px;
		stroke-width: 1.5;
		stroke: var(--accent);
		fill: var(--raised);
	}
	small {
		display: block;
		font-size: var(--fs-body);
		font-weight: 400;
	}
	.saved {
		text-align: left;
		margin: 20px 0 8px;
	}
	h3 {
		font-size: inherit;
		margin: 0 0 8px;
	}
	.entry {
		display: grid;
		grid-template-columns: minmax(0, 1fr) auto;
		gap: 6px;
	}
	.saved button {
		margin-top: 4px;
		width: 100%;
		text-align: left;
		justify-content: space-between;
		color: var(--text-accent);
	}
	.saved span {
		overflow-wrap: anywhere;
	}
	.saved .remove {
		color: var(--ink-dim);
		background: transparent;
		font-weight: 400;
	}
	.saved .remove:hover {
		color: var(--ink);
	}
	@container (max-width: 420px) {
		.entry button:first-child {
			flex-direction: column;
			align-items: start;
			gap: 2px;
		}
	}

	@media (max-width: 960px), (max-height: 499px) {
		.canvas {
			bottom: var(--bottom);
			padding: 20px 14px;
		}
	}
	@container (max-width: 490px) {
		.drop {
			padding: clamp(12px, 5vh, 30px) 14px 18px;
		}
		.pick {
			gap: 6px;
		}
		button {
			padding-inline: 12px;
		}
		.alternatives {
			flex-direction: column;
			gap: 6px;
		}
		.alternatives button {
			padding: 10px 16px;
		}
	}
	@media (max-width: 490px) and (max-height: 670px) {
		.drop > svg {
			width: 86px;
			height: 34px;
		}
		h2 {
			margin-top: 6px;
			font-size: 22px;
		}
		.pick {
			margin-block: 14px 10px;
		}
		.canvas {
			padding-block-start: 10px;
		}
		.alternatives small {
			display: none;
		}
		.alternatives {
			flex-direction: row;
		}
	}
	@media (max-height: 460px) {
		.canvas {
			padding-block: 6px;
		}
		.drop {
			padding: 8px 10px;
		}
		.drop > svg {
			display: none;
		}
		h2 {
			margin: 0;
			font-size: 20px;
		}
		.pick {
			margin-block: 8px;
		}
	}
</style>
