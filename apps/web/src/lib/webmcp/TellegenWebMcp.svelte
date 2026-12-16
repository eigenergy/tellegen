<script lang="ts">
	import { onMount } from 'svelte';
	import { beforeNavigate } from '$app/navigation';
	import { CaseAccess } from './case-access.svelte.js';
	import { toolExposure } from './exposure.js';
	import ReviewDialog from './ReviewDialog.svelte';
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
	let {
		workspace,
		studyExpanded,
		closeStudy
	}: { workspace: StudyWorkspace; studyExpanded: boolean; closeStudy: () => void } = $props();
	const ctrl = getController();
	const planning = new PlanningActivityStore(() => workspace);
	const access = new CaseAccess(ctrl, () => workspace, planning);
	function revokeAll() {
		access.revoke();
		for (const c of ctrl.app.waterCases) c.tools.revoke();
	}
	beforeNavigate(revokeAll);
	$effect.pre(() => access.watch());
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
	let activities = $state<TellegenToolActivityEvent[]>([]);

	function recordActivity(event: TellegenToolActivityEvent) {
		journal.record(event);
		if (event.type === 'finished') {
			if (event.response.ok && !event.callerCancelled) trackUsage('tools.first_use');
			experiments = journal.records;
		}
		const index = activities.findIndex((activity) => activity.id === event.id);
		activities =
			index === -1
				? [event, ...activities].slice(0, 12)
				: activities.map((activity, activityIndex) => (activityIndex === index ? event : activity));
	}

	function exportJournal() {
		trackUsage('feature.export');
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
		const c = !access.allowed || ctrl.app.studyView ? null : ctrl.activeSolvable;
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
		const exposure = toolExposure(window, PUBLIC_WEBMCP_EXPOSED_TO);
		if (!exposure) {
			registrationError = 'Agent tools are disabled in this frame.';
			return;
		}
		const lifecycle = new AbortController();
		let disposed = false;
		let handle: Awaited<ReturnType<typeof registerDocumentTellegenWebMcp>> | null = null;
		try {
			browser = detectWebMcpBrowser(readBrowserSignals(document, navigator));
		} catch {
			// Reading an optional API can itself require permission.
			browser = { kind: 'blocked' };
			return;
		}
		const adapter = (host = createTellegenWebMcpAdapter(ctrl, planning, workspace, access));
		void registerDocumentTellegenWebMcp(document, adapter, {
			...exposure,
			authorize: access.authorize,
			signal: lifecycle.signal,
			onActivity: recordActivity,
			recordValidatedInput: true,
			// The registration check is for developers: dev builds, or `?debug`.
			debugTool: import.meta.env.DEV || new URL(location.href).searchParams.has('debug'),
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
				if (!supported && browser?.kind === 'ready') browser = { kind: 'blocked' };
				toolNames = [...registered.toolNames];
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
			revokeAll();
			supported = false;
			registrationError = null;
			lifecycle.abort();
			handle?.dispose();
			delete document.documentElement.dataset.webmcp;
		};
	});
</script>

<svelte:window onpagehide={revokeAll} onpopstate={revokeAll} onhashchange={revokeAll} />

<WebMcpActivity
	{access}
	{studyExpanded}
	{closeStudy}
	{supported}
	{registrationError}
	{browser}
	{toolNames}
	unavailableTools={unavailableTools(toolNames)}
	{activities}
	{planning}
	{canUndo}
	{changePlan}
	{experiments}
	{exportJournal}
/>
<AgentRibbon {activities} />
<ReviewDialog {access} />
