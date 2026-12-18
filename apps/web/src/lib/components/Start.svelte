<script lang="ts">
	import OneLine from './OneLine.svelte';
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

	// Safari leaves a clicked button unfocused. Give the native dialog the
	// right place to return focus on Escape, even after a pointer click.
	function openDialog(button: HTMLButtonElement, open: () => void) {
		button.focus({ preventScroll: true });
		open();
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
			<h2 id="start-title" tabindex="-1">Open a network</h2>
			<p id="file-types">
				Drop a MATPOWER, PSS/E, OpenDSS{app.waterEnabled ? ', EPANET' : ''} or PowerIO case here.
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
			<p id="companions">Select related files together or open a ZIP.</p>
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
				onclick={(event) => openDialog(event.currentTarget, generate)}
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
				<span>Generate<small id="gen-hint">Explore a synthetic power grid</small></span>
				<svg class="arrow" viewBox="0 0 20 20" aria-hidden="true">
					<path d="M2 10H17M10 3L17 10L10 17" />
				</svg>
			</button>
			<button
				onclick={(event) => openDialog(event.currentTarget, examples)}
				disabled={!ready}
				aria-describedby="examples-hint"
				aria-label="Examples"
				aria-haspopup="dialog"
			>
				<svg viewBox="0 0 24 24" aria-hidden="true">
					<path d="M3 5H7V20H3ZM10 5H14V20H10ZM16 5L20 4L23 19L19 20Z" />
				</svg>
				<span>Examples<small id="examples-hint">Browse power and water networks</small></span>
				<svg class="arrow" viewBox="0 0 20 20" aria-hidden="true">
					<path d="M2 10H17M10 3L17 10L10 17" />
				</svg>
			</button>
		</div>

		<OneLine />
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
						{showAll ? 'Show fewer' : 'View all ' + saved.length + ' saved studies'}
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
		padding: 64px calc(var(--right) + 32px) max(64px, calc(var(--bottom) + 12px))
			calc(var(--left) + 32px);
		background: var(--panel);
		container-type: inline-size;
	}
	.workspace {
		display: grid;
		grid-template-columns: minmax(0, 1fr) minmax(0, 1.14fr);
		align-items: center;
		gap: 32px clamp(32px, 6cqi, 72px);
		width: min(100%, 920px);
		margin: auto;
		color: var(--ink);
		font: var(--fs-title)/var(--lh-normal) var(--font-sans);
	}
	h2 {
		font-size: clamp(28px, 3.6cqi, 36px);
		margin: 0 0 12px;
		line-height: var(--lh-tight);
		letter-spacing: -0.035em;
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
	#file-types {
		max-width: 34ch;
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
		margin: 24px 0 14px;
		justify-content: start;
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
		transition:
			color var(--dur-fast),
			border-color var(--dur-fast),
			background var(--dur-fast);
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
		justify-content: start;
		flex-wrap: wrap;
		gap: 4px 12px;
		margin-top: 4px;
	}
	.local {
		display: inline-flex;
		align-items: center;
		gap: 6px;
	}
	.offline {
		color: var(--status-ok);
	}
	.alternatives,
	.saved {
		grid-column: 1/-1;
	}
	.alternatives {
		display: grid;
		grid-template-columns: inherit;
		column-gap: inherit;
	}
	.alternatives button {
		align-self: stretch;
		justify-content: start;
		text-align: left;
		padding: 16px 0;
		gap: 14px;
		border: 0;
		border-top: 1px solid var(--line);
		border-radius: 0;
		background: none;
	}
	.alternatives button:hover,
	.alternatives button:focus-visible {
		border-color: var(--accent);
	}
	.alternatives svg {
		flex: none;
		width: 24px;
		stroke-width: 1.5;
		stroke: var(--accent);
		fill: var(--panel);
	}
	.alternatives .arrow {
		width: 18px;
		margin-left: auto;
		transition: transform var(--dur-fast) var(--ease-out);
	}
	.alternatives button:is(:hover, :focus-visible) .arrow {
		transform: translateX(3px);
	}
	small {
		display: block;
		font-size: var(--fs-body);
		font-weight: 400;
	}
	.saved h3 {
		font-size: inherit;
		margin: 0 0 8px;
	}
	.entry {
		display: grid;
		grid-template-columns: minmax(0, 1fr) auto;
		gap: 6px;
		border-top: 1px solid var(--line);
	}
	.saved button {
		width: 100%;
		text-align: left;
		justify-content: space-between;
		color: var(--text-accent);
		background: none;
		border-color: transparent;
		padding-inline: 4px;
		font-size: var(--fs-body);
	}
	.saved button:hover {
		background: var(--surface-hover);
	}
	.saved span {
		overflow-wrap: anywhere;
	}
	.saved .remove {
		color: var(--text-secondary);
		font-weight: 400;
		padding-inline: 12px;
	}
	.saved .remove:hover {
		color: var(--text-danger);
	}
	.saved [role='alert'] {
		color: var(--text-danger);
	}
	@media (max-width: 960px), (max-height: 499px) {
		.canvas {
			padding: 20px 22px calc(var(--bottom) + 20px);
			scroll-padding-bottom: var(--bottom);
		}
	}
	@container (max-width:790px) {
		.workspace {
			grid-template-columns: minmax(0, 1fr);
			max-width: 530px;
			row-gap: 20px;
		}
		.drop {
			text-align: center;
		}
		.pick,
		.privacy {
			justify-content: center;
		}
		#file-types {
			margin: auto;
		}
		.pick {
			margin: 16px 0 12px;
		}
		.alternatives {
			row-gap: 0;
		}
		.alternatives button {
			padding: 12px 0;
		}
		.entry button:first-child {
			flex-direction: column;
			align-items: start;
			gap: 2px;
		}
	}
	@container (max-width:380px) {
		.workspace {
			font-size: 14px;
		}
		.pick {
			gap: 6px;
		}
		button {
			padding-inline: 10px;
		}
		.alternatives button {
			gap: 10px;
		}
	}
	@media (max-height: 670px) and (max-width: 960px) {
		.canvas {
			padding: 14px 14px calc(var(--bottom) + 14px);
		}
		.workspace {
			row-gap: 12px;
		}
		.pick {
			margin: 10px 0 8px;
		}
		.alternatives button {
			padding: 8px 0;
		}
	}
	@media (max-height: 460px) {
		.canvas {
			padding-block: 10px calc(var(--bottom) + 10px);
		}
		.workspace {
			row-gap: 8px;
			font-size: 14px;
		}
		h2 {
			font-size: 22px;
			margin-bottom: 4px;
		}
		#file-types {
			max-width: none;
		}
		.pick {
			margin-block: 8px;
		}
		.privacy {
			margin-top: 0;
		}
		.alternatives {
			grid-template-columns: 1fr 1fr;
			gap: 20px;
		}
		.alternatives small {
			display: none;
		}
	}
</style>
