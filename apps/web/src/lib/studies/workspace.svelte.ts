import {
	IndexedDbStudyStore,
	replayMcStudy,
	studyDiagnostics,
	type McStudySnapshot,
	StudyDocumentController,
	type CreateStudy,
	type StudyBundle,
	type StudyOperation,
	type StudyOperationResult,
	type Comparison,
	type StudyView
} from '@tellegen/engine';
import {
	capacityGoal,
	capacityOutcome,
	sameCapacityDefinition,
	type CapacityStudyBinding
} from './capacity-compat.js';
import { downloadText, errorEntry, errorText, errorTitle, solutionLabel } from '@tellegen/svelte';
import type { CapacityPlanSpecJson, Controller } from '@tellegen/svelte';
import { caseRevision } from '../webmcp/tellegen-adapter.js';
import type { GoalNetwork } from './goal-form.js';

import { scenarioComparisons, type CaseEvidenceContext } from '@tellegen/svelte/webmcp';

type StudyUpdate = 'create' | 'open' | 'edit';

export type GoalDraft = Omit<
	CreateStudy,
	'input' | 'base_input' | 'id' | 'solution' | 'view' | 'display'
>;

function withSavedEntry<T extends { id: string }>(entries: T[], entry: T): T[] {
	const index = entries.findIndex(({ id }) => id === entry.id);
	return index < 0 ? [...entries, entry] : entries.with(index, entry);
}

/** One workspace session shared by browser controls and WebMCP. */
export class StudyWorkspace {
	bundle = $state.raw<StudyBundle | null>(null);
	comparison = $state.raw<Comparison | null>(null);
	saved = $state.raw<Array<{ id: string; title: string; revision: number }>>([]);
	mcSaved = $state.raw<Array<{ id: string; title: string }>>([]);
	savedComparisons = $state.raw<Array<{ id: string; title: string; revision: number }>>([]);
	// A saved comparison can be opened over a feeder until navigation requests its results again.
	openComparison = $derived.by<
		| (NonNullable<Awaited<ReturnType<IndexedDbStudyStore['loadComparison']>>> & { id: string })
		| null
	>(() => {
		void this.grid.app.distributionViewSeq;
		return null;
	});
	busy = $state(false);
	error = $state<string | null>(null);
	storageError = $state<string | null>(null);
	network = $state.raw<GoalNetwork | null>(null);
	#baseBuses: GoalNetwork['buses'] = [];
	#controller: StudyDocumentController | null = null;
	#store: IndexedDbStudyStore | null = null;
	#listRequest = 0;
	#cancel: AbortController | null = null;
	#feederViewAtOperationStart = 0;
	#geometry = new Map<string, Awaited<ReturnType<Controller['projectStudyInput']>>>();
	#caseAnchor: { caseId: string; revision: string; state: string } | null = null;

	#disposed = false;

	constructor(readonly grid: Controller) {}
	#setController(next: StudyDocumentController | null) {
		this.#controller?.close();
		if (this.#disposed && next) {
			next.close();
			throw new DOMException('Study workspace closed', 'AbortError');
		}
		this.#controller = next;
		if (next) this.openComparison = null;
	}
	downloadDiagnostics() {
		const report = {
			format: 'tellegen.analysis-diagnostics',
			written_at: new Date().toISOString(),
			timings: studyDiagnostics(),
			comparison: scenarioComparisons(this.grid).diagnostics(),
			entries: this.grid.app.log
				.toJSON()
				.entries.filter(
					(entry) =>
						entry.stage === 'Analysis' ||
						entry.stage === 'Solve' ||
						entry.details?.failure ||
						entry.details?.study_stage ||
						typeof entry.details?.operation === 'string'
				)
				.map(({ stage, code, buses, details, count, first, last }) => ({
					stage,
					code,
					buses,
					count,
					first,
					last,
					operation: details?.operation,
					failure: details?.failure,
					study_stage: details?.study_stage,
					duration_ms: details?.duration_ms,
					required_bytes: details?.required_bytes,
					limit_bytes: details?.limit_bytes,
					quota_bytes: details?.quota_bytes,
					used_bytes: details?.used_bytes
				}))
		};
		downloadText(
			JSON.stringify(report, null, 2),
			'tellegen-analysis-diagnostics.json',
			'application/json'
		);
	}
	/** Show an error here and in the app's toast and Log, under `title`. */
	#fail(error: unknown, title: string, message = errorText(error)) {
		this.error = message;
		const entry = errorEntry(error, { title, message, stage: 'Analysis' });
		this.grid.app.log.notify(entry);
	}
	get store(): IndexedDbStudyStore {
		return (this.#store ??= new IndexedDbStudyStore());
	}
	get document() {
		return this.bundle?.document ?? null;
	}
	// Keep only the label from the inspected view. Switching to the live
	// case must not replace a saved result's warning with the live verdict.
	#result = $state.raw<{ view: string; label: string } | null>(null);
	get inspectedResult() {
		const d = this.document;
		const state = d?.inspected_state ? d.states[d.inspected_state] : null;
		if (!state?.solution) return 'Not solved';
		return this.#result && this.#result.view === state.view ? this.#result.label : 'Result saved';
	}
	#clearNetworks() {
		this.#result = null;
		this.network = null;
		this.#baseBuses = [];
	}
	#syncDocument() {
		const previous = this.document;
		this.bundle = this.#controller!.bundle;
		const { id, title, revision, inspected_state, base_input, display } = this.bundle.document;
		if (
			!previous ||
			previous.id !== id ||
			previous.inspected_state !== inspected_state ||
			previous.base_input !== base_input ||
			previous.display?.geography !== display?.geography
		)
			this.#clearNetworks();
		this.saved = withSavedEntry(this.saved, { id, title, revision });
	}
	get goal() {
		const d = this.document;
		return d?.active_goal ? d.goals[d.active_goal] : null;
	}

	get activeMcDocument(): McStudySnapshot | null {
		return this.grid.app.activeMulti?.mcSnapshot ?? null;
	}
	async refreshSavedList() {
		const request = ++this.#listRequest;
		const results = await Promise.allSettled([
			this.store.list(),
			this.store.listDistribution(),
			this.store.listComparisons()
		]);
		if (request !== this.#listRequest) return;
		const [saved, distribution, comparisons] = results;
		if (saved.status === 'fulfilled') this.saved = saved.value;
		if (distribution.status === 'fulfilled')
			this.mcSaved = distribution.value.map(({ id, title }) => ({ id, title }));
		if (comparisons.status === 'fulfilled') this.savedComparisons = comparisons.value;
		const failure = results.find((result) => result.status === 'rejected');
		this.storageError = failure ? errorText(failure.reason) : null;
	}
	async saveComparison(title: string, job: string, selected: string[], signal?: AbortSignal) {
		return this.#run(
			async (saving) => {
				saving.throwIfAborted();
				const archive = await scenarioComparisons(this.grid).archive(job, selected);
				const id = await this.store.saveComparison(title, archive, saving);
				this.savedComparisons = withSavedEntry(this.savedComparisons, {
					id,
					title: title.trim(),
					revision: 0
				});
				await this.refreshSavedList();
				return id;
			},
			signal,
			'study.save'
		);
	}
	async showComparison(id: string) {
		return this.#run(
			async () => {
				const feederView = this.grid.app.distributionViewSeq;
				const saved = await this.store.loadComparison(id);
				if (!saved) throw new Error('This comparison is no longer saved');
				if (feederView !== this.grid.app.distributionViewSeq) return;
				this.openComparison = { ...saved, id };
				this.closeView();
			},
			undefined,
			'study.open'
		);
	}
	async manageComparison(id: string, title?: string) {
		return this.#run(async () => {
			if (title === undefined) {
				await this.store.delete(id, 'comparison');
				this.savedComparisons = this.savedComparisons.filter((entry) => entry.id !== id);
				if (this.openComparison?.id === id) this.openComparison = null;
			} else {
				await this.store.rename(id, title, 'comparison');
				this.savedComparisons = this.savedComparisons.map((entry) =>
					entry.id === id ? { ...entry, title: title.trim(), revision: entry.revision + 1 } : entry
				);
			}
			await this.refreshSavedList();
		});
	}
	async saveMulti() {
		return this.#run(
			async () => {
				const c = this.grid.app.activeMulti;
				if (!c?.result || c.solving) throw new Error('Run power flow first');
				const snapshot = await this.grid.snapshotMultiCase(c);
				const stored = await this.store.loadDistribution(snapshot.id);
				if (stored && JSON.stringify(stored) !== JSON.stringify(snapshot))
					throw new Error('Already saved');
				if (!stored) await this.store.saveDistribution(snapshot);
				if (c.mcSnapshot === snapshot) c.mcSavedAt = new Date().toISOString();
				this.mcSaved = withSavedEntry(this.mcSaved, { id: snapshot.id, title: snapshot.title });
				await this.refreshSavedList();
				return snapshot;
			},
			undefined,
			'study.save'
		);
	}
	async #showMulti(snapshot: McStudySnapshot) {
		await this.grid.restoreMultiSnapshot(snapshot);
		this.openComparison = null;
		this.comparison = null;
	}
	async openMulti(id: string) {
		return this.#run(
			async () => {
				const stored = await this.store.loadDistribution(id);
				if (!stored) throw new Error('Saved distribution power flow was not found');
				await this.#showMulti(await replayMcStudy(JSON.stringify(stored)));
			},
			undefined,
			'study.open'
		);
	}
	async exportMulti(): Promise<string> {
		const c = this.grid.app.activeMulti;
		if (!c?.result || c.solving) throw new Error('Run power flow first');
		const snapshot = await this.grid.snapshotMultiCase(c);
		// Keep large distribution snapshots below the replay input limit.
		return JSON.stringify(snapshot);
	}
	async importMulti(text: string) {
		return this.#run(
			async () => {
				const snapshot = await replayMcStudy(text);
				if (await this.store.loadDistribution(snapshot.id)) throw new Error('Already saved');
				await this.store.saveDistribution(snapshot);
				this.mcSaved = withSavedEntry(this.mcSaved, { id: snapshot.id, title: snapshot.title });
				await this.refreshSavedList();
				await this.#showMulti(snapshot);
			},
			undefined,
			'study.import'
		);
	}
	async renameSaved(id: string, title: string, distribution = false) {
		return this.#run(async () => {
			await this.store.rename(id, title, distribution ? 'distribution' : 'study');
			const name = title.trim();
			if (distribution) this.mcSaved = withSavedEntry(this.mcSaved, { id, title: name });
			else
				this.saved = this.saved.map((entry) =>
					entry.id === id ? { ...entry, title: name, revision: entry.revision + 1 } : entry
				);
			if (!distribution && this.document?.id === id) {
				this.#setController(await StudyDocumentController.open(id, this.store));
				this.#syncDocument();
			}
			for (const c of this.grid.app.multiCases)
				if (distribution && c.mcSnapshot?.id === id) {
					c.mcSnapshot = { ...c.mcSnapshot, title: name };
				}
			await this.refreshSavedList();
		});
	}
	async deleteSaved(id: string, distribution = false) {
		return this.#run(async () => {
			await this.store.delete(id, distribution ? 'distribution' : 'study');
			if (distribution) this.mcSaved = this.mcSaved.filter((entry) => entry.id !== id);
			else this.saved = this.saved.filter((entry) => entry.id !== id);
			if (!distribution && this.document?.id === id) {
				this.#setController(null);
				this.bundle = null;
				this.comparison = null;
				this.closeView();
			}
			for (const c of this.grid.app.multiCases)
				if (distribution && c.mcSnapshot?.id === id) c.mcSavedAt = null;
			await this.refreshSavedList();
		});
	}
	async #run<T>(
		run: (signal: AbortSignal) => Promise<T>,
		signal?: AbortSignal,
		event = 'study.operation',
		context: { operation?: string } = {}
	): Promise<T> {
		if (this.busy) throw new Error('Busy');
		const started = performance.now();
		this.#feederViewAtOperationStart = this.grid.app.distributionViewSeq;
		this.busy = true;
		this.error = null;
		const abort = new AbortController();
		this.#cancel = abort;
		const cancel = () => abort.abort(signal?.reason);
		if (signal?.aborted) cancel();
		else signal?.addEventListener('abort', cancel, { once: true });
		try {
			return await run(abort.signal);
		} catch (error) {
			if (!abort.signal.aborted) {
				const operation = context.operation ?? event;
				const fallback =
					(
						{
							'study.save': 'Could not save the study',
							'study.open': 'Could not open the study',
							'study.import': 'Could not import the study',
							'study.operation': 'Could not update the study'
						} as Record<string, string>
					)[operation] ?? `Could not complete ${operation.replaceAll('_', ' ')}`;
				const stage =
					error && typeof error === 'object' && 'stage' in error ? String(error.stage) : 'Analysis';
				const detail =
					error &&
					typeof error === 'object' &&
					'details' in error &&
					error.details &&
					typeof error.details === 'object'
						? error.details
						: {};
				const entry = errorEntry(error, { title: errorTitle(error, fallback), stage });
				this.error = entry.message;
				this.grid.app.log.notify({
					...entry,
					details: {
						...entry.details,
						...detail,
						operation,
						duration_ms: performance.now() - started
					}
				});
			}
			throw error;
		} finally {
			signal?.removeEventListener('abort', cancel);
			this.busy = false;
			this.#cancel = null;
		}
	}
	cancel() {
		this.#cancel?.abort(new DOMException('Study operation cancelled', 'AbortError'));
	}
	async create(
		draft: GoalDraft,
		caseId: string,
		expectedCaseRevision: string,
		signal?: AbortSignal,
		show = true
	) {
		return this.#run(
			async (abort) => {
				const c = this.grid.activeSolvable;
				if (!c || c.id !== caseId || caseRevision(c) !== expectedCaseRevision || c.solving)
					throw new Error('Case changed, retry');
				const base_input = await this.grid.ensureStudyInputJson(c);
				if (!base_input) throw new Error('The case input is unavailable.');
				const captured = await this.grid.captureSavedCase(c);
				const geometry = c.network;
				const display = geometry
					? {
							case_id: c.id,
							camera:
								geometry.coordinate_space === 'diagram'
									? null
									: await this.grid.app.captureCamera(abort),
							diagram_camera:
								geometry.coordinate_space === 'diagram' &&
								this.grid.app.diagramCamera?.caseId === c.id
									? {
											center: this.grid.app.diagramCamera.center,
											scale: this.grid.app.diagramCamera.scale
										}
									: null,
							layers:
								'diagram' in c && c.diagram
									? [c.diagram.layer, ...(await this.grid.caseGeographyLayers(c))]
									: [],
							geo_layer: this.grid.caseDisplayLayer(c)
						}
					: undefined;
				abort.throwIfAborted();
				if (
					this.grid.activeSolvable !== c ||
					c.studyInputJson !== base_input ||
					caseRevision(c) !== expectedCaseRevision
				)
					throw new Error('Case changed, retry');
				const controller = await StudyDocumentController.create(
					{
						...draft,
						...captured,
						id: crypto.randomUUID(),
						base_input,
						display,
						model_details: c.network?.model_details
					},
					this.store,
					undefined,
					abort
				);
				this.#setController(controller);
				this.#caseAnchor = {
					caseId,
					revision: expectedCaseRevision,
					state: controller.bundle.document.applied_state!
				};
				this.comparison = null;
				await this.#refreshAfterSave('create', show);
				return this.summary();
			},
			signal,
			'study.save'
		);
	}
	async open(id: string) {
		return this.#run(
			async () => {
				this.#setController(await StudyDocumentController.open(id, this.store));
				this.#caseAnchor = null;
				this.comparison = null;
				await this.#refreshAfterSave('open');
			},
			undefined,
			'study.open'
		);
	}
	async import(text: string) {
		return this.#run(
			async () => {
				const imported: unknown = JSON.parse(text);
				if (imported && typeof imported === 'object' && 'document' in imported) {
					const document = imported.document;
					if (
						document &&
						typeof document === 'object' &&
						'id' in document &&
						typeof document.id === 'string' &&
						(await this.store.load(document.id))
					) {
						throw new Error('Already saved');
					}
				}
				this.#setController(await StudyDocumentController.import(text, this.store));
				this.#caseAnchor = null;
				this.comparison = null;
				await this.#refreshAfterSave('open');
			},
			undefined,
			'study.import'
		);
	}
	exportBlob(): Blob {
		if (!this.#controller) throw new Error('No Study is open');
		const output = this.#controller.exportBlob();
		return output;
	}
	closeView() {
		this.grid.app.studyView = null;
	}
	async showView() {
		await this.#display('focus');
	}
	async execute(
		studyId: string,
		revision: number,
		operation: StudyOperation,
		signal?: AbortSignal,
		show = true
	): Promise<StudyOperationResult> {
		return this.#run(
			async (abort) => {
				if (!this.#controller || this.document?.id !== studyId)
					throw new Error('Open the study first');
				const result = await this.#controller.execute(
					{ expected_revision: revision, operation },
					abort
				);
				if (operation.kind === 'record_evidence') {
					this.#syncDocument();
				} else {
					this.comparison = result.comparison ?? null;
					await this.#refreshAfterSave('edit', show);
				}
				return result;
			},
			signal,
			'study.operation',
			{ operation: operation.kind }
		);
	}
	async applyFromUser(proposal: string) {
		return this.#run(
			async (abort) => {
				if (!this.#controller) throw new Error('No Study is open');
				const token = this.#controller.recordUserApproval(proposal);
				const result = await this.#controller.applyApprovedProposal(token, abort);
				await this.#refreshAfterSave('edit');
				return result;
			},
			undefined,
			'study.operation',
			{ operation: 'apply' }
		);
	}
	get demandRows() {
		const base = new Map(this.#baseBuses.map((b) => [b.id, b.demand_mw]));
		return (this.network?.buses ?? []).map((b) => ({
			bus: b.id,
			name: b.name ?? undefined,
			baseMw: base.get(b.id) ?? b.demand_mw,
			currentMw: b.demand_mw,
			deltaMw: b.demand_mw - (base.get(b.id) ?? b.demand_mw)
		}));
	}
	async #userEdit(operation: StudyOperation) {
		return this.#run(
			async (abort) => {
				if (!this.#controller || !this.document) throw new Error('No Study is open');
				const result = await this.#controller.execute(
					{ expected_revision: this.document.revision, operation },
					abort
				);
				this.#syncDocument();
				const state = this.document!.recommended_state;
				if (result.experiment && state && this.document!.states[state].solution) {
					const token = this.#controller.recordUserApproval(result.experiment);
					await this.#controller.applyApprovedProposal(token, abort);
				}
				await this.#refreshAfterSave('edit');
				return result;
			},
			undefined,
			'study.operation',
			{ operation: operation.kind }
		);
	}
	async editDemandFromUser(changes: Array<{ bus: number | string; delta_mw: number }>) {
		const d = this.document;
		if (!d?.inspected_state) throw new Error('No saved case is selected');
		return this.#userEdit({
			kind: 'edit_demand',
			state: d.inspected_state,
			goal: d.active_goal ?? null,
			constrain_to_goal: false,
			changes,
			rationale: 'Update bus demand'
		});
	}
	async resetFromUser() {
		const d = this.document;
		if (!d?.inspected_state) throw new Error('No saved case is selected');
		return this.#userEdit({
			kind: 'restore_base',
			state: d.inspected_state,
			goal: d.active_goal ?? null,
			rationale: 'Reset to base case'
		});
	}
	captureCaseEvidence(): CaseEvidenceContext | null {
		const c = this.grid.activeSolvable,
			anchor = this.#caseAnchor,
			d = this.document;
		if (!c || !anchor || !d || c.id !== anchor.caseId || caseRevision(c) !== anchor.revision)
			return null;
		return {
			studyId: d.id,
			revision: d.revision,
			state: anchor.state,
			goal: d.active_goal ?? null,
			caseId: c.id,
			caseRevision: anchor.revision
		};
	}
	async recordCaseEvidence(
		context: CaseEvidenceContext,
		tool: string,
		input: unknown,
		result: unknown,
		signal: AbortSignal
	) {
		const c = this.grid.activeSolvable;
		if (!c || c.id !== context.caseId || caseRevision(c) !== context.caseRevision)
			throw new Error('Case changed, retry');
		await this.execute(
			context.studyId,
			context.revision,
			{
				kind: 'record_evidence',
				state: context.state,
				goal: context.goal,
				sensitivity: tool === 'analyze_sensitivity',
				rationale: `Inspect the captured electrical state with ${tool}`,
				evidence: { tool, input, result, case_revision: context.caseRevision }
			},
			signal
		);
	}

	async planCapacity(
		spec: CapacityPlanSpecJson,
		caseId: string,
		revision: string,
		signal: AbortSignal,
		elements: Readonly<Record<string, number>>
	) {
		const context = this.captureCaseEvidence();
		if (!context || context.caseId !== caseId || context.caseRevision !== revision)
			throw new Error('The saved study is no longer bound to this case revision');
		const { request, interpretation, objective, decisions } = capacityGoal(spec, elements);
		const existing = this.document?.goals[context.goal ?? ''];
		if (
			!existing ||
			existing.anchor_state !== context.state ||
			!sameCapacityDefinition(existing.objective, objective) ||
			!sameCapacityDefinition(existing.decisions, decisions)
		) {
			await this.execute(
				context.studyId,
				context.revision,
				{
					kind: 'revise_goal',
					goal: {
						parent: context.goal,
						anchor_state: context.state,
						request,
						interpretation,
						objective,
						decisions
					}
				},
				signal,
				false
			);
		}
		const d = this.document!;
		if (d.id !== context.studyId || this.captureCaseEvidence()?.caseRevision !== revision)
			throw new Error('The saved study changed during planning');
		const result = await this.execute(
			d.id,
			d.revision,
			{
				kind: 'propose',
				state: context.state,
				goal: d.active_goal!,
				options: {
					max_solves: spec.exact_solve_budget,
					beam_width: 2,
					max_iterations: 256,
					min_improvement:
						1e-4 * (Math.max(...spec.objective.weights.map((w) => Math.abs(w.weight))) || 1)
				},
				rationale:
					'Use the weighted-price gradient to choose line upgrades, then run DC OPF to check each trial.'
			},
			signal,
			false
		);
		const current = this.document!;
		const binding: CapacityStudyBinding = {
			studyId: current.id,
			revision: current.revision,
			proposal: result.experiment!,
			goal: current.active_goal!,
			base: context.state,
			state: current.recommended_state ?? context.state
		};
		return { outcome: capacityOutcome(this.bundle!, result.experiment!, spec), binding };
	}
	capacityCurrent(binding: CapacityStudyBinding) {
		const d = this.document;
		return (
			!!d &&
			d.id === binding.studyId &&
			d.revision >= binding.revision &&
			d.active_goal === binding.goal &&
			d.recommended_state === binding.state &&
			d.experiments[binding.proposal]?.start_state === binding.base
		);
	}
	async applyCapacity(
		binding: CapacityStudyBinding,
		applyToLiveCase: () => boolean,
		signal: AbortSignal
	) {
		return this.#run(async (abort) => {
			if (!this.capacityCurrent(binding))
				throw new Error('The capacity proposal changed before Apply');
			const token = this.#controller!.recordUserApproval(binding.proposal);
			const result = await this.#controller!.applyApprovedProposal(token, abort);
			// Update the live case only if it still matches the saved proposal.
			if (applyToLiveCase()) {
				const c = this.grid.activeSolvable!;
				this.#caseAnchor = { caseId: c.id, revision: caseRevision(c), state: binding.state };
			}
			await this.#refreshAfterSave('edit', false);
			return result;
		}, signal);
	}

	summary() {
		const d = this.document;
		if (!d) return { open: false, saved: this.saved.slice(0, 10) };
		const recent = d.experiment_order.slice(-2).map((id) => {
			const e = d.experiments[id];
			return {
				id,
				kind: e.kind,
				start_state: e.start_state,
				solve_count: e.solve_count,
				trial_count: e.trials.length,
				termination: e.termination
			};
		});
		return {
			id: d.id,
			title: d.title,
			revision: d.revision,
			active_goal: d.active_goal ?? null,
			inspected_state: d.inspected_state,
			recommended_state: d.recommended_state,
			applied_state: d.applied_state,
			state_count: Object.keys(d.states).length,
			experiment_count: d.experiment_order.length,
			recent_experiments: recent
		};
	}
	async #refreshAfterSave(update: StudyUpdate, show = true) {
		this.#syncDocument();
		const listing = this.refreshSavedList();
		// The save has finished. Report any display error separately.
		try {
			if (show) await this.#display(update, this.#feederViewAtOperationStart);
		} catch (error) {
			this.#clearNetworks();
			this.grid.app.studyView = null;
			this.#fail(
				error,
				'Study display not refreshed',
				`Study saved, but the display could not refresh: ${String(error)}`
			);
		}
		await listing;
	}
	async #display(update: StudyUpdate | 'focus', feederView = this.grid.app.distributionViewSeq) {
		const b = this.bundle,
			d = b?.document;
		if (!b || !d?.inspected_state) {
			this.#clearNetworks();
			if (d && feederView === this.grid.app.distributionViewSeq) this.grid.app.activeMultiId = null;
			this.grid.app.studyView = null;
			return;
		}
		const state = d.states[d.inspected_state];
		if (state.formulation === 'dcpf' || state.formulation === 'acopf')
			throw new Error('Unsupported calculation');
		const geo = d.display ? b.artifacts[d.display.geography].text : undefined;
		const geometryKey = state.input + ':' + (d.display?.geography ?? '');
		let network = this.#geometry.get(geometryKey);
		if (!network) {
			network = await this.grid.projectStudyInput(b.artifacts[state.input].text, geo);
			if (this.#geometry.size >= 8) this.#geometry.delete(this.#geometry.keys().next().value!);
			this.#geometry.set(geometryKey, network);
		}
		const baseNetwork = await this.grid.projectStudyInput(
			b.artifacts[d.base_input ?? state.input].text,
			geo
		);
		const solution = state.view ? (JSON.parse(b.artifacts[state.view].text) as StudyView) : null;
		if (this.#disposed || this.bundle !== b) return;
		this.#result =
			state.view && solution
				? { view: state.view, label: solutionLabel(solution, state.formulation) }
				: null;
		this.#baseBuses = (baseNetwork.topology ?? baseNetwork).buses;
		const { buses, branches } = network.topology ?? network;
		this.network = {
			name: network.name,
			coordinate_space: network.coordinate_space,
			buses,
			branches
		};
		if (feederView !== this.grid.app.distributionViewSeq) return;
		// Replacing the snapshot starts a new camera scope. Carry only the
		// current camera through a save or an edit of the study already on screen.
		const keepView =
			update === 'create' || (update === 'edit' && this.grid.app.studyView?.studyId === d.id);
		const camera = keepView && network.coordinate_space !== 'diagram' ? this.grid.app.camera : null;
		this.grid.app.activeMultiId = null;
		this.grid.app.studyView = {
			id: d.inspected_state,
			label: state.label,
			network,
			solution,
			caseId: d.display?.case_id ?? d.id,
			studyId: d.id,
			revision: d.revision,
			formulation: state.formulation,
			inputJson: b.artifacts[state.input].text,
			baseDemandMw: Object.fromEntries(this.#baseBuses.map((b) => [String(b.id), b.demand_mw]))
		};
		if (camera) this.grid.app.camera = camera;
		if (update === 'focus') {
			if (network.coordinate_space === 'diagram' && d.display?.diagram_camera) {
				this.grid.app.requestDiagramCamera(d.display.case_id, {
					center: [d.display.diagram_camera.center[0], d.display.diagram_camera.center[1]],
					scale: d.display.diagram_camera.scale
				});
			} else if (network.coordinate_space !== 'diagram' && d.display?.camera)
				this.grid.app.requestCamera({
					...d.display.camera,
					center: [d.display.camera.center[0], d.display.camera.center[1]]
				});
			else void this.grid.app.requestFrame('all');
		}
	}
	dispose() {
		this.#disposed = true;
		this.cancel();
		this.#setController(null);
		this.closeView();
		void this.#store?.close();
	}
}
