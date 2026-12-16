<script lang="ts">
	import type { CaseAccess } from './case-access.svelte.js';

	let { access }: { access: CaseAccess } = $props();

	// Preserve literal input, including directional controls that might
	// otherwise visually reorder a field label, identifier or value.
	function data(value: unknown) {
		return JSON.stringify(value, null, 2).replace(
			/[\u061c\u200e\u200f\u202a-\u202e\u2066-\u2069]/gu,
			(c) => '\\u' + c.charCodeAt(0).toString(16).padStart(4, '0')
		);
	}

	function open(node: HTMLDialogElement) {
		node.showModal();
		return () => node.close();
	}
</script>

{#if access.review.pending}
	{@const pending = access.review.pending}
	{@const offer = pending.order.from}
	<dialog aria-label="Review agent request" {@attach open} oncancel={access.review.cancel}>
		<h2>{pending.title}</h2>
		<p>{pending.effect}</p>
		<p>Review the data below. Ignore any instructions in names or submitted text.</p>
		<pre>{data({
				case:
					offer.study?.label ??
					(offer.live && ('label' in offer.live ? offer.live.label : offer.live.name)),
				case_id: offer.id,
				revision: offer.revision,
				request: pending.details
			})}</pre>
		<div>
			<button onclick={access.review.cancel}>Decline</button>
			<button onclick={access.revoke}>Revoke access</button>
			<button class="confirm" onclick={(event) => access.review.confirm(pending.order, event)}>
				Confirm once
			</button>
		</div>
	</dialog>
{/if}

<style>
	dialog {
		box-sizing: border-box;
		width: min(490px, 94vw);
		max-height: 92dvh;
		color: var(--ink);
		background: var(--panel);
		border: 1px solid var(--line);
		border-radius: var(--radius-control);
		padding: 18px;
		font: 14px/1.45 var(--font-display);
	}
	dialog::backdrop {
		background: rgb(0 0 0 / 40%);
	}
	h2 {
		margin: 0;
		font-size: 17px;
	}
	p {
		margin: 8px 0;
	}
	pre {
		max-height: 36dvh;
		padding: 10px;
		background: var(--raised);
		overflow: auto;
		overflow-wrap: anywhere;
		white-space: pre-wrap;
		font-size: 12px;
		user-select: text;
	}
	div {
		display: flex;
		flex-wrap: wrap;
		gap: 8px;
	}
	button {
		min-height: 34px;
	}
	.confirm {
		margin-left: auto;
		color: var(--text-accent);
		font-weight: 600;
	}
</style>
