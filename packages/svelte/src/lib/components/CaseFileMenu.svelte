<script lang="ts">
	import { CaseFileActions } from '../case-file.svelte.js';
	import { getActionHandler, getAppState, getController } from '../context.svelte.js';
	import { getPanelLayout } from '../panels.svelte.js';

	/** The File list for the active local case in the Network panel, where a
	 * phone or a host without the header's menu bar reaches the case's save,
	 * export and layout actions. The list opens in the panel's flow. */
	const app = getAppState();
	const ctrl = getController();
	const layout = getPanelLayout();
	const file = new CaseFileActions(ctrl, getActionHandler());

	let fileOpen = $state(false);
	let fileAnchor = $state<HTMLElement | undefined>();
	let exportOpen = $state(false);

	/** Run a File action and close the list. */
	function pick(action: () => unknown) {
		fileOpen = false;
		exportOpen = false;
		void action();
	}
</script>

<svelte:window
	onpointerdown={(event) => {
		if (fileOpen && !fileAnchor?.contains(event.target as Node)) fileOpen = false;
	}}
	onkeydown={(event) => {
		if (fileOpen && event.key === 'Escape') {
			event.preventDefault();
			fileOpen = false;
		}
	}}
/>

{#if app.activeLocal}
	{@const lc = app.activeLocal}
	{@const unavailable = file.unavailable(lc)}
	{@const layoutLabel = file.layoutLabel(lc)}
	{@const placeLabel = file.placeLabel(lc)}
	<span class="file-menu" bind:this={fileAnchor}>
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
			{#if file.canSave(lc)}
				<button
					disabled={file.busy || !!unavailable}
					title={unavailable ?? undefined}
					onclick={() => pick(() => file.saveCase(lc))}
				>
					Save case
				</button>
				{#if file.hasSolution(lc)}
					<button disabled={file.busy} onclick={() => pick(() => file.saveSolution(lc))}>
						Save solution
					</button>
				{/if}
				<button
					disabled={file.busy || !!unavailable}
					title={unavailable ?? undefined}
					aria-expanded={exportOpen}
					aria-controls="case-export-formats"
					onclick={() => (exportOpen = !exportOpen)}
				>
					Export as
				</button>
				{#if exportOpen && !unavailable}
					<ul id="case-export-formats" aria-label="Export formats">
						{#each file.formats as f (f.token)}
							<li>
								<button
									disabled={file.busy}
									onclick={() => pick(() => file.exportCase(lc, f.token))}
								>
									{f.label}
								</button>
							</li>
						{/each}
					</ul>
				{/if}
				{#if layoutLabel}
					<button disabled={file.busy} onclick={() => pick(() => file.downloadLayout(lc))}>
						{layoutLabel}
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
	{@const notes = file.diagnostics(lc)}
	{#if notes.length > 0}
		<button class="link" onclick={() => layout.show('log')}>
			Export notes in Log ({notes.length})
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
	.link:hover {
		text-decoration: underline;
	}

	@media (pointer: coarse) {
		.file-list button {
			min-height: 44px;
		}
	}
</style>
