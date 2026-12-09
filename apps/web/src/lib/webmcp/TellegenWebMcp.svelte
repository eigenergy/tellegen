<script lang="ts">
	import { onMount } from 'svelte';
	import { PUBLIC_WEBMCP_EXPOSED_TO } from '$app/env/public';
	import { trackUsage } from '../analytics/client.js';
	import { downloadText, getController } from '@tellegen/svelte';
	import {
		ExperimentJournal,
		registerDocumentTellegenWebMcp,
		type ExperimentRecord,
		type TellegenToolActivityEvent
	} from '@tellegen/webmcp';
	import {
		caseRevision,
		createTellegenWebMcpAdapter,
		webMcpSessionId
	} from './tellegen-adapter.js';
	import { PlanningActivityStore, type CapacityPlanActivity } from './planning-activity.svelte.js';
	import WebMcpActivity from './WebMcpActivity.svelte';
	import AgentRibbon from './AgentRibbon.svelte';
	import {
		detectWebMcpBrowser,
		readBrowserSignals,
		type WebMcpBrowserState
	} from './browser-support.js';
	import { unavailableTools } from './connect-status.js';

	import type { StudyWorkspace } from '../studies/workspace.svelte.js';
	import { createStudyAdapter } from '../studies/adapter.js';
	let {
		workspace,
		studyExpanded,
		closeStudy
	}: { workspace: StudyWorkspace; studyExpanded: boolean; closeStudy: () => void } = $props();
	const ctrl = getController();
	const planning = new PlanningActivityStore(() => workspace);
	let host: ReturnType<typeof createTellegenWebMcpAdapter>;
	function canUndo(entry: CapacityPlanActivity) {
		const c = ctrl.activeSolvable;
		return (
			!!entry.undo &&
			!!c &&
			c.id === entry.caseId &&
			!ctrl.app.studyView &&
			caseRevision(c) === entry.undo.revision
		);
	}
	async function changePlan(entry: CapacityPlanActivity, action: 'apply' | 'undo') {
		const signal = new AbortController().signal;
		if (action === 'apply' && entry.proposalId && host.planning) {
			await host.planning.applyCapacityPlan(
				{ caseId: entry.caseId, expectedRevision: entry.revision, proposalId: entry.proposalId },
				signal
			);
		} else if (action === 'undo' && entry.undo && host.comparison) {
			await host.comparison(
				'control_comparison',
				{
					action,
					case_id: entry.caseId,
					expected_revision: entry.undo.revision,
					job_id: entry.undo.jobId
				},
				signal
			);
		}
	}
	const journal = new ExperimentJournal(webMcpSessionId());
	let experiments = $state.raw<ExperimentRecord[]>([]);
	let supported = $state(false);
	let registrationError = $state<string | null>(null);
	let browser = $state.raw<WebMcpBrowserState | null>(null);
	let toolNames = $state.raw<readonly string[]>([]);
	const toolCount = $derived(toolNames.length);
	let activities = $state<TellegenToolActivityEvent[]>([]);

	function recordActivity(event: TellegenToolActivityEvent) {
		journal.record(event);
		if (event.type === 'finished')
			trackUsage('agent.call', {
				tool: event.toolName,
				result: event.callerCancelled ? 'cancelled' : event.response.ok ? 'completed' : 'failed',
				duration_ms: event.finishedAt - event.startedAt
			});
		if (event.type === 'finished') experiments = journal.records;
		const index = activities.findIndex((activity) => activity.id === event.id);
		activities =
			index === -1
				? [event, ...activities].slice(0, 12)
				: activities.map((activity, activityIndex) => (activityIndex === index ? event : activity));
	}

	function exportJournal() {
		const document = { ...journal.export(), capacityPlans: planning.entries };
		downloadText(
			JSON.stringify(document, null, 2),
			'tellegen-experiments.json',
			'application/json'
		);
	}

	// The one reactive watcher registration follows: the active case, its
	// readiness, its formulation, and its revision. Any change expires a stale
	// proposal and pulses the planning store's availability listeners.
	$effect(() => {
		const c = ctrl.app.studyView ? null : ctrl.activeSolvable;
		// Solving and solution readiness also control dynamic planning registration.
		void c?.solving;
		void c?.solution;
		void workspace.document?.revision;
		void workspace.document?.id;
		planning.expireIfStale(
			c && c.network && c.formulation
				? { caseId: c.id, sessionId: webMcpSessionId(), revision: caseRevision(c) }
				: null
		);
	});

	onMount(() => {
		const lifecycle = new AbortController();
		let disposed = false;
		let handle: Awaited<ReturnType<typeof registerDocumentTellegenWebMcp>> | null = null;
		browser = detectWebMcpBrowser(readBrowserSignals(document, navigator));
		const adapter = (host = createTellegenWebMcpAdapter(ctrl, planning, workspace));
		adapter.studies = createStudyAdapter(workspace);
		void registerDocumentTellegenWebMcp(document, adapter, {
			signal: lifecycle.signal,
			onActivity: recordActivity,
			recordValidatedInput: true,
			// The registration check is for developers: dev builds, or `?debug`.
			debugTool: import.meta.env.DEV || new URL(location.href).searchParams.has('debug'),
			...(PUBLIC_WEBMCP_EXPOSED_TO ? { exposedTo: PUBLIC_WEBMCP_EXPOSED_TO.split(',') } : {}),
			onToolsChange: (names) => {
				if (!disposed) toolNames = [...names];
			},
			onRegistrationError: (error) => {
				registrationError = error?.message ?? null;
				toolNames = handle ? [...handle.toolNames] : toolNames;
				document.documentElement.dataset.webmcp = error ? 'error' : 'ready';
				if (error) console.warn('tellegen WebMCP dynamic registration failed', error);
			}
		})
			.then((registered) => {
				if (disposed) {
					registered.dispose();
					return;
				}
				handle = registered;
				supported = registered.supported;
				toolNames = [...registered.toolNames];
				trackUsage('agent.availability', {
					result: supported && !registered.registrationError ? 'completed' : 'unavailable'
				});
				registrationError = registered.registrationError?.message ?? null;
				if (registered.supported) {
					document.documentElement.dataset.webmcp = registrationError ? 'error' : 'ready';
				}
			})
			.catch((error) => {
				if (!disposed) {
					registrationError = error instanceof Error ? error.message : String(error);
					document.documentElement.dataset.webmcp = 'error';
					console.warn('tellegen WebMCP registration failed', error);
				}
			});
		return () => {
			disposed = true;
			supported = false;
			registrationError = null;
			lifecycle.abort();
			handle?.dispose();
			delete document.documentElement.dataset.webmcp;
		};
	});
</script>

<WebMcpActivity
	{studyExpanded}
	{closeStudy}
	{supported}
	{registrationError}
	{browser}
	{toolCount}
	unavailableTools={unavailableTools(toolNames)}
	{activities}
	{planning}
	{canUndo}
	{changePlan}
	{experiments}
	{exportJournal}
/>
<AgentRibbon {activities} />
