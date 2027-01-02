import { untrack } from 'svelte';
import { LocalCase, MulticonductorCase } from '@tellegen/svelte';
import { isDynamicsAttachment, scenarioComparisons } from '@tellegen/svelte/webmcp';
import type { TellegenAuthorizationRequest, ToolPayload } from '@tellegen/webmcp';
import type { CaseAccess } from './case-access.svelte.js';
import type { PlanningActivityStore } from './planning-activity.svelte.js';

type Offer = CaseAccess['offer'];
type Permission = 'modify' | 'export';
type Preview = { title: string; effect: string; details: unknown };
type Restore = {
	label: string;
	current: () => boolean;
	run: (signal: AbortSignal) => void | Promise<void>;
};
type Order = {
	request: TellegenAuthorizationRequest;
	preview: string;
	from: Offer;
	permit: AbortController;
	resolve: (value: AbortSignal | false) => void;
	approved: boolean;
	committed?: symbol;
	restore?: Restore;
};

const studyActions: Record<string, string> = {
	revise_study_goal: 'Revise the saved goal',
	branch_study: 'Create a branch from a saved state',
	compare_study_states: 'Save a state comparison',
	propose_study: 'Find and save a proposal',
	edit_demand: 'Propose changes to saved demand',
	restore_base_case: 'Propose restoring the base case',
	record_study_evidence: 'Append evidence to the saved study'
};

function trusted(event: MouseEvent) {
	return event.isTrusted && navigator.userActivation.isActive && window === window.top;
}

/** A capability permits asking, never executing without confirmation. */
export class OperationReview {
	constructor(
		readonly access: CaseAccess,
		readonly planning: PlanningActivityStore
	) {}

	#permissions = $state.raw({ token: Symbol(), modify: false, export: false });
	// Planning is the only live-case command that can also write a saved
	// document. It needs an independent grant for that exact linked revision.
	readonly linked = $derived.by(() => {
		const { live, revision } = this.access.offer;
		if (!live || !this.enabled('modify')) return null;
		const workspace = this.access.workspace();
		const anchor = workspace.captureCaseEvidence();
		if (
			!anchor ||
			anchor.caseId !== live.id ||
			anchor.caseRevision !== revision ||
			workspace.document?.id !== anchor.studyId ||
			workspace.document.revision !== anchor.revision
		)
			return null;
		return {
			token: Symbol(),
			id: anchor.studyId,
			revision: anchor.revision,
			title: workspace.document.title
		};
	});
	#linkGrant = $state<symbol | null>(null);
	readonly linkedAllowed = $derived(!!this.linked && this.linked.token === this.#linkGrant);
	toggleLinked(token: symbol, event: MouseEvent) {
		if (!this.access.allowed || token !== this.linked?.token || !trusted(event)) return;
		this.cancel();
		this.#linkGrant = this.linkedAllowed ? null : token;
	}
	#order?: Order;
	pending = $state.raw<(Preview & { order: Order }) | null>(null);
	#undo = $state.raw<Restore | null>(null);
	get undoAction() {
		return this.#undo?.current() ? this.#undo : null;
	}

	enabled(key: Permission) {
		return this.#permissions.token === this.access.offer.token && this.#permissions[key];
	}

	set(token: symbol, key: Permission, event: MouseEvent) {
		if (!this.access.allowed || this.access.offer.token !== token || !trusted(event)) return;
		this.cancel();
		this.#permissions = {
			token,
			modify: this.enabled('modify'),
			export: this.enabled('export'),
			[key]: !this.enabled(key)
		};
	}

	revoke() {
		this.#linkGrant = null;
		this.#permissions = { token: Symbol(), modify: false, export: false };
		this.cancel();
	}

	cancel = () => {
		const order = this.#order;
		this.#order = undefined;
		this.pending = null;
		if (order) {
			order.permit.abort();
			order.resolve(false);
		}
	};

	// A commit advances the revision in the same turn as the adapter's
	// synchronous state swap. Only its own matching receipt may cross it.
	check(offer: Offer) {
		// Release closed cases and old data files, including their Undo snapshots.
		if (untrack(() => this.#undo && !this.#undo.current())) this.#undo = null;
		const order = this.#order;
		if (!order || order.from.token === offer.token || order.committed === offer.token) return;
		if (order.approved && !order.committed && this.#studyTransition(order, offer)) return;
		if (
			!order.approved ||
			order.committed ||
			['export_case', 'create_study', 'save_analysis', 'propose_capacity_plan'].includes(
				order.request.toolName
			) ||
			(order.request.toolName === 'import_case' &&
				!isDynamicsAttachment(String(order.request.input.file_name))) ||
			!offer.live ||
			offer.live !== order.from.live
		)
			this.cancel();
	}

	confirm(order: Order, event: MouseEvent) {
		if (order !== this.#order || !trusted(event)) return;
		if (
			order.from.token !== this.access.offer.token ||
			!this.access.allowed ||
			JSON.stringify(this.#preview(order.request)) !== order.preview
		)
			return this.cancel();
		order.approved = true;
		order.restore = this.#settingsUndo(order.request) ?? this.#attachmentUndo(order.request);
		this.pending = null;
		order.resolve(order.permit.signal);
	}

	#preview({ toolName, input }: TellegenAuthorizationRequest): Preview | null {
		const { live, revision, id, study, current } = this.access.offer;
		const ctrl = this.access.ctrl;
		const workspace = this.access.workspace();
		if (study) {
			if (
				!current ||
				workspace.busy ||
				!Object.hasOwn(studyActions, toolName) ||
				input.study_id !== study.studyId ||
				input.expected_revision !== revision
			)
				return null;
			return {
				title: studyActions[toolName],
				effect:
					'Append this operation to saved history in this browser. The previous states remain available. You cannot undo history. Applying a proposal requires a separate user action.',
				details: { analysis: workspace.document?.title, displayed_state: study.id, request: input }
			};
		}
		if (toolName === 'create_study') {
			if (
				!live ||
				live instanceof MulticonductorCase ||
				live.solving ||
				workspace.busy ||
				input.case_id !== id ||
				input.expected_case_revision !== revision
			)
				return null;
			return {
				title: 'Save a new study',
				effect:
					'Save the case, edits, results and geographic layers in this browser. Returning to the live case keeps the saved copy. Delete it in Saved studies.',
				details: input
			};
		}
		if (toolName === 'save_analysis') {
			if (
				!live ||
				workspace.busy ||
				!scenarioComparisons(ctrl).belongsToActiveCase(String(input.job_id))
			)
				return null;
			return {
				title: 'Save comparison results',
				effect:
					'Save the case and selected scenarios in this browser. The record remains until you delete it in Saved studies.',
				details: input
			};
		}
		if (toolName === 'import_case') {
			if (this.access.offer.study || ctrl.app.parsingFile || ctrl.collectionImport.open)
				return null;
			if (isDynamicsAttachment(String(input.file_name))) {
				if (
					!(live instanceof LocalCase) ||
					!live.studyInputJson ||
					live.solving ||
					ctrl.dynamics.running ||
					ctrl.dynamics.modesBusy
				)
					return null;
				const previous = ctrl.dynamics.attachments[live.id];
				return {
					title:
						previous && input.replace_dynamics ? 'Replace dynamic data' : 'Attach dynamic data',
					effect:
						'Attach this text to the displayed case. Loading clears previously computed modes, even on failure. Undo restores the attachment only.',
					details: { previous_file: previous?.fileName, request: input }
				};
			}
			return {
				title: 'Open a new case',
				effect:
					'Open this file in the browser and switch to it. The agent receives its new ID. You must grant access separately to share its contents.',
				details: input
			};
		}
		const setting = toolName === 'update_settings' || toolName === 'reset_settings';
		if (setting && input.scope === 'display') {
			const prefs = ctrl.app.preferences;
			const patch = input.patch as Record<string, unknown> | undefined;
			// Keep access, analytics, experiments and the visibility of the
			// permission controls outside the agent's display preferences.
			if (
				!live ||
				input.settings_revision !== prefs.revision ||
				!patch ||
				!Object.keys(patch).every((key) => ['theme', 'coloring', 'busSizing'].includes(key))
			)
				return null;
			return {
				title: 'Change display preferences',
				effect: 'These choices apply to all cases and persist in this browser.',
				details: { current: prefs.inspect(), changes: patch }
			};
		}
		if (toolName === 'control_comparison' && input.action === 'cancel') {
			const service = scenarioComparisons(this.access.ctrl);
			if (
				!service.belongsToActiveCase(String(input.job_id)) ||
				(input.case_id !== undefined && input.case_id !== id) ||
				(input.expected_revision !== undefined && input.expected_revision !== revision)
			)
				return null;
			return {
				title: 'Stop this comparison',
				effect: 'Completed trials remain available. You will need to restart unfinished trials.',
				details: input
			};
		}
		if (!live || input.case_id !== id || input.expected_revision !== revision) return null;
		if (setting || toolName === 'run_calculation' || toolName === 'solve_multiconductor_pf') {
			if (
				live.solving ||
				(toolName !== 'solve_multiconductor_pf' &&
					input.settings_revision !== live.settings.revision)
			)
				return null;
			const current = ctrl.inspectSettings(live);
			return {
				title: setting ? 'Change calculation settings' : 'Run calculation',
				effect: setting
					? toolName === 'reset_settings'
						? 'Restore the input defaults for the next run.'
						: 'Update the settings for the next run. The existing result stays on screen.'
					: 'Replace the displayed result. Undo cannot recover the previous result.',
				details: {
					calculation: current.calculation,
					selected: current.selected,
					input_defaults: current.baseline,
					request: input
				}
			};
		}
		const offsets =
			'Demand changes use MW. Rating changes use MW in DC OPF and MVA in AC OPF and SOCWR.';
		switch (toolName) {
			case 'propose_capacity_plan':
				if (!this.linkedAllowed || this.linked?.id !== input.study_id || workspace.busy)
					return null;
				return {
					title: 'Plan with a linked saved study',
					effect:
						'Use this linked state, revise its goal if necessary and save the planning results. The history cannot be undone. Applying line changes is a separate action.',
					details: { linked_analysis: this.linked, request: input }
				};
			case 'simulate_dynamics':
				if (
					!(live instanceof LocalCase) ||
					!ctrl.app.dynamicsEnabled ||
					ctrl.dynamics.attachments[live.id]?.status !== 'ready'
				)
					return null;
				return {
					title: 'Run dynamics simulation',
					effect:
						'Add this run to the browser history. A new run may displace an older one and cannot be undone.',
					details: { dynamic_file: ctrl.dynamics.attachments[live.id].fileName, request: input }
				};
			case 'simulate_distribution_time':
				if (
					!(live instanceof MulticonductorCase) ||
					!ctrl.app.preferences.experimental ||
					!live.time.source ||
					live.time.phase !== 'idle' ||
					live.solving
				)
					return null;
				return {
					title: 'Run time simulation',
					effect:
						'Run the time study of this case. It goes on from a shortened run, and replaces a finished one. Undo cannot recover the previous results.',
					details: { script: live.time.source.main, request: input }
				};
			case 'export_case':
				return {
					title: 'Download this case',
					effect:
						'The file includes the network and its current edits. Revoking access cannot recall the download.',
					details: { format: input.format }
				};
			case 'update_case':
				return {
					title: 'Apply case edits',
					effect:
						(input.mode === 'increment'
							? 'Add these changes to the current offsets. '
							: 'Set these offsets from the base case. ') + offsets,
					details: input
				};
			case 'reset_case':
				if (live instanceof MulticonductorCase) return null;
				return {
					title: 'Clear case edits',
					effect: 'Remove all listed offsets and recalculate. ' + offsets,
					details: { demand: live.deltas, ratings: live.ratings, formulation: live.formulation }
				};
			case 'apply_capacity_plan': {
				const proposal = this.planning.proposal;
				if (!proposal || proposal.proposalId !== input.proposal_id) return null;
				if (proposal.study) {
					const binding = proposal.study;
					if (
						!this.linkedAllowed ||
						this.linked?.id !== binding.studyId ||
						this.linked.revision !== binding.revision ||
						workspace.busy ||
						!workspace.capacityCurrent(binding)
					)
						return null;
					return {
						title: 'Apply a linked capacity plan',
						effect:
							'Increase the listed line ratings in MW, recalculate and mark the saved plan applied. Undo restores only the live case. The saved record persists.',
						details: { linked_analysis: this.linked, changes: proposal.changes }
					};
				}
				return {
					title: 'Apply capacity plan',
					effect: 'Increase each listed line rating by the proposed MW and recalculate.',
					details: proposal.changes
				};
			}
			case 'control_comparison': {
				const undo = input.action === 'undo';
				const changes = scenarioComparisons(this.access.ctrl).previewChange(
					String(input.job_id),
					undo ? undefined : String(input.scenario_id)
				);
				if (!changes) return null;
				return {
					title: undo ? 'Undo case changes' : 'Apply scenario',
					effect: 'Replace all offsets with these values by equipment number. ' + offsets,
					details: changes
				};
			}
			default:
				return null;
		}
	}

	start(request: TellegenAuthorizationRequest) {
		if (this.#order || !this.enabled(request.toolName === 'export_case' ? 'export' : 'modify'))
			return false;
		const preview = this.#preview(request);
		if (!preview) return false;
		const frozen = JSON.stringify(preview);
		return new Promise<AbortSignal | false>((resolve) => {
			const order: Order = {
				request,
				preview: frozen,
				from: this.access.offer,
				permit: new AbortController(),
				approved: false,
				resolve
			};
			this.#order = order;
			this.pending = { ...JSON.parse(frozen), order };
			request.signal.addEventListener(
				'abort',
				() => {
					if (this.#order === order) this.cancel();
				},
				{ once: true }
			);
		});
	}

	#studyTransition(order: Order, offer: Offer) {
		const { study } = offer;
		if (!study) return false;
		const previous = order.from.study;
		if (previous) {
			// The document is saved before the projected map view is replaced.
			const d = this.access.workspace().document;
			return (
				study.studyId === previous.studyId &&
				d?.id === previous.studyId &&
				d.revision > previous.revision &&
				(study === previous || (offer.current && study.revision === d.revision))
			);
		}
		if (
			order.request.toolName !== 'create_study' ||
			study.caseId !== order.from.id ||
			!offer.current
		)
			return false;
		const anchor = this.access.workspace().captureCaseEvidence();
		return anchor?.studyId === study.studyId && anchor.caseRevision === order.from.revision;
	}

	recordStudy(signal: AbortSignal, result: ToolPayload) {
		const order = this.#order;
		const offer = this.access.offer;
		if (
			order?.request.signal !== signal ||
			!order.approved ||
			!offer.current ||
			!this.#studyTransition(order, offer) ||
			offer.study?.studyId !== result.id ||
			offer.revision !== result.revision
		)
			return;
		order.committed = offer.token;
		if (order.request.toolName === 'create_study') {
			const token = offer.token;
			this.#undo = {
				label: 'Return to live case and keep saved copy',
				current: () => this.access.offer.token === token,
				run: () => this.access.workspace().closeView()
			};
		}
	}

	recordImport(signal: AbortSignal, c: LocalCase | MulticonductorCase) {
		const order = this.#order;
		const { offer, ctrl } = this.access;
		if (order?.request.signal !== signal || !order.approved || offer.live !== c) return;
		order.committed = offer.token;
		const generation = c.revisionGeneration;
		const settings = c.settings.revision;
		const view = c.view;
		const diagram = c instanceof LocalCase && c.diagram;
		const substations = c instanceof LocalCase && c.substations;
		const snapshot = c instanceof MulticonductorCase && c.mcSnapshot;
		// The initial solve may finish after the import returns. Keep the
		// close action until the first user change or switch away.
		this.#undo = {
			label: 'Close imported case',
			current: () =>
				this.access.offer.live === c &&
				c.revisionGeneration === generation &&
				c.settings.revision === settings &&
				c.view === view &&
				(c instanceof LocalCase
					? c.diagram === diagram &&
						c.substations === substations &&
						!c.perturbed &&
						!ctrl.dynamics.attachments[c.id]
					: c.mcSnapshot === snapshot),
			run: () => (c instanceof LocalCase ? ctrl.removeLocalCase(c) : ctrl.removeMultiCase(c))
		};
	}

	#attachmentUndo({ toolName, input }: TellegenAuthorizationRequest): Restore | undefined {
		const { live } = this.access.offer;
		if (
			toolName !== 'import_case' ||
			!isDynamicsAttachment(String(input.file_name)) ||
			!(live instanceof LocalCase)
		)
			return;
		const dyn = this.access.ctrl.dynamics;
		const previous = dyn.attachments[live.id];
		return {
			label: 'Undo dynamic data change',
			current: () =>
				!dyn.running &&
				!dyn.modesBusy &&
				(!!previous || !dyn.runs.some((r) => r.localId === live.id)),
			run: async () => {
				if (previous)
					await dyn.attach(
						live,
						previous.fileName,
						previous.text,
						previous.demo,
						previous.synthetic
					);
				else dyn.forget(live.id);
			}
		};
	}

	#settingsUndo({ toolName, input }: TellegenAuthorizationRequest): Restore | undefined {
		if (toolName !== 'update_settings' && toolName !== 'reset_settings') return;
		const { live } = this.access.offer;
		if (!live) return;
		const label = 'Undo settings change';
		if (input.scope === 'display') {
			const { app } = this.access.ctrl;
			const previous = app.preferences.inspect();
			const mode = app.displayMode;
			return {
				label,
				current: () => app.preferences.revision === Number(input.settings_revision) + 1,
				run: () => {
					app.preferences.update(previous);
					app.displayMode = mode;
				}
			};
		}
		const { settings } = live;
		const { calculation, options, resolved } = settings;
		const mc = live instanceof MulticonductorCase && { ...live.mcOptions };
		return {
			label,
			current: () => !live.solving && settings.revision === Number(input.settings_revision) + 1,
			run: () => {
				Object.assign(settings, { calculation, options, resolved });
				if (mc && live instanceof MulticonductorCase) live.mcOptions = mc;
				settings.revision++;
			}
		};
	}

	record(signal: AbortSignal, result: ToolPayload) {
		const order = this.#order;
		const offer = this.access.offer;
		if (
			order?.request.signal !== signal ||
			!order.approved ||
			order.from.live !== offer.live ||
			(result.revision !== offer.revision && result.scope !== 'display')
		)
			return;
		order.committed = offer.token;
		const { toolName, input } = order.request;
		const job =
			input.action === 'apply' && toolName === 'control_comparison'
				? input.job_id
				: result.undo_job_id;
		if (typeof job === 'string' && toolName !== 'apply_capacity_plan')
			order.restore = {
				label: 'Undo agent edit',
				current: () => true,
				run: (signal) => scenarioComparisons(this.access.ctrl).undo(job, signal)
			};
		const restore = order.restore;
		const token = offer.token;
		if (restore)
			this.#undo = {
				...restore,
				current: () => this.access.offer.token === token && restore.current()
			};
	}

	finish(request: TellegenAuthorizationRequest) {
		const order = this.#order;
		if (!order || order.request.signal !== request.signal || !order.approved) return false;
		this.#order = undefined;
		const current = this.access.offer.token;
		return (current === order.from.token || current === order.committed) && order.permit.signal;
	}

	async undo(action: Restore, event: MouseEvent) {
		if (!trusted(event) || action !== this.undoAction) return;
		await action.run(this.access.authority.signal);
		if (this.#undo === action) this.#undo = null;
	}
}
