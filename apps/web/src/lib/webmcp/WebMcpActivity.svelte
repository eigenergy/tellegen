<script lang="ts">
	import { onMount, untrack } from 'svelte';
	import { trackUsage } from '../analytics/client.js';
	import AgentGuide from './AgentGuide.svelte';
	import CasePermissions from './CasePermissions.svelte';
	import type { CaseAccess } from './case-access.svelte.js';
	import {
		MISSING,
		PanelFrame,
		getAppState,
		getPanelLayout,
		plain,
		signed
	} from '@tellegen/svelte';
	import type {
		ExperimentRecord,
		JsonValue,
		TellegenToolActivityEvent,
		ToolResponse
	} from '@tellegen/webmcp';
	import {
		capacityPlanExactPhiDelta,
		capacityPlanPredictedPhiDelta
	} from './capacity-plan-metrics.js';
	import type { CapacityPlanActivity, PlanningActivityStore } from './planning-activity.svelte.js';
	import type { WebMcpBrowserState } from './browser-support.js';
	import { connectStatus } from './connect-status.js';

	let {
		access,
		supported,
		registrationError,
		browser = null,
		toolNames = [],
		unavailableTools = [],
		activities,
		planning,
		changePlan,
		canUndo,
		experiments,
		exportJournal
	}: {
		access: CaseAccess;
		supported: boolean;
		registrationError: string | null;
		browser?: WebMcpBrowserState | null;
		toolNames?: readonly string[];
		unavailableTools?: readonly { name: string; reason: string }[];
		activities: TellegenToolActivityEvent[];
		planning: PlanningActivityStore;
		changePlan: (entry: CapacityPlanActivity, action: 'apply' | 'undo') => Promise<void>;
		canUndo: (entry: CapacityPlanActivity) => boolean;
		experiments: ExperimentRecord[];
		exportJournal: () => void;
	} = $props();

	let open = $state(false);
	let tab = $state<'activity' | 'connect'>('connect');
	const app = getAppState();
	const layout = getPanelLayout();
	const showImport = $derived(tab === 'connect' && !access.offer.live && !access.offer.study);
	let welcome = $state(false);
	/** The first-visit hint follows the Connect tab's status: tools to connect, a browser setting
	 * to turn on, or nothing where this browser cannot run them. */
	const hint = $derived.by(() => {
		if (registrationError) return null;
		if (supported) return { text: 'Agent tools available', action: 'Connect' };
		if (browser?.kind === 'flag' || browser?.kind === 'update' || browser?.kind === 'legacy')
			return { text: 'Agent tools unavailable', action: 'Set up' };
		return null;
	});
	const welcomeKey = 'tellegen.welcome.webmcp-v1';
	onMount(() => {
		try {
			welcome = localStorage.getItem(welcomeKey) !== 'seen';
		} catch {
			welcome = true;
		}
	});
	function dismiss() {
		welcome = false;
		try {
			localStorage.setItem(welcomeKey, 'seen');
		} catch {
			/* Dismissal applies to this visit. */
		}
	}
	// Once the Agent tab has been seen, by any route, the hint has done its job.
	$effect(() => {
		if (open && welcome) untrack(dismiss);
	});
	// The welcome pill disappears once the panel opens, taking focus with it,
	// so "Show me" asks for the Connect tab to take focus when it is attached.
	let focusRequest = $state(0);
	let focusHandled = 0;
	// Sample the first settled status seen on Connect, even if registration
	// finishes while the panel is open. Later state changes cannot count twice.
	$effect(() => {
		if (!open || tab !== 'connect') return;
		const { id } = connectStatus({ supported, registrationError, browser });
		if (id !== 'loading' && trackUsage('feature.tools'))
			trackUsage(id === 'connected' ? 'tools.ready' : 'tools.unavailable');
	});
	function showConnect() {
		open = true;
		tab = 'connect';
		focusRequest += 1;
		dismiss();
	}
	function takeFocus(node: HTMLButtonElement) {
		if (focusRequest === focusHandled) return;
		focusHandled = focusRequest;
		node.focus();
	}
	// Keep the case name visible with its grant controls when the user
	// returns from another panel after browsing the tool directory.
	function revealPermissions(node: HTMLDivElement) {
		if (!supported || (!access.offer.live && !access.offer.study)) return;
		// An inactive dock tab is mounted but hidden. It cannot scroll until visible.
		const observer = new IntersectionObserver(([entry]) => {
			if (!entry?.isIntersecting) return;
			node.scrollTop = 0;
			observer.disconnect();
		});
		observer.observe(node);
		return () => observer.disconnect();
	}
	function show() {
		open = true;
		tab = activities.length || planning.entries.length ? 'activity' : 'connect';
		dismiss();
	}

	function exactPhiDelta(entry: CapacityPlanActivity): number {
		return capacityPlanExactPhiDelta(entry.outcome);
	}

	function predictedPhiDelta(entry: CapacityPlanActivity): number {
		return capacityPlanPredictedPhiDelta(entry.outcome);
	}

	function isStaged(entry: CapacityPlanActivity): boolean {
		return planning.proposal?.activityId === entry.id;
	}

	let pendingPlan = $state<string | null>(null);
	let actionError = $state<{ id: string; message: string } | null>(null);
	async function change(entry: CapacityPlanActivity, action: 'apply' | 'undo') {
		if (pendingPlan) return;
		pendingPlan = entry.id;
		actionError = null;
		try {
			await changePlan(entry, action);
		} catch (error) {
			actionError = {
				id: entry.id,
				message: error instanceof Error ? error.message : String(error)
			};
		} finally {
			pendingPlan = null;
		}
	}

	function finished(
		activity: TellegenToolActivityEvent
	): activity is Extract<TellegenToolActivityEvent, { type: 'finished' }> {
		return activity.type === 'finished';
	}

	function record(value: JsonValue | undefined): Record<string, JsonValue> | null {
		return value && typeof value === 'object' && !Array.isArray(value)
			? (value as Record<string, JsonValue>)
			: null;
	}

	function data(response: ToolResponse): Record<string, JsonValue> | null {
		return response.ok ? response.data : null;
	}

	function number(value: JsonValue | undefined): number | null {
		return typeof value === 'number' && Number.isFinite(value) ? value : null;
	}

	const twoDecimals = new Intl.NumberFormat('en-US', { maximumFractionDigits: 2 });
	const whole = new Intl.NumberFormat('en-US', { maximumFractionDigits: 0 });

	function formatNumber(value: number | null, digits: 0 | 2 = 2): string {
		return value === null ? MISSING : plain(value, digits === 0 ? whole : twoDecimals);
	}

	function formatDelta(value: number | null): string {
		return value === null ? MISSING : signed(value, twoDecimals);
	}

	function elapsed(activity: TellegenToolActivityEvent): string {
		if (!finished(activity)) return '…';
		const ms = activity.finishedAt - activity.startedAt;
		return ms < 1_000 ? `${ms} ms` : `${(ms / 1_000).toFixed(1)} s`;
	}

	function comparison(activity: TellegenToolActivityEvent): {
		before: Record<string, JsonValue>;
		after: Record<string, JsonValue>;
	} | null {
		if (!finished(activity) || !activity.response.ok) return null;
		const result = data(activity.response);
		const before = record(result?.before);
		const after = record(result?.after);
		return before && after ? { before, after } : null;
	}

	function prediction(activity: TellegenToolActivityEvent): Record<string, JsonValue> | null {
		if (!finished(activity) || !activity.response.ok) return null;
		return record(data(activity.response)?.prediction);
	}
</script>

<PanelFrame id="agent" title="Agent" side="left" order={30} width={370} bind:open onopen={show}>
	<div class="activity-panel" data-webmcp-activity="open" aria-label="WebMCP activity">
		<nav aria-label="Agent panel">
			<button
				id="agent-activity-tab"
				class={{ active: tab === 'activity' }}
				aria-pressed={tab === 'activity'}
				onclick={() => (tab = 'activity')}
			>
				Activity
			</button>
			<button
				{@attach takeFocus}
				class={{ active: tab === 'connect' }}
				aria-pressed={tab === 'connect'}
				onclick={() => (tab = 'connect')}
			>
				Connect
			</button>
			{#if experiments.length > 0}<button
					class="export"
					data-testid="export-experiment-journal"
					onclick={exportJournal}
				>
					Export
				</button>{/if}
		</nav>
		<div class="agent-content" {@attach revealPermissions}>
			{#if supported && !showImport}<CasePermissions {access} />{/if}
			{#if tab === 'connect'}<AgentGuide
					{supported}
					{registrationError}
					{browser}
					{toolNames}
					{unavailableTools}
					callCount={experiments.length}
				/>
				{#if supported && showImport}<CasePermissions {access} />{/if}
			{:else}
				{#if registrationError}
					<p
						class="registration-error"
						data-testid="webmcp-registration-error"
						title={registrationError}
					>
						Tools failed to load
					</p>
				{/if}

				{#if activities.length === 0 && planning.entries.length === 0}
					<p class="empty">No activity</p>
				{/if}

				{#if planning.entries.length > 0}
					<section class="plans" aria-label="capacity planning activity">
						<div class="section-head">
							<h3>Capacity plans</h3>
						</div>
						<ol aria-live="polite">
							{#each planning.entries as entry (entry.id)}
								{@const outcome = entry.outcome}
								{@const status = entry.decision}
								<li class="plan" data-testid="capacity-plan-card" data-activity-id={entry.id}>
									<div class="plan-head">
										<strong>Capacity plan</strong>
										<span
											class="chip-status mono"
											data-testid="capacity-plan-status"
											data-status={status}
										>
											{status.charAt(0).toUpperCase() + status.slice(1)}
										</span>
									</div>
									{#if outcome}
										<div class="phi mono">
											<span class="label">Weighted price</span>
											<span>
												{formatNumber(outcome.baseline_phi)} → {formatNumber(outcome.final_phi)} $/MWh
												({formatDelta(exactPhiDelta(entry))})
											</span>
										</div>
										<div class="phi-detail mono">
											<span>Predicted {formatDelta(predictedPhiDelta(entry))}</span>
											<span>Solved {formatDelta(exactPhiDelta(entry))}</span>
										</div>
										{#if entry.displayProposal.length > 0}
											<ul class="changes mono">
												{#each entry.displayProposal as change (change.branchId)}
													<li>
														<span>{change.branchId}</span>
														<span>Rating {formatDelta(change.deltaMw)} MW</span>
													</li>
												{/each}
											</ul>
										{/if}
									{/if}
									{#if isStaged(entry)}
										<div class="review">
											<button
												class="apply mono"
												data-testid="capacity-plan-apply"
												disabled={!!pendingPlan}
												onclick={() => change(entry, 'apply')}
											>
												Apply
											</button>
											<button
												class="reject mono"
												data-testid="capacity-plan-reject"
												disabled={!!pendingPlan}
												onclick={() => planning.rejectStaged()}
											>
												Reject
											</button>
										</div>
									{:else if canUndo(entry)}
										<button
											class="apply mono"
											disabled={!!pendingPlan}
											onclick={() => change(entry, 'undo')}
										>
											Undo
										</button>
									{/if}
									{#if actionError?.id === entry.id}
										<p class="error" role="alert">{actionError.message}</p>
									{/if}
								</li>
							{/each}
						</ol>
					</section>
				{/if}

				{#if activities.length > 0}
					<ol aria-live="polite">
						{#each activities as activity (activity.id)}
							{@const compare = comparison(activity)}
							{@const predicted = prediction(activity)}
							{@const check = experiments.find(
								(entry) => entry.id === activity.id
							)?.predictionCheck}
							<li
								class={{
									running: !finished(activity),
									failed: finished(activity) && !activity.response.ok
								}}
							>
								<div class="activity-head">
									<span class="status" aria-hidden="true"></span>
									<div>
										<strong>{activity.title}</strong>
									</div>
									<span class="elapsed mono">{elapsed(activity)}</span>
								</div>

								{#if predicted}
									<div class="preview-result">
										<span class="label">Predicted</span>
										<b class="mono">{formatDelta(number(predicted.objective_delta))} $/h</b>
									</div>
								{/if}

								{#if compare}
									<div class="comparison">
										<div class="comparison-head">
											<span></span><span>Before</span><span>After</span>
										</div>
										<div class="metric mono">
											<span class="name">Operational cost ($/h)</span>
											<span>{formatNumber(number(compare.before.objective))}</span>
											<span>{formatNumber(number(compare.after.objective))}</span>
										</div>
										<div class="metric mono">
											<span class="name">Lines at limit</span>
											<span>{formatNumber(number(compare.before.binding_branches), 0)}</span>
											<span>{formatNumber(number(compare.after.binding_branches), 0)}</span>
										</div>
										<div class="metric mono">
											<span class="name">Demand edits</span>
											<span>{formatNumber(number(compare.before.demand_edit_count), 0)}</span>
											<span>{formatNumber(number(compare.after.demand_edit_count), 0)}</span>
										</div>
										<div class="metric mono">
											<span class="name">Rating edits</span>
											<span>{formatNumber(number(compare.before.rating_edit_count), 0)}</span>
											<span>{formatNumber(number(compare.after.rating_edit_count), 0)}</span>
										</div>
									</div>
								{/if}

								{#if finished(activity) && activity.callerCancelled && activity.response.ok}
									<p class="error mono" data-testid="caller-cancelled">
										Cancelled after completing
									</p>
								{/if}
								{#if finished(activity) && !activity.response.ok}
									<!-- The tool's message is written for the agent: one word here, the message
									     behind Details. -->
									<details class="error">
										<summary>Failed</summary>
										<p class="raw mono">{activity.response.error.message}</p>
									</details>
								{/if}
								{#if check}
									<div class="preview-result mono" data-testid="experiment-prediction-check">
										<span>Predicted {formatDelta(check.predictedDelta)} $/h</span>
										<span>Solved {formatDelta(check.exactDelta)} $/h</span>
									</div>
								{/if}
							</li>
						{/each}
					</ol>
				{/if}
			{/if}
		</div>
	</div>
</PanelFrame>
<!-- Keep the introduction clear of map tools and the playback timeline. -->
{#if welcome && hint && !open && !app.zen && !activities.length && !layout.mapActionHeight && app.mode !== 'dynamics'}<aside
		class="welcome"
		class:compact={app.compactLayout}
		style:--sheet-clear={app.compactLayout ? `${app.sheetInset + 8}px` : undefined}
		aria-label="About AI agents"
	>
		<span>{hint.text}</span>
		<button class="welcome-go" onclick={showConnect}>{hint.action}</button>
		<button
			class="welcome-close"
			aria-label="Dismiss introduction"
			title="Dismiss"
			onclick={dismiss}
		>
			<svg width="12" height="12" viewBox="0 0 12 12" aria-hidden="true">
				<path d="m3 3 6 6m0-6-6 6" stroke="currentColor" stroke-width="1.4" />
			</svg>
		</button>
	</aside>{/if}

<style>
	.activity-panel {
		display: flex;
		flex-direction: column;
		min-height: 0;
	}

	button {
		font: inherit;
		cursor: pointer;
	}
	nav .export {
		margin-left: auto;
		color: var(--text-accent);
	}

	nav {
		display: flex;
		gap: 24px;
		padding: 0 18px;
		border-bottom: 1px solid var(--line);
		flex: none;
	}
	nav button {
		border: 0;
		border-bottom: 2px solid transparent;
		padding: 8px 0 10px;
		background: transparent;
		color: var(--text-secondary);
	}
	nav button.active {
		border-bottom-color: var(--accent);
		color: var(--ink);
	}
	.agent-content {
		overflow: auto;
		min-height: 0;
	}
	.registration-error {
		margin: 0;
		padding: 16px 18px;
		color: var(--text-danger);
		font-size: 12px;
	}
	/* Every panel's empty line sits where its content would start: 16 px down, 18 px in. */
	.empty {
		margin: 0;
		padding: 16px 18px;
		color: var(--text-secondary);
	}
	/* First visit only: a small note in the map's lower left corner, clear of
	   the panels, the map controls and the data. */
	.welcome {
		position: fixed;
		/* Above the dynamics playback dock while it is open, in the map control row below the panels. */
		bottom: max(16px, calc(var(--tellegen-timeline-clear, -1000px) + 8px));
		left: 16px;
		z-index: var(--z-note);
		display: flex;
		gap: 4px;
		align-items: center;
		max-width: calc(100vw - 32px);
		padding: 4px 4px 4px 10px;
		border: 1px solid var(--line);
		border-radius: var(--radius-control);
		background: var(--panel);
		color: var(--text-secondary);
		font: var(--fs-label) / 1.4 var(--font-sans);
	}
	.welcome.compact {
		bottom: var(--sheet-clear);
		left: 12px;
		max-width: calc(100vw - 24px);
	}
	.welcome button {
		display: inline-grid;
		place-items: center;
		min-height: 24px;
		padding: 0 6px;
		border: 0;
		border-radius: var(--radius-control);
		background: none;
		font: inherit;
		cursor: pointer;
	}
	.welcome .welcome-go {
		color: var(--text-accent);
		font-weight: 500;
	}
	.welcome .welcome-close {
		color: var(--text-secondary);
	}
	.welcome button:hover {
		background: var(--surface-hover);
	}
	@media (pointer: coarse) {
		.welcome button {
			min-width: 44px;
			min-height: 44px;
		}
	}

	.plans {
		border-bottom: 1px solid var(--line);
	}

	.section-head {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-md);
		padding: 9px 18px 0;
	}

	.section-head h3 {
		margin: 0;
		color: var(--text-tertiary);
		font-size: 12px;
		font-weight: 500;
	}

	.plan-head {
		display: flex;
		align-items: baseline;
		justify-content: space-between;
		gap: 8px;
	}

	.chip-status {
		padding: 2px 6px;
		border: 1px solid var(--line);
		border-radius: 999px;
		background: var(--surface-control);
		color: var(--text-secondary);
		font-size: 12px;
	}

	.chip-status[data-status='applied'] {
		border-color: var(--accent);
		color: var(--text-accent);
	}

	.chip-status[data-status='rejected'],
	.chip-status[data-status='expired'] {
		color: var(--text-danger);
	}

	.phi,
	.phi-detail {
		margin: 7px 0 0 16px;
		font-size: 12px;
	}

	.phi {
		display: flex;
		gap: 8px;
	}

	.phi-detail {
		display: flex;
		flex-wrap: wrap;
		gap: 4px 12px;
		color: var(--text-secondary);
		font-size: 12px;
	}

	.changes {
		margin: 7px 0 0 16px;
		padding: 6px 9px;
		list-style: none;
		border-radius: var(--radius-control);
		background: rgb(var(--paper-rgb) / 0.55);
		font-size: 12px;
	}

	.changes li {
		display: flex;
		justify-content: space-between;
		gap: 8px;
		padding: 2px 0;
		border-bottom: 0;
	}

	.review {
		display: flex;
		align-items: center;
		gap: 8px;
		margin: 9px 0 0 16px;
	}

	.apply,
	.reject {
		padding: 5px 10px;
		border: 1px solid var(--line);
		border-radius: var(--radius-xs);
		background: var(--surface-control);
		color: var(--text-secondary);
		font-size: 12px;
		cursor: pointer;
	}

	.apply {
		border-color: var(--accent);
		color: var(--text-accent);
	}

	.apply:hover,
	.reject:hover {
		border-color: var(--accent);
		color: var(--text-accent);
	}

	ol {
		min-height: 0;
		margin: 0;
		padding: 0;
		list-style: none;
		overflow-y: auto;
	}

	li {
		padding: 11px 18px;
		border-bottom: 1px solid rgb(var(--ink-rgb) / 0.08);
	}

	li:last-child {
		border-bottom: 0;
	}

	.activity-head {
		display: grid;
		grid-template-columns: 8px 1fr auto;
		align-items: start;
		gap: 8px;
	}

	.status {
		width: 7px;
		height: 7px;
		margin-top: 4px;
		border-radius: 50%;
		background: var(--neg);
	}

	li.running {
		background: var(--agent-soft);
	}

	.running .status {
		background: var(--agent);
		animation: blink var(--dur-blink) var(--ease-in-out) infinite;
	}

	.failed .status {
		background: var(--red);
	}

	strong {
		display: block;
	}

	strong {
		font-size: 12px;
		font-weight: 600;
	}

	.elapsed {
		color: var(--text-tertiary);
		font-size: 12px;
	}

	.elapsed {
		padding-top: 2px;
	}

	.preview-result,
	.comparison {
		margin: 9px 0 0 16px;
		border-radius: var(--radius-control);
		background: rgb(var(--paper-rgb) / 0.55);
	}

	.preview-result {
		display: grid;
		grid-template-columns: 1fr auto;
		gap: 3px 10px;
		padding: 8px 9px;
		font-size: 12px;
	}

	.label {
		color: var(--text-secondary);
	}

	.comparison {
		padding: 7px 9px;
	}

	.comparison-head,
	.metric {
		display: grid;
		grid-template-columns: minmax(0, 1fr) 72px 72px;
		gap: 5px;
		align-items: baseline;
		text-align: right;
	}

	.comparison-head {
		padding-bottom: 5px;
		color: var(--text-tertiary);
		font-size: 12px;
	}

	.comparison-head span:first-child,
	.metric span:first-child {
		text-align: left;
	}

	.metric {
		padding: 3px 0;
		border-top: 1px solid rgb(var(--ink-rgb) / 0.06);
		font-size: 12px;
	}

	.error {
		margin: 7px 0 0 16px;
		color: var(--text-danger);
		font-size: 12px;
		line-height: 1.45;
	}
	details.error summary {
		cursor: pointer;
	}
	details.error .raw {
		margin: 4px 0 0;
		color: var(--text-secondary);
		white-space: pre-wrap;
		overflow-wrap: anywhere;
	}
	@media (max-width: 960px) {
		.welcome {
			display: none;
		}
	}
</style>
