<script lang="ts" generics="T">
	import type { Snippet } from 'svelte';
	let {
		title,
		rows,
		describe,
		children,
		open = false
	}: {
		title: string;
		rows: T[];
		describe: (row: T) => string;
		children: Snippet<[T]>;
		open?: boolean;
	} = $props();
	const size = 8;
	let page = $state(0);
	let query = $state('');
	const matches = $derived.by(() => {
		const needle = query.trim().toLowerCase();
		return needle ? rows.filter((row) => describe(row).toLowerCase().includes(needle)) : rows;
	});
	const offset = $derived(page * size < matches.length ? page * size : 0);
</script>

<details {open}>
	<summary>{title} ({rows.length})</summary>
	{#if rows.length > size}
		<input
			type="search"
			placeholder="Filter rows"
			aria-label={`Filter ${title}`}
			bind:value={query}
			oninput={() => (page = 0)}
		/>
	{/if}
	{#each matches.slice(offset, offset + size) as row, index (index)}
		<div class="item">{@render children(row)}</div>
	{:else}
		<p>{rows.length ? 'No matching rows' : 'None reported'}</p>
	{/each}
	{#if matches.length > size}
		<div class="pager">
			<button
				onclick={() => (page = Math.max(0, page - 1))}
				disabled={offset === 0}
				aria-label={`Previous ${title}`}
			>
				Previous
			</button>
			<span>{offset + 1}–{Math.min(offset + size, matches.length)} of {matches.length}</span>
			<button
				onclick={() => (page = offset / size + 1)}
				disabled={offset + size >= matches.length}
				aria-label={`Next ${title}`}
			>
				Next
			</button>
		</div>
	{/if}
</details>

<style>
	details {
		border-top: 1px solid var(--line);
		font-size: 13px;
	}
	summary {
		cursor: pointer;
		font-weight: 550;
		padding-block: 10px;
	}
	.item {
		padding: 8px 0;
		border-top: 1px solid var(--line);
		overflow-wrap: anywhere;
	}
	.pager {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: 6px;
		margin: 8px 0;
		flex-wrap: wrap;
	}
	button,
	input {
		background: transparent;
		color: var(--ink);
		font: inherit;
		border: 1px solid var(--border-strong);
		padding: 6px;
		border-radius: var(--radius-control);
	}
	button {
		cursor: pointer;
	}
	button:disabled {
		cursor: default;
		opacity: 0.5;
	}
	input {
		width: 100%;
		box-sizing: border-box;
		margin-bottom: 8px;
	}
</style>
