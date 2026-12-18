<script lang="ts">
	import { on } from 'svelte/events';
	import { CASE_EXPORT_FORMATS } from '../export-formats.js';
	import { getActionHandler, getAppState, getController } from '../context.svelte.js';
	import type { LocalCase } from '../state.svelte.js';
	import type { PowerIoDiagnostic } from '@tellegen/engine';
	import { getPanelLayout } from '../panels.svelte.js';

	/** The File menu for the active local case: save, export and layout actions
	 * in one place. `bar` is the header's form, where the list drops below the
	 * button; in a panel the list opens in the panel's flow. */
	let { bar = false }: { bar?: boolean } = $props();

	const onAction = getActionHandler();
	const app = getAppState();
	const ctrl = getController();
	const layout = getPanelLayout();

	const EXPORT_FORMATS = CASE_EXPORT_FORMATS;

	let busy = $state(false);
	let fileOpen = $state(false);
	let fileAnchor = $state<HTMLElement | undefined>();
	let exportOpen = $state(false);
	let exportDiagnostics = $state<PowerIoDiagnostic[]>([]);

	async function saveCase(lc: LocalCase) {
		onAction?.('export');
		busy = true;
		exportDiagnostics = [];
		try {
			await ctrl.saveCaseModule(lc);
		} finally {
			busy = false;
		}
	}

	async function saveSolution(lc: LocalCase) {
		onAction?.('export');
		busy = true;
		exportDiagnostics = [];
		try {
			await ctrl.saveSolutionModule(lc);
		} finally {
			busy = false;
		}
	}

	async function exportCase(lc: LocalCase, token: string) {
		onAction?.('export');
		busy = true;
		try {
			exportDiagnostics = await ctrl.exportCaseAs(lc, token);
			exportOpen = false;
		} finally {
			busy = false;
		}
	}

	/** Run a File menu action and close the menu. */
	function pick(action: () => unknown) {
		fileOpen = false;
		exportOpen = false;
		void action();
	}

	async function downloadLayout(lc: LocalCase) {
		onAction?.('export');
		busy = true;
		try {
			await ctrl.downloadGeoLayer(lc);
		} finally {
			busy = false;
		}
	}
	// Consume Escape before the shell's window shortcut clears the
	// selection. The same key backs out of the format list first.
	$effect(() => {
		if (!fileOpen) return;
		return on(
			window,
			'keydown',
			(event) => {
				if (event.key !== 'Escape') return;
				event.preventDefault();
				if (exportOpen) {
					exportOpen = false;
					fileAnchor
						?.querySelector<HTMLButtonElement>('[aria-controls="case-export-formats"]')
						?.focus();
				} else {
					fileOpen = false;
					fileAnchor?.querySelector('button')?.focus();
				}
			},
			{ capture: true }
		);
	});
</script>

<svelte:window
	onpointerdown={(event) => {
		if (fileOpen && !fileAnchor?.contains(event.target as Node)) fileOpen = false;
	}}
/>

{#if app.activeLocal}
	{@const lc = app.activeLocal}
	{@const exportUnavailable =
		lc.summary && lc.studyInputJson ? ctrl.caseExportUnavailableReason(lc) : 'Not available'}
	{@const canSave = !!(lc.summary && lc.studyInputJson)}
	{@const placeLabel =
		lc.displayMode !== 'diagram' && lc.topology && lc.coordsKind !== 'file'
			? lc.coordsKind === 'synthetic_pending'
				? 'Place on map'
				: lc.coordsKind === 'geofile'
					? 'Place manually'
					: 'Move layout'
			: null}
	<span class={['file-menu', { bar }]} bind:this={fileAnchor}>
		<button
			class="reset"
			aria-expanded={fileOpen}
			aria-controls="case-file-menu"
			onclick={() => {
				fileOpen = !fileOpen;
				exportOpen = false;
			}}
		>
			File<svg width="12" height="12" viewBox="0 0 12 12" aria-hidden="true">
				<path d="m3 4.5 3 3 3-3" fill="none" stroke="currentColor" stroke-width="1.5" />
			</svg>
		</button>
		<div class="file-list" id="case-file-menu" role="group" aria-label="File" hidden={!fileOpen}>
			{#if canSave}
				<button
					disabled={busy || !!exportUnavailable}
					title={exportUnavailable ?? undefined}
					onclick={() => pick(() => saveCase(lc))}
				>
					Save case
				</button>
				{#if lc.formulation === 'dcopf' && lc.solution}
					<button
						disabled={busy || !ctrl.canSaveSolution(lc)}
						onclick={() => pick(() => saveSolution(lc))}
					>
						Save solution
					</button>
				{/if}
				<button
					disabled={busy || !!exportUnavailable}
					title={exportUnavailable ?? undefined}
					aria-expanded={exportOpen}
					aria-controls="case-export-formats"
					onclick={() => (exportOpen = !exportOpen)}
				>
					Export as
				</button>
				{#if exportOpen && !exportUnavailable}
					<ul id="case-export-formats" aria-label="Export formats">
						{#each EXPORT_FORMATS as f (f.token)}
							<li>
								<button disabled={busy} onclick={() => pick(() => exportCase(lc, f.token))}>
									{f.label}
								</button>
							</li>
						{/each}
					</ul>
				{/if}
				{#if lc.view || lc.diagram}
					<button disabled={busy} onclick={() => pick(() => downloadLayout(lc))}>
						{lc.displayMode === 'diagram' ? 'Save drawing' : 'Save geography'}
					</button>
				{/if}
				<span class="sep" aria-hidden="true"></span>
			{/if}
			{#if placeLabel}
				<button onclick={() => pick(() => ctrl.moveLocalCase(lc))}>{placeLabel}</button>
			{/if}
			<button onclick={() => pick(() => ctrl.removeLocalCase(lc))}>Remove</button>
		</div>
	</span>
	{#if exportDiagnostics.length > 0}
		<button class={{ link: true, bar }} onclick={() => layout.show('log')}>
			{bar ? 'Export notes' : 'Export notes in Log'} ({exportDiagnostics.length})
		</button>
	{/if}
{/if}

<style>
	/* The File list opens in the panel's flow, so the panel's scrolling never clips it. */
	.file-menu {
		display: contents;
	}

	.file-menu > .reset {
		display: inline-flex;
		align-items: center;
		gap: 4px;
		margin: var(--space-md) var(--space-sm) 0 0;
	}

	.file-list[hidden] {
		display: none;
	}

	/* In the header the list drops below its button. */
	.file-menu.bar {
		display: inline-block;
		position: relative;
	}
	.bar > .reset {
		margin: 0;
	}
	.bar .file-list {
		position: absolute;
		top: calc(100% + 6px);
		left: 0;
		z-index: var(--z-menu);
		width: max-content;
		min-width: 200px;
		margin: 0;
		background: var(--panel);
		border-radius: var(--radius-panel);
		box-shadow: var(--elev-menu);
	}

	.file-list {
		display: grid;
		max-width: 240px;
		margin: var(--space-xs) 0 var(--space-sm);
		padding: 4px;
		background: var(--raised);
		border: 1px solid var(--line);
		border-radius: var(--radius-control);
	}

	.file-list ul {
		margin: 0;
		padding: 0 0 0 12px;
		list-style: none;
	}

	.file-list button {
		display: block;
		width: 100%;
		padding: 6px 8px;
		border: 0;
		border-radius: var(--radius-control);
		background: none;
		color: var(--ink);
		font: inherit;
		font-size: var(--fs-label);
		text-align: left;
		cursor: pointer;
	}

	.file-list button:hover:not(:disabled) {
		background: var(--surface-hover);
	}

	.file-list button:disabled {
		color: var(--text-tertiary);
		cursor: default;
	}

	.file-list .sep {
		margin: 4px 0;
		border-top: 1px solid var(--line);
	}

	.link {
		display: block;
		margin-top: var(--space-sm);
		padding: 0;
		border: 0;
		background: none;
		color: var(--text-accent);
		font: inherit;
		font-size: var(--fs-label);
		cursor: pointer;
	}
	.link.bar {
		display: inline;
		margin: 0 0 0 var(--space-sm);
	}
	.link:hover {
		text-decoration: underline;
	}

	@media (pointer: coarse) {
		.file-list button {
			min-height: 44px;
		}
	}
</style>
