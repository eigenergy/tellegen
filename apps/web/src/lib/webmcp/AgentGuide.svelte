<script lang="ts">
	import type { WebMcpBrowserState } from './browser-support.js';
	import { connectStatus } from './connect-status.js';

	let {
		supported,
		registrationError,
		browser = null,
		toolNames = [],
		callCount = 0,
		unavailableTools = []
	}: {
		supported: boolean;
		registrationError: string | null;
		/** Null until the page has checked the browser. */
		browser?: WebMcpBrowserState | null;
		toolNames?: readonly string[];
		callCount?: number;
		/** Tools this tab does not offer right now, each with the reason. */
		unavailableTools?: readonly { name: string; reason: string }[];
	} = $props();

	const prompt =
		'Solve only the four-wire example pf_3ph_line. Report convergence and any load model changes. Explain the load bus phase voltages to ground in V and neutral current in A.';
	const docs = 'https://eigenergy.github.io/tellegen';
	let copied = $state<string | null>(null);
	let copyError = $state(false);
	async function copy(text: string) {
		copied = null;
		try {
			await navigator.clipboard.writeText(text);
			copied = text;
			copyError = false;
		} catch {
			copyError = true;
		}
	}

	const status = $derived(connectStatus({ supported, registrationError, browser }));
	const ready = $derived(status.id === 'connected');
</script>

<section aria-label="Use Tellegen with an agent">
	<!-- One card: the status, what to do about it, and the docs. -->
	<div class="card" data-state={status.id === 'error' ? 'error' : ready ? 'ready' : 'setup'}>
		<div class="status" role="status" data-testid="webmcp-status">
			<strong class:pending={status.id === 'loading'} title={registrationError}>
				{#if ready || status.id === 'loading'}<span class="dot"></span>{/if}{status.label}
			</strong>
			{#if registrationError}
				<details>
					<summary>Details</summary>
					<p>{registrationError}</p>
				</details>
			{/if}
		</div>
		<div class="actions">
			{#if status.id === 'error'}
				<button class="secondary" onclick={() => location.reload()}>Reload</button>
			{/if}
			<a href="{docs}/webmcp.html#getting-started" target="_blank" rel="noreferrer">Docs</a>
		</div>
		{#if status.next}
			<p class="hint" data-testid="webmcp-next">{status.next}</p>
		{/if}
		{#if status.flagUrl}
			{@const flagUrl = status.flagUrl}
			<div class="cmd">
				<code>{flagUrl}</code>
				<button
					class="cmd-copy"
					aria-label={copied === flagUrl ? 'Copied flag address' : 'Copy flag address'}
					onclick={() => copy(flagUrl)}
				>
					{copied === flagUrl ? 'Copied' : 'Copy'}
				</button>
			</div>
		{/if}
	</div>
	{#if ready}
		<h3>Try the four-wire feeder</h3>
		<ol>
			<li>In <strong>Saved analyses</strong>, choose the four-wire example.</li>
			<li>
				In <strong>Agent</strong>, allow read access for the local copy <code>pf_3ph_line</code> and
				turn on <strong>Modify requests</strong>.
			</li>
			<li>
				Send the prompt. Review the solve, choose <strong>Confirm once</strong> and allow read access
				again.
			</li>
		</ol>
		<blockquote>{prompt}</blockquote>
		<button class="secondary" onclick={() => copy(prompt)}>
			{copied === prompt ? 'Prompt copied' : 'Copy prompt'}
		</button>
		<p class="follow">
			Review calls in <strong>Activity</strong>. Choose <strong>Revoke access</strong> when done.
		</p>
	{/if}
	{#if copyError}<p role="status" class="hint">
			Copy failed. Select and copy the text manually.
		</p>{/if}
	{#if supported && toolNames.length}
		<details class="tools">
			<summary>
				{toolNames.length} tools in this tab
				<span>{callCount} {callCount === 1 ? 'call' : 'calls'} logged</span>
			</summary>
			<ul aria-label="Registered tools">
				{#each toolNames.toSorted() as name (name)}
					<li><code>{name}</code></li>
				{/each}
			</ul>
			{#if unavailableTools.length}
				<h3>Unavailable now</h3>
				<dl aria-label="Tools not offered now">
					{#each unavailableTools as tool (tool.name)}
						<dt><code>{tool.name}</code></dt>
						<dd>{tool.reason}</dd>
					{/each}
				</dl>
			{/if}
		</details>
	{/if}
	<p class="sr-only" role="status">{copied ? 'Copied' : ''}</p>
</section>

<style>
	section {
		padding: 10px 18px;
		font: 13px/1.5 var(--font-display);
	}
	p {
		margin: 0;
	}
	h3 {
		font-size: 14px;
		margin: 10px 0 6px;
	}
	ol {
		padding-left: 1.4em;
		margin: 0;
	}
	ol li + li {
		margin-top: 5px;
	}
	ol li::marker {
		color: var(--text-secondary);
	}
	blockquote {
		margin: 10px 0 8px;
		border-radius: var(--radius-control);
		padding: 8px 10px;
		background: var(--surface-hover);
		user-select: text;
	}
	.follow {
		margin-top: 8px;
		color: var(--text-secondary);
	}
	code {
		font: 12px/1.5 var(--font-code);
	}
	/* Status on the left, its actions on the right, in one card. */
	.card {
		display: grid;
		grid-template-columns: minmax(0, 1fr) auto;
		align-items: start;
		gap: 4px 12px;
		padding: 8px 12px;
		border: 1px solid var(--line);
		border-radius: var(--radius-control);
		background: var(--raised);
	}
	.hint {
		grid-column: 1 / -1;
		color: var(--text-secondary);
		font-size: 12px;
	}
	.status {
		min-width: 0;
	}
	.card[data-state='error'] strong {
		color: var(--text-danger);
	}
	.status strong {
		display: flex;
		gap: 8px;
		align-items: center;
		min-height: 24px;
	}
	.status p {
		margin: 0 0 6px;
	}
	.pending .dot {
		background: var(--ink-dim);
	}
	.dot {
		width: 7px;
		height: 7px;
		border-radius: 50%;
		/* Green, as a call that succeeded in Activity. */
		background: var(--neg);
	}
	summary {
		cursor: pointer;
		font-weight: 600;
		padding: 2px 0;
	}
	summary:focus-visible,
	button:focus-visible,
	a:focus-visible {
		outline: 2px solid var(--focus-ring);
		outline-offset: 2px;
	}
	.tools {
		margin-top: 10px;
		border-top: 1px solid var(--line);
		padding-top: 8px;
	}
	.tools summary span {
		margin-left: 8px;
		font-weight: 400;
		color: var(--text-secondary);
	}
	.tools ul {
		display: flex;
		flex-wrap: wrap;
		gap: 3px 12px;
		list-style: none;
		padding: 0;
		margin: 8px 0;
	}
	.tools dl {
		margin: 0;
	}
	.tools dd {
		margin: 0 0 6px;
		color: var(--text-secondary);
	}
	.tools code,
	.status p {
		overflow-wrap: anywhere;
	}
	.actions {
		display: flex;
		align-items: center;
		gap: 12px;
		min-height: 24px;
	}
	.actions a {
		font-size: 12px;
	}
	.secondary {
		font: inherit;
		font-size: 12px;
		padding: 4px 10px;
		color: var(--ink);
		background: var(--surface-control);
		border: 1px solid var(--line);
		border-radius: var(--radius-control);
		cursor: pointer;
	}
	.secondary:hover {
		border-color: var(--border-strong);
	}
	.cmd {
		grid-column: 1 / -1;
		display: flex;
		align-items: stretch;
		min-height: 30px;
		border: 1px solid var(--line);
		border-radius: var(--radius-control);
		background: var(--paper);
		overflow: hidden;
	}
	/* Monospace only for the text to paste. */
	.cmd code {
		font: 11.5px/1.45 var(--font-code);
		flex: 1;
		min-width: 0;
		align-self: center;
		padding: 0 6px;
		overflow-wrap: anywhere;
		user-select: text;
	}
	.cmd-copy {
		flex: none;
		padding: 0 8px;
		border: 0;
		border-left: 1px solid var(--line);
		background: var(--surface-control);
		color: var(--text-secondary);
		font: 12px/1 var(--font-display);
		cursor: pointer;
	}
	.cmd-copy:hover {
		color: var(--ink);
		background: var(--surface-hover);
	}
	.cmd-copy:focus-visible {
		outline: 2px solid var(--focus-ring);
		outline-offset: -2px;
	}
	@media (pointer: coarse) {
		.actions a {
			display: inline-flex;
			justify-content: center;
			align-items: center;
			min-width: 44px;
		}
		.actions a,
		.secondary,
		.cmd-copy,
		summary {
			min-height: 44px;
		}
	}
	a {
		color: var(--text-accent);
		text-decoration: none;
	}
	a:hover {
		text-decoration: underline;
		text-underline-offset: 3px;
	}
</style>
