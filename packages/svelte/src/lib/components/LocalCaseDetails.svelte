<script lang="ts">
	import type { Snippet } from 'svelte';
	import { getAppState, getController } from '../context.svelte.js';
	import { fmt } from '../format.js';
	import type { LocalCase } from '../state.svelte.js';
	import { getPanelLayout } from '../panels.svelte.js';
	import CaseFileMenu from './CaseFileMenu.svelte';
	import OutcomeVerdict from './OutcomeVerdict.svelte';

	/** Optional host content rendered under the case stats; `lead` goes right after
	 * the result sentence, such as a selection readout. */
	let { note, lead }: { note?: Snippet<[LocalCase]>; lead?: Snippet } = $props();

	const app = getAppState();
	const ctrl = getController();
	const layout = getPanelLayout();

	/** Where the map coordinates came from. */
	function coordinateSource(lc: LocalCase): string {
		if (!lc.view) return 'None';
		switch (lc.coordsKind) {
			case 'file':
				return 'From file';
			case 'geofile':
				return lc.geoSource ? `From ${lc.geoSource}` : 'From geographic file';
			case 'manual':
				return 'Manual layout';
			case 'synthetic':
				return lc.summary?.coords_method === 'generated' ? 'Generated' : 'Synthetic layout';
			default:
				return 'None';
		}
	}
</script>

{#if app.activeLocal}
	{@const lc = app.activeLocal}
	<h2>{lc.label}</h2>
	{#if lc.substations}
		<dl>
			<div>
				<dt>Substations</dt>
				<dd class="mono">{lc.substations.points.length}</dd>
			</div>
			<div>
				<dt>Positions</dt>
				<dd>From diagram</dd>
			</div>
			<div>
				<dt>File</dt>
				<dd class="mono">{lc.fileName}</dd>
			</div>
		</dl>
	{:else if lc.summary}
		<div class="summary">
			<dl class="counts">
				<div>
					<dt>Buses</dt>
					<dd class="mono">{lc.summary.n_bus.toLocaleString('en-US')}</dd>
				</div>
				<div>
					<dt>Lines</dt>
					<dd class="mono">{lc.summary.n_branch.toLocaleString('en-US')}</dd>
				</div>
			</dl>
			<details class="case-data">
				<summary>Case details</summary>
				<dl>
					<div>
						<dt>Generators</dt>
						<dd class="mono">{lc.summary.n_gen}</dd>
					</div>
					<div>
						<dt>Load</dt>
						<dd class="mono">{fmt.format(lc.summary.load_mw)} MW</dd>
					</div>
					<div>
						<dt>Generation capacity</dt>
						<dd class="mono">{fmt.format(lc.summary.gen_mw)} MW</dd>
					</div>
					{#if lc.displayMode === 'diagram' && lc.diagram}
						<div>
							<dt>Drawing</dt>
							<dd>{lc.diagram.name}</dd>
						</div>
					{:else}
						<div>
							<dt>Coordinates</dt>
							<dd>{coordinateSource(lc)}</dd>
						</div>
					{/if}
					<div>
						<dt>File</dt>
						<dd class="mono">{lc.fileName}</dd>
					</div>
				</dl>
			</details>
		</div>
		{#if lc.displayMode === 'diagram' && lc.diagram?.warnings.length}
			<details>
				<summary>Drawing details</summary>
				<ul class="warnings">
					{#each lc.diagram.warnings as warning, i (i)}<li>{warning}</li>{/each}
				</ul>
			</details>
		{/if}
	{/if}

	<OutcomeVerdict />
	{@render lead?.()}
	{@render note?.(lc)}
	{#if !layout.toolbar}<CaseFileMenu />{/if}
{/if}

<style>
	h2 {
		margin: 0 0 6px;
		font-family: var(--font-wide);
		font-size: var(--fs-heading);
		font-weight: 600;
		line-height: var(--lh-snug);
		font-weight: 600;
		overflow-wrap: anywhere;
	}

	dl {
		margin: 0;
		font-size: var(--fs-body);
	}

	dl div {
		display: flex;
		justify-content: space-between;
		align-items: baseline;
		gap: var(--space-lg);
		padding: var(--space-3xs) 0;
	}

	dt {
		flex: none;
		color: var(--text-secondary);
	}

	dd {
		min-width: 0;
		margin: 0;
		text-align: right;
		overflow-wrap: anywhere;
	}

	details {
		margin-top: var(--space-sm);
		font-size: var(--fs-label);
	}

	.counts {
		display: inline-flex;
		flex-wrap: wrap;
		gap: 6px 20px;
	}
	.counts div {
		gap: 5px;
	}
	.counts dd {
		font-weight: 600;
	}

	.summary {
		display: flex;
		flex-wrap: wrap;
		gap: 6px 20px;
		align-items: baseline;
		justify-content: space-between;
		margin-bottom: 16px;
	}
	.case-data {
		margin-top: 0;
	}
	.case-data[open] {
		width: 100%;
	}
	.case-data summary {
		color: var(--text-secondary);
		cursor: pointer;
	}

	.case-data dl {
		margin-top: var(--space-xs);
	}

	.warnings {
		margin: var(--space-sm) 0 0;
		padding: 0;
		list-style: none;
		font-size: var(--fs-body);
		line-height: var(--lh-normal);
		color: var(--text-secondary);
	}
</style>
