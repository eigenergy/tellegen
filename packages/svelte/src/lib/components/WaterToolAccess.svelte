<script lang="ts">
	import { onMount } from 'svelte';
	import type { WaterCase } from '../water.svelte.js';
	let { current, dialogOnly = false }: { current: WaterCase; dialogOnly?: boolean } = $props();
	onMount(() => {
		if (dialogOnly) return access.attachReview();
	});
	const access = $derived(current.tools);
	const embedded = typeof window === 'undefined' || window.top !== window;
	function trusted(event: MouseEvent) {
		return !embedded && event.isTrusted && navigator.userActivation.isActive;
	}
	function show(dialog: HTMLDialogElement) {
		dialog.showModal();
		return () => dialog.close();
	}
</script>

{#if !dialogOnly}
	<section aria-label="Water case access" class="access">
		<strong>Browser agent</strong>
		{#if embedded}
			<p>Open this page in its own tab to manage access.</p>
		{:else if access.signal}
			<p>
				Read access applies only to <bdi>{current.label}</bdi>. You review each run and selection.
			</p>
			<button onclick={() => access.revoke()}>Revoke water access</button>
		{:else}
			<p>
				Allow an agent to read this network, file name, locations and results. Your browser may send
				them to its AI provider.
			</p>
			<button onclick={(event) => trusted(event) && access.allow()}>Allow water access</button>
		{/if}
		{#if access.canUndo}
			<button onclick={(event) => trusted(event) && access.undo()}>Undo last water action</button>
		{/if}
	</section>
{:else if access.pending}
	{@const request = access.pending}
	<dialog {@attach show} aria-labelledby="water-action" oncancel={() => request.answer(false)}>
		<h3 id="water-action">{request.title}</h3>
		<p><bdi>{current.label}</bdi></p>
		<ul>
			{#each request.details as detail, i (i)}<li><bdi>{detail}</bdi></li>{/each}
		</ul>
		<p>
			Your agent will receive the result. You can undo the latest change until the display changes.
		</p>
		<div>
			<button onclick={() => request.answer(false)}>Cancel</button>
			<button onclick={(event) => trusted(event) && request.answer(true)}>Confirm water action</button>
		</div>
	</dialog>
{/if}

<style>
	.access {
		padding-block: 0.65rem;
		border-top: 1px solid var(--line, currentColor);
		font-size: 13px;
		overflow-wrap: anywhere;
	}
	p {
		margin: 0.3rem 0 0.6rem;
	}
	button {
		font: inherit;
		color: inherit;
		padding: 0.55rem 0.7rem;
		min-height: 40px;
		border: 1px solid currentColor;
		border-radius: 6px;
		background: transparent;
		cursor: pointer;
	}
	button:hover {
		background: color-mix(in srgb, currentColor 9%, transparent);
	}
	dialog {
		width: min(25rem, 85vw);
		max-height: 80dvh;
		overflow: auto;
		overflow-wrap: anywhere;
		color: var(--ink, CanvasText);
		background: var(--panel, Canvas);
		border: 1px solid var(--line, currentColor);
		border-radius: 12px;
		padding: 1rem;
	}
	dialog::backdrop {
		background: rgb(0 0 0 / 0.42);
	}
	h3 {
		margin: 0 0 0.55rem;
	}
	ul {
		padding-inline-start: 1.2rem;
	}
	dialog div {
		display: flex;
		flex-wrap: wrap;
		justify-content: flex-end;
		gap: 0.5rem;
	}
</style>
