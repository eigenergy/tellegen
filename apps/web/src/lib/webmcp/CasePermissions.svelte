<script lang="ts">
	import type { CaseAccess } from './case-access.svelte.js';

	let { access }: { access: CaseAccess } = $props();
	const embedded = typeof window === 'undefined' || window !== window.top;
	let undoError = $state(false);

	function toggleImport(token: symbol, event: MouseEvent) {
		if (!access.allowed) access.setRead(token, true, event);
		access.review.set(token, 'modify', event);
	}

	async function undo(event: MouseEvent) {
		undoError = false;
		const action = access.review.undoAction;
		if (!action) return;
		try {
			await access.review.undo(action, event);
		} catch {
			undoError = true;
		}
	}
</script>

{#if access.offer.live || access.offer.study}
	{#key access.offer.token}
		{@const offer = access.offer}
		<section aria-label="Case permissions">
			<div class="heading">
				<strong>
					{offer.study ? 'Saved analysis' : offer.example ? 'Public example' : 'Private case'}
				</strong>
				<span role="status">{access.allowed ? 'Read access on' : 'Access off'}</span>
			</div>
			<div class="subject">
				<bdi>
					{offer.study?.label ??
						(offer.live && ('label' in offer.live ? offer.live.label : offer.live.name))}
				</bdi>
			</div>
			<p>Browser agents can send names, network data and results to their providers.</p>
			{#if !offer.current}
				<p>Show the current saved state to grant access.</p>
			{:else if embedded}
				<p>Open this page in its own tab to manage access.</p>
			{:else}
				<p>Permission ends when you change cases, edit the case or leave this page.</p>
				{#if access.allowed}
					<p>You review each request before an agent can make a change or start a download.</p>
					<div class="actions">
						{#each offer.live ? ['modify', 'export'] : ['modify'] as key (key)}
							{@const permission = key === 'modify' ? 'modify' : 'export'}
							<button
								aria-pressed={access.review.enabled(permission)}
								onclick={(event) => access.review.set(offer.token, permission, event)}
							>
								{permission === 'modify' ? 'Modify' : 'Export'} requests {access.review.enabled(
									permission
								)
									? 'on'
									: 'off'}
							</button>
						{/each}
					</div>
					{#if access.review.linked}
						{@const linked = access.review.linked}
						<p>
							Planning can also use <bdi>{linked.title}</bdi> at saved revision {linked.revision}.
							Each request needs confirmation.
						</p>
						<button
							aria-pressed={access.review.linkedAllowed}
							onclick={(event) => access.review.toggleLinked(linked.token, event)}
						>
							Linked planning requests {access.review.linkedAllowed ? 'on' : 'off'}
						</button>
					{/if}
					<button onclick={access.revoke}>Revoke access</button>
				{:else}
					<button onclick={(event) => access.setRead(offer.token, true, event)}>
						Allow read access
					</button>
				{/if}
				{#if access.review.undoAction}
					<button onclick={undo}>{access.review.undoAction.label}</button>
					{#if undoError}<p role="alert">Could not restore the previous case.</p>{/if}
				{/if}
			{/if}
		</section>
	{/key}
{:else if !embedded}
	{#key access.offer.token}
		{@const token = access.offer.token}
		<section aria-label="Case permissions">
			<strong>No case open</strong>
			<p>
				Let an agent ask to open a file. Review the text first. Reading the new case needs separate
				permission.
			</p>
			<button
				aria-pressed={access.review.enabled('modify')}
				onclick={(event) => toggleImport(token, event)}
			>
				Import requests {access.review.enabled('modify') ? 'on' : 'off'}
			</button>
		</section>
	{/key}
{/if}

<style>
	section {
		margin: 12px 18px 2px;
		padding: 10px 12px;
		background: var(--raised);
		border: 1px solid var(--line);
		border-radius: var(--radius-control);
		font-size: 13px;
	}
	.heading {
		display: flex;
		justify-content: space-between;
		gap: 8px;
	}
	.subject {
		margin-top: 4px;
		overflow-wrap: anywhere;
	}
	p,
	span {
		color: var(--text-secondary);
		font-size: 12px;
		line-height: 1.4;
	}
	p {
		margin: 6px 0 0;
	}
	button {
		margin: 8px 3px 0 0;
	}
	button[aria-pressed='true'] {
		color: var(--text-accent);
		border-color: var(--accent);
	}
</style>
