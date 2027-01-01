<script lang="ts">
	import { untrack, type Snippet } from 'svelte';
	import { getController } from '@tellegen/svelte';
	import { readout, siteName, type Site, type Kind } from './comparison-format.js';

	let {
		sites,
		kind,
		unit,
		delta,
		chosen = $bindable(),
		single = false,
		children
	}: {
		sites: Site[];
		kind: Kind;
		unit: string;
		delta: number;
		chosen: string[];
		single?: boolean;
		children?: Snippet;
	} = $props();
	const app = getController().app;
	const group = $props.id();
	const buses = $derived(kind === 'bus');
	const mapId = $derived(buses ? app.selectedBus : app.selectedBranch);
	const mapSite = $derived(mapId == null ? null : sites.find((s) => s.number === mapId));
	let search = $state('');
	let selectedOnly = $state(untrack(() => !single && chosen.length > 0));
	const selected = $derived(new Set(chosen));
	const found = $derived.by(() => {
		const term = search.trim().toLowerCase();
		const list = selectedOnly ? sites.filter((s) => selected.has(s.id)) : sites;
		if (!term) return { rows: list, exact: 0 };
		const exact: Site[] = [],
			partial: Site[] = [];
		for (const site of list) {
			const id = site.id.toLowerCase();
			const name = siteName(kind, site).toLowerCase();
			if (term === id || term === name || term === String(site.number)) exact.push(site);
			else if (id.includes(term) || name.includes(term)) partial.push(site);
		}
		return { rows: exact.concat(partial), exact: exact.length };
	});
	const matches = $derived(found.rows);
	const size = 4;
	let start = $state(0);
	const offset = $derived(
		Math.min(start, Math.max(0, Math.floor((matches.length - 1) / size) * size))
	);
	function select(id: string) {
		if (single) chosen = [id];
		else if (selected.has(id)) chosen = chosen.filter((key) => key !== id);
		else chosen = [...chosen, id];
		if (!chosen.length) selectedOnly = false;
	}
	function reset(only = false) {
		search = '';
		selectedOnly = only;
		start = 0;
	}
</script>

<div class="picker">
	<div class="tools">
		{@render children?.()}
		<label>
			Search {buses ? 'buses' : 'lines'}
			<input
				type="search"
				placeholder={buses ? 'Name or ID' : 'Endpoints or ID'}
				bind:value={search}
				oninput={() => {
					start = 0;
					selectedOnly = false;
				}}
				onkeydown={(event) => {
					if (event.key !== 'Enter') return;
					event.preventDefault();
					if ((matches.length === 1 || found.exact === 1) && !selected.has(matches[0].id))
						select(matches[0].id);
				}}
			/>
		</label>
	</div>
	{#if mapSite}
		<button
			type="button"
			class="link"
			disabled={selected.has(mapSite.id)}
			onclick={() => {
				select(mapSite.id);
				reset();
			}}
		>
			{selected.has(mapSite.id) ? 'Added' : single ? 'Use selected' : 'Add selected'}
			{siteName(kind, mapSite)}
		</button>
	{:else if mapId != null}
		<span>
			The selected {buses ? 'bus' : 'line'} has no editable {buses ? 'demand' : 'rating'}.
		</span>
	{/if}
	{#if matches.length}
		<div class="list">
			<div class="row headings">
				<span>{buses ? 'Bus' : 'Line'}</span>
				<span>Now ({unit})</span>
				<span>After ({unit})</span>
			</div>
			{#each matches.slice(offset, offset + size) as site (site.id)}
				{@const name = siteName(kind, site)}
				<label class={['row', { checked: selected.has(site.id) }]}>
					<span class="site">
						<input
							type={single ? 'radio' : 'checkbox'}
							name={group}
							checked={selected.has(site.id)}
							aria-label={name}
							onchange={() => select(site.id)}
						/>
						<span>
							{name}{#if site.id !== kind + ':' + site.number && site.id !== String(site.number)}
								<small>{site.id}</small>
							{/if}
						</span>
					</span>
					<span title={String(site.current)}>{readout(site.current)}</span>
					<strong title={String(site.current + delta)}>{readout(site.current + delta)}</strong>
				</label>
			{/each}
		</div>
	{:else}
		<p>
			{sites.length ? 'No matches.' : buses ? 'No editable buses.' : 'No editable line ratings.'}
		</p>
	{/if}
	{#if matches.length > size}
		<div class="bar">
			<span>{offset + 1}–{Math.min(matches.length, offset + size)} of {matches.length}</span>
			<button type="button" disabled={!offset} onclick={() => (start = offset - size)}>
				Previous sites
			</button>
			<button
				type="button"
				disabled={offset + size >= matches.length}
				onclick={() => (start = offset + size)}
			>
				Next sites
			</button>
		</div>
	{/if}
	{#if !single && chosen.length}
		<div class="bar">
			<strong>{chosen.length} selected</strong>
			<button type="button" class="link" onclick={() => reset(!selectedOnly)}>
				{selectedOnly ? 'Show all' : 'Show selected'}
			</button>
			<button
				type="button"
				class="link"
				onclick={() => {
					chosen = [];
					reset();
				}}
			>
				Clear
			</button>
		</div>
	{/if}
</div>

<style>
	.picker {
		display: grid;
		gap: 7px;
		min-width: 0;
	}
	.tools {
		display: grid;
		grid-template-columns: repeat(auto-fit, minmax(min(137px, 100%), 1fr));
		gap: 8px;
	}
	.tools label {
		display: grid;
		gap: 4px;
		min-width: 0;
	}
	input[type='search'] {
		border: 1px solid var(--border-strong);
		border-radius: var(--radius-control);
		background: var(--raised);
		color: var(--ink);
		font: inherit;
		padding: 6px 8px;
		min-width: 0;
		width: 100%;
	}
	.row {
		display: grid;
		grid-template-columns: minmax(0, 1fr) repeat(2, 24%);
		align-items: center;
		gap: 6px;
		min-height: 34px;
		padding: 4px 8px;
		border-top: 1px solid var(--line);
		font-variant-numeric: tabular-nums;
		text-align: right;
	}
	.headings {
		border: 0;
		min-height: 24px;
		font-size: 12px;
		color: var(--text-secondary);
	}
	.headings span:first-child,
	.site {
		text-align: left;
	}
	.site {
		display: flex;
		align-items: center;
		gap: 7px;
		min-width: 0;
	}
	.site input {
		width: 15px;
		height: 15px;
		flex-shrink: 0;
		margin: 0;
		accent-color: var(--accent-fill);
	}
	small {
		display: block;
		font-size: 12px;
		color: var(--text-secondary);
	}
	label.row {
		cursor: pointer;
	}
	.list {
		border: 1px solid var(--line);
		border-radius: var(--radius-control);
		background: var(--raised);
	}
	.checked,
	label.row:hover {
		background: var(--accent-soft);
	}
	.bar {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: 8px;
	}
	.bar > :first-child {
		margin-right: auto;
	}
	.bar span,
	p {
		margin: 0;
		color: var(--text-secondary);
	}
	button {
		justify-self: start;
		background: var(--raised);
		border: 1px solid var(--border-strong);
		border-radius: var(--radius-control);
		padding: 4px 7px;
		color: var(--ink);
		font: inherit;
		cursor: pointer;
	}
	.link {
		padding: 2px 0;
		color: var(--accent);
		background: none;
		border: none;
		text-align: left;
	}
	button:hover:enabled {
		text-decoration: underline;
	}
	button:disabled {
		color: var(--text-secondary);
		cursor: default;
	}
</style>
