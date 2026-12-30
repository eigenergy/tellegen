<script lang="ts">
	import { on } from 'svelte/events';
	import { getCaseFileActions } from '../context.svelte.js';
	import { getPanelLayout } from '../panels.svelte.js';

	/** The File list for the active local case in the Network panel, where a
	 * phone or a host without the header's menu bar reaches the case's save,
	 * export and layout actions. The list opens in the panel's flow. */
	let { bar = false }: { bar?: boolean } = $props();
	const layout = getPanelLayout();
	const file = getCaseFileActions();

	let fileOpen = $state(false);
	let fileAnchor = $state<HTMLElement | undefined>();
	let exportOpen = $state(false);

	/** Run a File action and close the list. */
	function pick(action: () => unknown) {
		fileOpen = false;
		exportOpen = false;
		void action();
	}
	// Consume Escape before the shell's window shortcut clears the
	// selection. The same key backs out of the format list first.
	$effect(() => {
		if (!fileOpen || !file.active || !file.enabled) return;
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

{#if file.enabled && file.active}
	{@const lc = file.active}
	{@const unavailable = file.unavailable(lc)}
	{@const layoutLabel = file.layoutLabel(lc)}
	{@const placeLabel = file.placeLabel(lc)}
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
		<div
			class="file-list glass"
			id="case-file-menu"
			role="group"
			aria-label="File"
			hidden={!fileOpen}
		>
			{#if file.canSave(lc)}
				<button
					disabled={!!unavailable}
					title={unavailable ?? undefined}
					onclick={() => pick(() => file.saveCase(lc))}
				>
					Save case
				</button>
				{#if file.offersSolution(lc)}
					{@const solutionUnavailable = file.solutionUnavailable(lc)}
					<button
						disabled={!!solutionUnavailable}
						title={solutionUnavailable ?? undefined}
						onclick={() => pick(() => file.saveSolution(lc))}
					>
						Save solution
					</button>
				{/if}
				<button
					disabled={!!unavailable}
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
				<button disabled={file.busy} onclick={() => pick(() => file.move(lc))}>{placeLabel}</button>
			{/if}
			<button disabled={file.busy} onclick={() => pick(() => file.remove(lc))}>Remove</button>
		</div>
	</span>
	{@const notes = file.diagnostics(lc)}
	{#if notes.length > 0}
		<button class={{ link: true, bar }} onclick={() => layout.show('log')}>
			{bar ? 'Export notes' : 'Export notes in Log'} ({notes.length})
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
		box-shadow: var(--elev-1);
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
