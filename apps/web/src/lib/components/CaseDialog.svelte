<script lang="ts">
	import { localSolverReady } from '../offline.js';
	import { prioritizeCase } from '../public-cache.js';
	import GridPreview from './GridPreview.svelte';
	import { gridPreset } from '../demos/grid.js';
	import { onDestroy, tick } from 'svelte';
	import type { CaseSummary } from '@tellegen/engine';
	import { generateGrid, type Generated } from '../generated-grid.js';
	import {
		downloadText,
		errorText,
		getCommandRegistry,
		getController,
		type WaterExample
	} from '@tellegen/svelte';

	let {
		openGenerated
	}: { openGenerated: (grid: Generated, signal: AbortSignal) => Promise<void> } = $props();

	const ctrl = getController();
	const commands = getCommandRegistry();
	let dialog: HTMLDialogElement;
	let close: HTMLButtonElement;
	let requested = $state<string | null>();
	let retry = $state(false);
	let visible = $state(false);
	let mode = $state<'examples' | 'generate'>('examples');
	let error = $state('');
	let busy = $state(false);
	let seed = $state(gridPreset.request.seed);
	let grid = $state.raw<Generated>();
	let opening = $state(false);
	let request: AbortController | undefined;
	const generatedSeed = $derived(grid?.report.provenance.seed);
	const current = $derived(!busy && grid && generatedSeed === seed ? grid : null);
	let choices = $state.raw<CaseSummary[]>();
	const groups = $derived([
		{ title: 'Transmission', cases: choices?.filter((c) => c.model !== 'multiconductor') },
		{ title: 'Distribution', cases: choices?.filter((c) => c.model === 'multiconductor') }
	]);
	const water = $derived(ctrl.app.waterEnabled ? ctrl.waterExamples : []);
	const dynamics = $derived(
		visible && mode === 'examples' && ctrl.app.dynamicsEnabled
			? commands.all().find((c) => c.id === 'dynamics:demo')
			: undefined
	);

	// Each menu entry is also a command, available after leaving the start screen.
	for (const command of [
		{ id: 'generate', title: 'Generate a synthetic grid…', run: generate },
		{
			id: 'examples',
			title: 'Browse examples…',
			keywords: ['CATS', 'ACTIVSg'],
			run: () => examples()
		}
	])
		onDestroy(commands.register({ ...command, menu: 'file', group: 'Cases' }));
	onDestroy(() => request?.abort());

	function finish(controller: AbortController) {
		if (request === controller) {
			busy = false;
			request = undefined;
		}
	}

	async function show(next: typeof mode) {
		error = '';
		mode = next;
		await tick();
		if (!dialog.open) dialog.showModal();
		visible = true;
	}

	// A direct link can arrive before the provider restores Experimental
	// features. Never load another case behind a local import or saved study.
	export async function waterLink(id: string) {
		const example = ctrl.waterExamples.find((c) => c.id === id);
		if (!example) return;
		await tick();
		const app = ctrl.app;
		if (!app.waterEnabled) {
			app.log.notify({
				stage: 'Open',
				severity: 'note',
				message: app.waterConfigured
					? 'To open ' +
						example.label +
						', enable Experimental features in Settings and choose Examples.'
					: 'This build needs the water engine to open ' + example.label + '.'
			});
			return;
		}
		await openWater(example, true);
	}

	async function openWater(example: WaterExample, linked = false) {
		const controller = new AbortController();
		request = controller;
		const app = ctrl.app;
		if (!linked) {
			close.focus();
			busy = true;
			requested = example.id;
			error = '';
			retry = false;
		}
		try {
			// Give the service worker the first request for the network and
			// its solver, so both are available when this link reopens offline.
			await localSolverReady();
			if (
				controller.signal.aborted ||
				!app.waterEnabled ||
				(linked &&
					(dialog.open ||
						app.parsingFile ||
						app.activeCaseId ||
						app.activeLocalId ||
						app.activeMultiId ||
						app.activeWaterId ||
						app.studyView))
			)
				return;
			const loaded = await ctrl.water.openExample(example, controller.signal);
			if (linked || controller.signal.aborted) return;
			if (loaded) dialog.close();
			else error = 'Could not open ' + example.label + '. Try again or choose another network.';
		} finally {
			finish(controller);
		}
	}

	export async function examples(id?: string | null) {
		request?.abort();
		const controller = new AbortController();
		request = controller;
		requested = id;
		retry = false;
		busy = true;
		error = '';
		if (!dialog?.open) await show('examples');
		else {
			close.focus();
			dialog.scrollTop = 0;
		}
		try {
			const cases = choices ?? (ctrl.loadDefaultCases && ctrl.api ? await ctrl.api.getCases() : []);
			if (controller.signal.aborted || !dialog?.open || mode !== 'examples') return;
			choices = cases;
			if (id) {
				const choice = cases.find((c) => c.id === id);
				if (!choice || choice.unavailable_reason) {
					error = choice?.unavailable_reason || 'This example is unavailable.';
					return;
				}
				await prioritizeCase(ctrl.openExample(choice, cases, controller.signal), controller.signal);
				if (!controller.signal.aborted) dialog.close();
			}
		} catch {
			if (!controller.signal.aborted) {
				retry = true;
				error = choices
					? 'Could not open this example. Try again or choose another.'
					: 'Could not load examples. You can still open local files.';
			}
		} finally {
			finish(controller);
		}
	}

	export async function generate() {
		request?.abort();
		busy = false;
		seed = generatedSeed ?? gridPreset.request.seed;
		await show('generate');
		close.focus();
		dialog.scrollTop = 0;
		if (!grid) await build();
	}

	async function build() {
		const controller = new AbortController();
		request = controller;
		busy = true;
		error = '';
		try {
			const result = await generateGrid(seed, !grid, controller.signal);
			if (!controller.signal.aborted) grid = result;
		} catch (cause) {
			if (!controller.signal.aborted) error = errorText(cause);
		} finally {
			finish(controller);
		}
	}

	async function openGrid() {
		if (!current || opening) return;
		const controller = new AbortController();
		request = controller;
		opening = true;
		try {
			await openGenerated(current, controller.signal);
			if (!controller.signal.aborted) dialog.close();
		} catch (cause) {
			if (!controller.signal.aborted) error = errorText(cause);
		} finally {
			opening = false;
			finish(controller);
		}
	}
</script>

<dialog
	bind:this={dialog}
	class={{ generator: mode === 'generate' }}
	aria-labelledby="dialog-title"
	aria-modal={visible || undefined}
	onclose={() => {
		if (dialog?.open) return;
		visible = false;
		request?.abort();
		if (document.activeElement === document.body)
			document.querySelector<HTMLElement>('header .case-button')?.focus();
	}}
	onkeydown={(event) => event.stopPropagation()}
>
	<div class="heading">
		<h2 id="dialog-title">{mode === 'examples' ? 'Examples' : 'Generate a synthetic grid'}</h2>
		<button bind:this={close} onclick={() => dialog.close()}>Close</button>
	</div>
	{#if mode === 'examples'}
		{#if error}<p role="alert">{error}</p>{/if}
		{#if retry}<button onclick={() => examples(requested)}>Retry</button>{/if}
		{#if busy}
			<p role="status">{requested ? 'Opening example…' : 'Loading examples…'}</p>
		{:else}
			{#if choices?.length}
				<p>ACTIVSg, Texas7k and CATS are synthetic test grids.</p>
				{#each groups as group (group.title)}
					{#if group.cases?.length}
						<h3>{group.title}</h3>
						{#each group.cases as choice (choice.id)}
							<button
								class="choice"
								disabled={!!choice.unavailable_reason}
								onclick={() => examples(choice.id)}
							>
								<span>{choice.name}</span>
								<small>
									{choice.unavailable_reason ?? choice.n_bus.toLocaleString() + ' buses'}
								</small>
							</button>
						{/each}
					{/if}
				{/each}
			{:else}
				{#if !error}<p role="status">No hosted examples are available.</p>{/if}
				<button class="choice" onclick={generate}>
					<span>Generate a synthetic grid</span>
					<small>{gridPreset.request.region.label}</small>
				</button>
			{/if}
			{#if water.length || dynamics}
				<h3>Experimental</h3>
				{#each water as network (network.id)}
					<button
						class="choice"
						disabled={!!ctrl.water.loadingExample}
						onclick={() => openWater(network)}
					>
						<span>{network.label}</span>
						<small>{network.region}</small>
					</button>
				{/each}
				{#if dynamics}
					{@const command = dynamics}
					<button
						class="choice"
						disabled={ctrl.dynamics.openingDemo}
						onclick={() => {
							dialog.close();
							commands.run(command);
						}}
					>
						<span>WECC 240</span>
						<small>RMS dynamics</small>
					</button>
				{/if}
			{/if}
		{/if}
		<a
			href="/water-visible/"
			data-sveltekit-reload
			target={ctrl.app.localCases.length ||
			ctrl.app.multiCases.length ||
			ctrl.app.cases.length ||
			ctrl.app.waterCases.length ||
			ctrl.app.studyView
				? '_blank'
				: undefined}
			rel="noopener"
		>
			Power and water examples →
		</a>
	{:else}
		<p>
			{gridPreset.description} Use the same seed to reproduce it.
		</p>
		<form
			onsubmit={(event) => {
				event.preventDefault();
				if (busy || opening) return;
				if (generatedSeed === seed) seed = (seed + 1) % 4294967296;
				void build();
			}}
		>
			<label>
				Seed <input
					type="number"
					inputmode="numeric"
					min="0"
					max="4294967295"
					required
					bind:value={seed}
					readonly={busy || opening}
				/>
			</label>
			<button
				aria-disabled={busy || opening}
				onclick={(event) => {
					// Keep focus in the seed field on an implicit submit with Enter.
					if (event.detail) event.currentTarget.focus({ preventScroll: true });
				}}
			>
				Regenerate
			</button>
		</form>
		<div role="status">
			{#if busy}
				Preparing preview…
			{:else if opening}
				Opening the grid…
			{:else if current}
				Seed {generatedSeed}, {current.ingest.n_bus} buses, {current.ingest.n_branch} lines, {Math.round(
					current.ingest.load_mw
				)} MW
			{:else if !error}
				Regenerate to preview this seed.
			{/if}
		</div>
		{#if current}
			{@const view = current.ingest.view}
			{#if visible && view}
				<div class="map-preview">
					<GridPreview {view} label={gridPreset.request.region.label} />
				</div>
			{/if}
			{#if current.report.warnings.length}
				<details>
					<summary>Generation notes ({current.report.warnings.length})</summary>
					{#each current.report.warnings as warning (warning)}<p>{warning.message}</p>{/each}
				</details>
			{/if}
			<div class="actions">
				<button class="primary" disabled={opening} onclick={openGrid}>Open grid</button>
				<button
					aria-describedby="pio-help"
					onclick={() =>
						current &&
						downloadText(
							current.moduleJson,
							'synthetic-' + generatedSeed + '.pio.json',
							'application/json'
						)}
				>
					Export .pio.json
				</button>
			</div>
			<details class="export-help">
				<summary>About .pio.json</summary>
				<p id="pio-help">
					PowerIO’s JSON network interchange format stores the grid, equipment and coordinates.
					Reopen the file in Tellegen or read it with PowerIO for your own analysis.
					<a href="https://eigenergy.github.io/powerio/guide/" target="_blank" rel="noreferrer">
						PowerIO documentation
					</a>
				</p>
			</details>
		{/if}
		{#if error}<p role="alert">{error}</p>{/if}
	{/if}
</dialog>

<style>
	dialog {
		color: var(--ink);
		font: 14px/1.5 var(--font-sans);
		width: min(480px, 94vw);
		max-height: 92dvh;
		background: var(--panel);
		padding: clamp(16px, 4vw, 24px);
		border: 1px solid var(--line);
		box-shadow: var(--elev-menu);
		border-radius: var(--radius-panel);
	}
	dialog.generator {
		width: min(532px, 94vw);
	}
	dialog::backdrop {
		background: rgb(var(--ink-rgb) / 0.24);
	}
	.heading,
	.actions,
	.choice,
	form,
	label {
		display: flex;
		align-items: center;
		gap: 10px;
	}
	.heading,
	.choice {
		justify-content: space-between;
	}
	h2 {
		font-size: var(--fs-display);
		margin: 0;
	}
	p,
	small {
		color: var(--text-secondary);
		overflow-wrap: anywhere;
	}
	[role='alert'] {
		color: var(--text-danger);
	}
	button,
	input {
		border-radius: var(--radius-control);
		background: var(--raised);
		color: inherit;
		border: 1px solid var(--line);
		min-height: 44px;
		padding: 8px 14px;
		font: inherit;
	}
	button {
		cursor: pointer;
		font-weight: 500;
	}
	button:hover {
		border-color: var(--accent);
	}
	button:disabled,
	button[aria-disabled='true'] {
		color: var(--text-secondary);
		cursor: default;
	}
	.primary {
		background: var(--accent-fill);
		color: var(--on-accent);
	}
	h3 {
		font-size: var(--fs-label);
		margin: 16px 0 4px;
		color: var(--text-secondary);
	}
	.choice {
		width: 100%;
		text-align: left;
		overflow-wrap: anywhere;
		padding: 7px 8px;
		background: none;
		border: 0;
		border-radius: 0;
		border-top: 1px solid var(--line);
	}
	.choice small {
		font-size: var(--fs-label);
		font-variant-numeric: tabular-nums;
	}
	.choice:enabled:hover,
	.choice:focus-visible {
		background: var(--accent-soft);
		color: var(--text-accent);
	}
	a {
		color: var(--text-accent);
		display: inline-block;
		padding-top: 20px;
		min-height: 44px;
	}
	form,
	.actions {
		flex-wrap: wrap;
		margin: 14px 0;
	}
	label {
		flex: 1;
	}
	input {
		width: 100%;
		min-width: 112px;
		font-size: 16px;
	}
	.export-help summary {
		cursor: pointer;
		color: var(--text-accent);
		width: fit-content;
		padding-block: 5px;
	}
	.export-help a {
		display: inline;
		min-height: 0;
		padding: 0;
	}
	.export-help p {
		margin: 4px 0 0;
	}
	@media (max-width: 440px) {
		.choice,
		small {
			display: block;
		}
	}
	@media (max-height: 670px) {
		dialog {
			padding: 10px;
		}
		p,
		form,
		.actions {
			margin-block: 8px;
		}
		input {
			min-width: 82px;
		}
		button {
			padding-inline: 10px;
		}
	}
	@media (min-width: 830px), (min-width: 560px) and (max-height: 540px) {
		dialog.generator[open] {
			width: min(846px, 94vw);
			display: grid;
			grid-template-columns: minmax(270px, 1fr) minmax(0, 1.45fr);
			column-gap: 24px;
		}
		.generator > * {
			grid-column: 1;
		}
		.generator > .heading {
			grid-column: 1/-1;
		}
		.generator > .map-preview {
			grid-column: 2;
			grid-row: 2 / span 7;
			align-self: center;
		}
		.generator [role='status'] {
			font-size: 13px;
		}
		.generator > p,
		.generator form,
		.generator .actions {
			margin-block: 4px;
		}
	}
	@media (min-width: 830px) and (min-height: 541px) {
		.generator > .heading {
			margin-bottom: 12px;
		}
		.generator form {
			margin-block: 14px;
		}
		.generator .actions {
			margin-top: 18px;
		}
		.generator .actions button {
			padding-inline: 12px;
		}
		.generator input {
			min-width: 88px;
		}
	}
</style>
