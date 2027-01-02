import { createSubscriber } from 'svelte/reactivity';
import {
	LocalCase,
	MulticonductorCase,
	type Controller,
	type SolvableCase
} from '@tellegen/svelte';
import { caseRevision, scenarioComparisons } from '@tellegen/svelte/webmcp';
import { WATER_TOOL_NAMES, type TellegenAuthorizationRequest } from '@tellegen/webmcp';
import type { StudyWorkspace } from '../studies/workspace.svelte.js';
import type { PlanningActivityStore } from './planning-activity.svelte.js';
import { OperationReview } from './operation-review.svelte.js';
import { isGeneratedGrid } from '../generated-grid.js';
import { contingencyAttachment } from '../contingency/input.svelte.js';

type Summary = import('@tellegen/engine').CaseSummary;
type Live = SolvableCase | MulticonductorCase;
type Selection = { call: AbortSignal; start: symbol; target: string; permit: AbortController };

const reads = new Set([
	'inspect_webmcp_registration',
	'inspect_case',
	'list_cases',
	'query_network',
	'query_distribution_time',
	'inspect_settings',
	'focus_network',
	'analyze_sensitivity',
	'screen_contingencies',
	'inspect_contingency',
	'preview_case_update',
	'compare_scenarios',
	'scenario_results',
	'diagnose_scenario',
	'propose_capacity_plan',
	'inspect_study'
]);

/** Each controller owns its offer. No IDs, grants or receipts go to browser storage. */
export class CaseAccess {
	readonly review: OperationReview;
	constructor(
		readonly ctrl: Controller,
		readonly workspace: () => StudyWorkspace,
		planning: PlanningActivityStore
	) {
		this.review = new OperationReview(this, planning);
	}

	// Ignore comparison progress updates. Only a newly submitted user
	// scenario should end the grant for the example it belongs to.
	#subscribe = createSubscriber((update) => scenarioComparisons(this.ctrl).subscribe(update));
	#manualRuns = $derived.by(() => {
		this.#subscribe();
		const c = this.ctrl.activeSolvable;
		return c ? scenarioComparisons(this.ctrl).manualRuns(c) : 0;
	});

	#example(c: Live): boolean {
		if (c instanceof MulticonductorCase) {
			return (
				c.hosted &&
				this.ctrl.app.mapPrivacy.isExampleGeometry(c) &&
				!c.mcEditRevision &&
				!c.mcLoadEdits.length &&
				!c.settings.revision
			);
		}
		if (contingencyAttachment(c)) return false;
		// Diagnosis can include an uncommitted edit even when the last solution
		// and its revision are unchanged.
		if (c.failedCalculation && c.settings.failedAttempt) return false;
		if (c instanceof LocalCase) {
			if (
				isGeneratedGrid(c) ||
				!this.ctrl.app.mapPrivacy.isExampleGeometry(c) ||
				c.diagram ||
				c.substations ||
				this.ctrl.dynamics.attachments[c.id]
			)
				return false;
		} else if (!this.ctrl.isBackendCase(c)) return false;
		const manual =
			c === this.ctrl.activeSolvable
				? this.#manualRuns
				: scenarioComparisons(this.ctrl).manualRuns(c);
		return !manual && !c.revisionGeneration && !c.settings.revision && !c.perturbed;
	}

	// Changing a different entry in the case list does not change the subject.
	#live = $derived.by(() => {
		const { app } = this.ctrl;
		return app.activeMulti ?? app.activeLocal ?? app.active;
	});

	// Reading a hosted example fetches its input on demand. Filling that cache
	// must neither revoke an in-flight read nor forget a user's explicit denial.
	// Only a change in the resulting revision invalidates the offer here.
	#liveRevision = $derived.by(() => {
		const live = this.#live;
		return live instanceof MulticonductorCase
			? 'mc:' + live.id + ':' + live.revisionGeneration
			: live && caseRevision(live);
	});

	// Object identity distinguishes reopenings, including a saved view that
	// has the same ID as a public example. A switch back gets a new token.
	readonly offer = $derived.by(() => {
		const { app } = this.ctrl;
		const token = Symbol();
		const study = app.studyView;
		if (study) {
			const current = this.workspace().document;
			return {
				token,
				study,
				live: null,
				id: study.caseId,
				revision: study.revision,
				example: false,
				current: current?.id === study.studyId && current.revision === study.revision
			};
		}
		const live = this.#live;
		if (live && !(live instanceof MulticonductorCase)) {
			// Replacing files always ends the old grant, even for an already private case.
			void contingencyAttachment(live);
			void live.settings.failedAttempt;
			void this.#manualRuns;
		}
		if (live instanceof LocalCase) {
			void live.view;
			void live.diagram;
			void live.substations;
			void live.studyInputJson;
			void this.ctrl.dynamics.attachments[live.id];
		} else if (live instanceof MulticonductorCase) {
			void app.mapPrivacy.isExampleGeometry(live);
			void live.view;
			void live.mcLoadEdits;
			void live.settings.revision;
			void live.mcSnapshot;
		}
		return {
			token,
			live,
			study: null,
			id: live?.id,
			revision: this.#liveRevision,
			example: !!live && this.#example(live),
			current: true
		};
	});

	// A grant expires on any revision. A denial lasts through the current
	// opening, including a first solution that arrives after revocation.
	#opening = $derived.by(() => {
		void (this.ctrl.app.studyView ?? this.#live);
		return Symbol();
	});
	#decision = $state.raw<{ grant: symbol } | { denial: symbol } | null>(null);
	readonly allowed = $derived.by(() => {
		const offer = this.offer;
		if (!offer.current) return false;
		const decision = this.#decision;
		if (decision && 'denial' in decision && decision.denial === this.#opening) return false;
		if (decision && 'grant' in decision && decision.grant === offer.token) return true;
		return offer.example || (!offer.live && !offer.study);
	});
	readonly authority = $derived.by(() => {
		void this.offer;
		void this.#decision;
		return new AbortController();
	});

	#selection?: Selection;

	#stopSelection() {
		this.#selection?.permit.abort();
		this.#selection = undefined;
	}

	setRead(token: symbol, read: boolean, event?: MouseEvent) {
		if (token !== this.offer.token) return;
		if (read && (!event?.isTrusted || !navigator.userActivation.isActive || window !== window.top))
			return;
		this.#stopSelection();
		this.review.revoke();
		this.authority.abort();
		this.#decision = read ? { grant: token } : { denial: this.#opening };
	}

	revoke = () => this.setRead(this.offer.token, false);

	// Expire in-flight calls on every identity or revision change. Selection
	// may cross once, and only to its named public target.
	watch() {
		const authority = this.authority;
		this.review.check(this.offer);
		const selection = this.#selection;
		if (selection && !this.#validDestination(selection)) this.#stopSelection();
		return () => authority.abort();
	}

	visible = (c: Live | Summary) =>
		'settings' in c
			? (this.allowed && this.offer.live === c) || this.#example(c)
			: this.ctrl.app.hostedDistributionCases.includes(c);

	#validDestination(selection: Selection) {
		return (
			selection.start === this.offer.token ||
			(this.offer.example && this.offer.id === selection.target)
		);
	}

	#select({ input, phase, signal }: TellegenAuthorizationRequest) {
		if (phase === 'start') {
			const target = String(input.case_id);
			const { app } = this.ctrl;
			const candidate =
				app.byId(target) ??
				app.multiCases.find((c) => c.id === target) ??
				app.localCases.find((c) => c.id === target);
			if (
				candidate
					? !this.visible(candidate)
					: !app.hostedDistributionCases.some((c) => c.id === target)
			)
				return false;
			this.#stopSelection();
			this.#selection = {
				call: signal,
				start: this.offer.token,
				target,
				permit: new AbortController()
			};
		}
		const selection = this.#selection;
		return (
			selection?.call === signal && this.#validDestination(selection) && selection.permit.signal
		);
	}

	authorize = (request: TellegenAuthorizationRequest) => {
		const { input, toolName } = request;
		if (WATER_TOOL_NAMES.includes(toolName)) {
			// Water actions have their own review and undo in the water panel.
			// The SDK checks this same grant before execution and before delivery.
			const { activeWater, studyView } = this.ctrl.app;
			if (
				!activeWater ||
				studyView ||
				(input.case_id !== undefined && input.case_id !== activeWater.id)
			)
				return false;
			return activeWater.tools.signal ?? false;
		}
		const write =
			(toolName !== 'select_case' && !reads.has(toolName)) ||
			(toolName === 'propose_capacity_plan' && input.study_id !== undefined);
		if (write && request.phase === 'finish') return this.review.finish(request);
		if (!this.allowed) return false;
		if (write) return this.review.start(request);
		const { study, current, id } = this.offer;
		if (toolName === 'select_case') return this.#select(request);
		if (!reads.has(toolName) || (input.case_id !== undefined && input.case_id !== id)) return false;
		if (toolName === 'inspect_study') {
			// The unscoped adapter can enumerate saved documents or open one
			// by ID. Only the currently displayed Study is in this grant.
			if (!study || !current || (input.study_id !== undefined && input.study_id !== study.studyId))
				return false;
		} else if (input.study_id !== undefined) return false;
		if (
			study &&
			[
				'diagnose_scenario',
				'compare_scenarios',
				'propose_capacity_plan',
				'screen_contingencies',
				'inspect_contingency'
			].includes(toolName)
		)
			return false;
		if (input.job_id !== undefined) {
			const jobs = scenarioComparisons(this.ctrl);
			const job = String(input.job_id);
			if (
				!jobs.belongsToActiveCase(job) &&
				!(toolName === 'scenario_results' && jobs.belongsToActiveCase(job, true))
			)
				return false;
		}
		return this.authority.signal;
	};
}
