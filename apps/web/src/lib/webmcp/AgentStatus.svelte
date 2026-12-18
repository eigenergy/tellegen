<script lang="ts">
	import { tick } from 'svelte';
	import { createSubscriber } from 'svelte/reactivity';
	import { getAppState, getPanelLayout } from '@tellegen/svelte';
	import type { TellegenToolActivityEvent } from '@tellegen/webmcp';
	import { activitySummary, formatElapsed } from './activity-summary.js';

	let { activities }: { activities: TellegenToolActivityEvent[] } = $props();

	/** How long a finished call stays on screen: long enough to read a result,
	 * longer for a failure. */
	const DONE_MS = 4_500;
	const FAILED_MS = 8_000;

	const app = getAppState();
	const layout = getPanelLayout();

	// Newest first. A call still running outranks a newer one that finished.
	const current = $derived(
		activities.find((activity) => activity.type === 'started') ?? activities[0]
	);
	const status = $derived(
		!current || current.type === 'started' ? 'running' : current.response.ok ? 'done' : 'failed'
	);
	const until = $derived(
		!current || current.type === 'started'
			? Infinity
			: current.finishedAt + (current.response.ok ? DONE_MS : FAILED_MS)
	);

	// A clock that ticks only while something reads it. `visible` stops reading
	// it once the shown call's hold has passed, so an idle page does no work.
	const subscribeClock = createSubscriber((update) => {
		const timer = setInterval(update, 250);
		return () => clearInterval(timer);
	});
	function now() {
		subscribeClock();
		return Date.now();
	}

	const visible = $derived.by(() => {
		if (!current) return false;
		// Read without subscribing first: an expired call must not keep the clock alive.
		if (Date.now() >= until) return false;
		return now() < until;
	});
	const elapsed = $derived(
		!current
			? ''
			: formatElapsed(
					(current.type === 'finished' ? current.finishedAt : now()) - current.startedAt
				)
	);
	const summary = $derived(current?.type === 'finished' ? activitySummary(current) : null);
	const announcement = $derived(
		!current ? '' : `Agent, ${current.title}. ${summary ?? 'Working.'}`
	);
	let focused = $state(false);

	async function openPanel() {
		const panel = layout.panels.find((candidate) => candidate.id === 'agent');
		if (!panel) return;
		app.zen = false;
		const alreadyOpen = panel.open;
		layout.show(panel.id);
		if (alreadyOpen) panel.onopen?.();
		await tick();
		document.getElementById('agent-activity-tab')?.focus();
	}
</script>

<p class="sr-only" role="status" aria-atomic="true">{announcement}</p>
<div class="activity">
	{#if (visible || focused) && current}
		<button
			type="button"
			class={status}
			data-testid="agent-ribbon"
			data-status={status}
			aria-label={announcement}
			title={announcement + ' ' + elapsed}
			onfocus={() => (focused = true)}
			onblur={() => (focused = false)}
			onclick={openPanel}
		>
			<span class="who">Agent</span>
			<span class="detail">
				<span class="what">{current.title}</span>
				<span class="summary" data-testid="agent-ribbon-summary">
					{status === 'running' ? 'Working' : summary}
				</span>
			</span>
			{#if status === 'running'}<span class="time" aria-hidden="true">{elapsed}</span>{/if}
		</button>
	{/if}
</div>

<style>
	/* Use only the space left between the case controls and the tools.
       An activity must never cover the map, or move the controls on it. */
	.activity {
		container: activity / inline-size;
		flex: 1 1 0;
		min-width: 56px;
		display: flex;
		justify-content: flex-end;
	}

	button {
		max-width: 100%;
		min-width: 0;
		height: 40px;
		display: inline-flex;
		align-items: center;
		justify-content: center;
		gap: 10px;
		padding: 0 8px;
		border: 0;
		border-radius: var(--radius-control);
		background: none;
		color: var(--ink);
		font: var(--fs-body)/var(--lh-snug) var(--font-sans);
		text-align: left;
		cursor: pointer;
	}
	button:hover {
		background: var(--surface-hover);
	}
	button:focus-visible {
		outline: 2px solid var(--focus-ring);
		outline-offset: 1px;
	}
	.who {
		color: var(--agent);
		font-weight: 600;
	}
	.detail {
		display: flex;
		align-items: baseline;
		gap: 10px;
		min-width: 0;
	}
	.summary,
	.what {
		display: block;
		white-space: nowrap;
		overflow: hidden;
		text-overflow: ellipsis;
	}
	.time,
	.summary {
		color: var(--text-secondary);
	}
	.time {
		font: var(--fs-label)/1 var(--font-mono);
		font-variant-numeric: tabular-nums;
		white-space: nowrap;
	}
	.failed .who,
	.failed .summary {
		color: var(--text-danger);
	}
	@container activity (max-width: 445px) {
		.detail {
			display: block;
			font-size: var(--fs-label);
		}
	}
	@container activity (max-width: 268px) {
		.what,
		.time {
			display: none;
		}
	}
	@container activity (max-width: 168px) {
		button {
			padding: 0 4px;
		}
		.detail {
			display: none;
		}
		.failed .who::after {
			content: '!';
		}
		.running .who::after {
			content: '…';
		}
	}
</style>
