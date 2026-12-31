import {
	createStudy,
	errorCode,
	isPermanentEngineFailure,
	resolveSettings,
	sensitivityColumn,
	solveAcOpfModuleControlled,
	solveResponseToSolution,
	type BrowserStudy,
	type Edits,
	type ResolvedSettings,
	type SensTarget
} from '@tellegen/engine';
import { caseRevision, studySettingsKey } from './case-revision.js';
import { solveAcCasePoint } from './acopf-progress.js';
import type { CaseEdits } from '../settings.svelte.js';
import type { SensitivityColumn } from '../api.js';
import {
	acOpfSolveDetail,
	acPointSettings,
	calculationSettings,
	optionalAcBaseSolution,
	defaultCalculationSettings,
	hasCustomCalculationSettings,
	withoutIgnoredSettings
} from '../controller/case-settings.js';
import { browserSolveFailure, errorText, formulationLabel } from '../format.js';
import { errorTitle, solveEntry, type ErrorContext } from '../log.svelte.js';
import { CaseState, type SolvableCase } from '../state.svelte.js';

import type { Controller } from '../controller.svelte.js';
export type BasePoint = Awaited<ReturnType<BrowserStudy['commit']>>;
type SolveHost = Pick<
	Controller,
	| 'getStudy'
	| 'bumpRevision'
	| 'disposeStudy'
	| 'acceptSensitivity'
	| 'cancelPointSensitivity'
	| 'clearPointSensitivity'
	| 'refreshPointSensitivity'
	| 'resumeSelection'
	| 'finishSolve'
	| 'ensureStudyInputJson'
	| 'runSolve'
	| 'serverSolve'
	| 'acOpfAvailable'
	| 'api'
	| 'app'
	| 'caseDeltas'
	| 'caseName'
	| 'caseRatings'
	| 'caseStudies'
	| 'hasRatingEdits'
	| 'isActiveSolveCase'
	| 'isBackendCase'
	| 'loadAcOpf'
	| 'localNetwork'
	| 'previewObjective'
	| 'serverComputeOff'
	| 'studyBuilds'
	| 'studyUnavailable'
>;
type SolveDependencies = {
	readonly disposed: boolean;
	readonly acOpfWasmUrl: string | null;
	readonly calculationAbortControllers: Map<SolvableCase, AbortController>;
	computeOffNotice: (c: SolvableCase) => string;
	ratingEditsFallbackError: (c: SolvableCase) => string;
	fail: (message: string, retry?: (() => void) | null, known?: ErrorContext) => void;
	failed: (
		title: string | undefined,
		stage: string | undefined,
		cause: unknown,
		known?: Omit<ErrorContext, 'retry'> & {
			quiet?: boolean;
			retry?: (() => void) | null;
		}
	) => void;
};
/** True when a failed solve reports that the operating point has no solution.
 * The engine's error code decides; the message text is read only when the
 * error carries no code. */
function isInfeasible(e: unknown): boolean {
	const code = errorCode(e);
	if (code !== undefined) return code === 'infeasible';
	return /infeasible/i.test(errorText(e));
}
/** The WASI solver indexes a sensitivity parameter by its position in the solved AC arrays. */
export async function acPointSensitivity(
	wasmUrl: string,
	studyInputJson: string,
	caseId: string,
	solution: SolvableCase['solution'],
	target: SensTarget,
	settings: Record<string, unknown> | undefined,
	edits?: Edits,
	signal?: AbortSignal
): Promise<SensitivityColumn | null> {
	const index =
		'bus' in target
			? solution?.prices.findIndex((entry) => entry.bus === target.bus)
			: solution?.flows.findIndex((entry) => entry.branch === target.branch);
	if (index === undefined || index < 0) return null;
	const result = await solveAcOpfModuleControlled(wasmUrl, studyInputJson, {
		signal,
		settings,
		sensitivities: [
			{
				operand: { Price: 'Active' },
				parameter: 'bus' in target ? { Demand: 'Active' } : 'LineLimit',
				indices: [index]
			}
		],
		edits
	});
	return result.kind === 'solved'
		? sensitivityColumn(caseId, result.response.sensitivities ?? [])
		: null;
}
/** Owns browser Study creation, cancellation, sensitivity and the server fallback. */
export class BalancedSolveActions {
	constructor(
		private host: SolveHost,
		private deps: SolveDependencies
	) {}
	maybeStartLocalSolve = (id: string) => {
		const c = this.host.app.localCases.find((lc) => lc.id === id);
		if (!c?.studyInputJson || (!c.view && !c.diagram) || !c.summary) return;
		c.network = this.host.localNetwork(c) ?? c.network ?? null;
		if (
			c.autoSolve &&
			c.network &&
			!c.solution &&
			!c.solving &&
			!c.settings.request &&
			!c.acOpfStopped
		)
			this.host.runSolve(c, null);
	};
	getStudy = async (
		c: SolvableCase,
		studyInputJson: string,
		onBase?: (point: BasePoint) => void
	): Promise<BrowserStudy | null> => {
		// A disposed controller builds nothing that would outlive it.
		if (this.deps.disposed) return null;
		const latched = this.host.studyUnavailable.get(c);
		if (latched) {
			c.solveFallbackReason ??= latched;
			return null;
		}
		const settingsKey = studySettingsKey(c);
		const cached = this.host.caseStudies.get(c);
		if (
			cached &&
			cached.studyInputJson === studyInputJson &&
			cached.formulation === c.formulation &&
			(cached.settingsKey ?? JSON.stringify(cached.settings?.effective ?? {})) === settingsKey
		)
			return cached.study;
		// Coalesce builds for the same case, module, formulation and settings. A
		// bus-select sensitivity fetch and a solve can both reach here before either
		// createStudy resolves. Without this each builds its own wasm Study and the
		// later set() orphans the earlier one (a leaked handle), and the cache can end
		// up holding an instance the live solve never committed on.
		const inflight = this.host.studyBuilds.get(c);
		if (
			inflight &&
			inflight.studyInputJson === studyInputJson &&
			inflight.formulation === c.formulation &&
			inflight.settingsKey === settingsKey
		) {
			// An initial solve can arrive while an ahead-of-time build is
			// still in flight. Give its caller the first read, including iterations.
			if (onBase) inflight.onBase = onBase;
			return inflight.promise;
		}
		// Different params, or no build pending: drop any stale Study before rebuilding.
		if (cached) {
			cached.study.free();
			this.host.caseStudies.delete(c);
		}
		const formulation = c.formulation;
		// Identity for this build attempt: the post-await guards compare against it
		// (rather than the promise) so a superseding build or a disposal wins the cache.
		const token = {};
		const originalInput = c.studyInputJson;
		const current = () =>
			this.host.studyBuilds.get(c)?.token === token &&
			c.formulation === formulation &&
			c.studyInputJson === originalInput &&
			studySettingsKey(c) === settingsKey;
		const promise = (async (): Promise<BrowserStudy | null> => {
			let study: BrowserStudy | undefined;
			try {
				let accepted =
					c.settings.accepted?.calculation === formulation ? c.settings.accepted : null;
				if (!accepted && c.settings.baselines[formulation]) {
					accepted = await resolveSettings({
						calculation: formulation,
						baseline: c.settings.baselines[formulation]
					});
					if (!current()) return null;
				}
				// Settings are always explicit, so the engine never reads a module's
				// record made for another calculation and warns on every solve.
				study = await createStudy(studyInputJson, formulation, {
					settings: {
						calculation: formulation,
						overrides: accepted?.effective ?? {}
					}
				});
				const build = this.host.studyBuilds.get(c);
				if (build?.token !== token) return null;
				// An empty commit reads the point solved at construction, including
				// the iteration history, without solving again.
				const point = build.onBase && (await study.commit(c.id, {}, {}, null));
				const baseSolution = point?.solution ?? (await study.currentSolution());
				// The case may have switched formulation or been disposed (removed, or its
				// list reloaded) while building; don't cache a now-unwanted Study, and free
				// the orphan so its wasm memory is released.
				if (!current()) return null;
				this.host.caseStudies.set(c, {
					study,
					studyInputJson,
					formulation,
					baseSolution,
					settings: accepted ?? defaultCalculationSettings(formulation),
					settingsKey
				});
				if (point) build.onBase?.(point);
				return study;
			} catch (e) {
				if (!current()) return null;
				const message = errorText(e);
				// Only a genuine browser-capability failure is permanent; latch it so the
				// case stays on the fallback path. Transient errors stay retryable.
				if (isPermanentEngineFailure(message, e)) {
					this.host.studyUnavailable.set(c, 'browser study wasm is not supported by this browser');
				}
				c.solveFallbackReason ??= `browser study unavailable: ${message}`;
				return null;
			} finally {
				// The cache takes ownership only after a successful first read.
				if (study && this.host.caseStudies.get(c)?.study !== study) study.free();
				if (this.host.studyBuilds.get(c)?.token === token) this.host.studyBuilds.delete(c);
			}
		})();
		this.host.studyBuilds.set(c, {
			studyInputJson,
			formulation,
			settingsKey,
			token,
			promise,
			onBase
		});
		return promise;
	};
	browserSensitivity = async (
		c: SolvableCase,
		studyInputJson: string,
		target: SensTarget,
		signal?: AbortSignal
	): Promise<SensitivityColumn | null> => {
		if (c.formulation === 'acopf') {
			if (!this.host.acOpfAvailable || !this.deps.acOpfWasmUrl)
				throw new Error('AC OPF sensitivity requires the nonlinear browser solver');
			return acPointSensitivity(
				this.deps.acOpfWasmUrl,
				studyInputJson,
				c.id,
				c.solution,
				target,
				acPointSettings(c),
				c.perturbed
					? { deltas: this.host.caseDeltas(c), rates: this.host.caseRatings(c) }
					: undefined,
				signal
			);
		}
		const study = await this.host.getStudy(c, studyInputJson);
		return study
			? study.sensitivity(c.id, this.host.caseDeltas(c), this.host.caseRatings(c), target)
			: null;
	};
	disposeStudy = (c: SolvableCase) => {
		c.acOpfProgress = null;
		this.deps.calculationAbortControllers.get(c)?.abort();
		this.deps.calculationAbortControllers.delete(c);
		const cached = this.host.caseStudies.get(c);
		if (cached) {
			cached.study.free();
			this.host.caseStudies.delete(c);
		}
		// Cancel any in-flight build: when it resolves it sees its entry gone and frees.
		this.host.studyBuilds.delete(c);
	};
	acceptSensitivity = (
		c: SolvableCase,
		col: SensitivityColumn | null,
		target: SensTarget | null,
		sensitivitySeq?: number
	) => {
		if (!col || target === null) return;
		// The column must name the target it was requested for, and the target must
		// still be the live selection.
		const matches =
			'bus' in target
				? col.bus === target.bus && this.host.app.selectedBus === target.bus
				: col.branch === target.branch && this.host.app.selectedBranch === target.branch;
		if (!matches) return;
		if (!this.host.isActiveSolveCase(c)) return;
		if (sensitivitySeq !== undefined && sensitivitySeq !== (c.sensitivitySeq ?? 0)) return;
		c.sensitivity = col;
	};
	finishSolve = (c: SolvableCase, seq: number, target: SensTarget | null) => {
		if (seq !== (c.solveSeq ?? 0)) return;
		c.solving = false;
		const acceptedSettings = this.host.caseStudies.get(c)?.settings;
		if (acceptedSettings?.calculation === c.formulation) c.settings.accepted = acceptedSettings;
		// Every solve of a case restates the same findings; they count once.
		const findings = c.solution?.diagnostics ?? [];
		if (findings.length)
			this.host.app.log.record(
				findings.map((d) => solveEntry(d, { subject: this.host.caseName(c) })),
				{ repeat: false }
			);
		this.clearSolvePreview(c, target);
	};
	private clearSolvePreview(c: SolvableCase, target: SensTarget | null) {
		if (!target || !this.host.isActiveSolveCase(c) || this.host.app.studyView) return;
		const selected =
			'bus' in target
				? this.host.app.selectedBus === target.bus
				: this.host.app.selectedBranch === target.branch;
		if (!selected) return;
		this.host.app.previewActive = false;
		this.host.app.previewDeltaMw = null;
		this.host.app.previewRatingMw = null;
		this.host.app.previewPrices = null;
		this.host.previewObjective = null;
	}
	ensureStudyInputJson = async (c: SolvableCase): Promise<string | null> => {
		if (c.studyInputJson) return c.studyInputJson;
		if (!this.host.isBackendCase(c)) return null;
		const api = this.host.api;
		if (!api) {
			c.solveFallbackReason = 'no API configured';
			return null;
		}
		try {
			const moduleJson = await api.getCaseModuleJson(c.id, undefined, c.network ?? undefined);
			// A save or another request may have loaded this case while we waited.
			c.studyInputJson ||= moduleJson;
		} catch (e) {
			if (!c.studyInputJson) c.solveFallbackReason = `case fetch failed: ${errorText(e)}`;
		}
		return c.studyInputJson;
	};
	runSolve = (c: SolvableCase, target: SensTarget | null, edit?: CaseEdits) => {
		if (this.deps.disposed) return;
		if (c.formulation === 'acpf') target = null;
		const pendingColumn =
			c.formulation === 'acopf' &&
			this.host.isActiveSolveCase(c) &&
			!this.host.app.studyView &&
			this.host.app.sensitivityLoading &&
			!c.sensitivity;
		if (c.formulation === 'acopf') this.host.cancelPointSensitivity(c);
		else this.host.clearPointSensitivity(c);
		const columnSeq = c.sensitivitySeq;
		this.deps.calculationAbortControllers.get(c)?.abort();
		this.deps.calculationAbortControllers.delete(c);
		// Cancel this case's own previous server stream, if any (backend only).
		if (this.host.isBackendCase(c)) {
			c.closeStream?.();
			c.closeStream = null;
		}
		c.solveSeq = (c.solveSeq ?? 0) + 1;
		const seq = c.solveSeq;
		const revision = caseRevision(c);
		// Public hosts can edit a case directly without starting a second solve.
		// A sequence number alone cannot validate that the returned inputs match.
		const current = (study?: BrowserStudy) => {
			if (this.deps.disposed || seq !== c.solveSeq) return false;
			if (
				caseRevision(c) === revision &&
				(!study || this.host.caseStudies.get(c)?.study === study)
			)
				return true;
			this.rejectSolve(c, target);
			if (this.host.isActiveSolveCase(c))
				this.host.app.error = 'Case changed during the calculation. Solve again.';
			return false;
		};
		const restorePoint = () => {
			if (this.deps.disposed || c.formulation !== 'acopf' || seq !== c.solveSeq) return;
			c.predictedObjective = null;
			if (
				pendingColumn &&
				columnSeq === c.sensitivitySeq &&
				!c.sensitivity &&
				this.host.isActiveSolveCase(c) &&
				this.host.acOpfAvailable &&
				c.studyInputJson
			) {
				this.host.refreshPointSensitivity(c);
			}
		};
		c.settings.request = null;
		c.settings.explicitRun = null;
		c.settings.stoppedEdit = undefined;
		c.acOpfStopped = null;
		c.acOpfTrace = null;
		c.acOpfProgress = null;
		this.host.app.error = null;
		c.solving = true;
		c.failedCalculation = null;
		c.solveFallbackReason = null;
		if (c.formulation !== 'acopf') {
			c.solveBackend = null;
			c.solveDetail = null;
			c.iterations = [];
			c.solveMs = null;
		}
		this.host.ensureStudyInputJson(c).then(async (studyInputJson) => {
			if (!current()) return;
			if (!studyInputJson) {
				c.solveFallbackReason ??= 'PowerIO module unavailable';
				// The server fallback only implements DC OPF. Preserve the requested
				// calculation when its browser input cannot be loaded.
				if (c.formulation !== 'dcopf') {
					c.solving = false;
					this.clearSolvePreview(c, target);
					restorePoint();
					this.host.app.error = `${this.host.caseName(c)}: ${formulationLabel(c.formulation)} requires its PowerIO module; ${c.solveFallbackReason}`;
					return;
				}
				if (this.host.hasRatingEdits(c)) {
					this.rejectSolve(c, target);
					this.host.app.error = this.deps.ratingEditsFallbackError(c);
					return;
				}
				if (this.host.isBackendCase(c)) return this.host.serverSolve(c, target, seq);
				this.rejectSolve(c, target);
				this.host.app.error = `${c.label}: re-add the case`;
				return;
			}
			const t0 = performance.now();
			if (c.formulation === 'acopf') {
				// A case can declare AC OPF before any calculation has been chosen.
				const available = this.host.acOpfAvailable || (await this.host.loadAcOpf());
				if (!current()) return;
				if (!available || !this.deps.acOpfWasmUrl) {
					c.solving = false;
					this.clearSolvePreview(c, target);
					restorePoint();
					this.host.app.error = `${this.host.caseName(c)}: AC OPF unavailable`;
					return;
				}
				const cancellation = new AbortController();
				this.deps.calculationAbortControllers.set(c, cancellation);
				let settings: ResolvedSettings | undefined;
				try {
					settings = await calculationSettings(c);
					cancellation.signal.throwIfAborted();
					const response = await solveAcCasePoint(
						this.deps.acOpfWasmUrl,
						studyInputJson,
						edit?.deltas ?? this.host.caseDeltas(c),
						edit?.ratings ?? this.host.caseRatings(c),
						settings,
						cancellation.signal,
						c
					);
					const solution = solveResponseToSolution(response);
					const perturbed = edit
						? Object.keys(edit.deltas).length || Object.keys(edit.ratings).length
						: c.perturbed;
					const base =
						c.baseSolution ??
						(perturbed
							? await optionalAcBaseSolution(
									this.deps.acOpfWasmUrl,
									studyInputJson,
									settings,
									cancellation.signal
								)
							: solution);
					if (cancellation.signal.aborted || !current()) return;
					if (edit) {
						c.deltas = edit.deltas;
						c.ratings = edit.ratings;
						this.host.bumpRevision(c);
					}
					c.baseSolution = base;
					c.solution = solution;
					c.settings.accepted = settings;
					c.solveBackend = 'pounce-wasi';
					c.iterations = [];
					c.solveDetail = acOpfSolveDetail(response);
					c.solveMs = Math.round(performance.now() - t0);
					this.host.finishSolve(c, seq, target);
					this.host.refreshPointSensitivity(c);
				} catch (error) {
					if (seq !== (c.solveSeq ?? 0)) return;
					c.solving = false;
					this.clearSolvePreview(c, target);
					restorePoint();
					if (cancellation.signal.aborted || c.acOpfStopped) return;
					c.failedCalculation = 'acopf';
					if (settings) c.settings.failedAttempt = { sequence: seq, settings, edit };
					this.deps.failed(errorTitle(error, 'AC OPF failed'), 'Solve', error, {
						message: `${this.host.caseName(c)}: AC OPF failed in the isolated browser worker: ${errorText(error)}`
					});
				} finally {
					if (seq === c.solveSeq && c.acOpfStopped) c.settings.stoppedEdit = edit;
					if (seq === c.solveSeq && cancellation.signal.aborted) {
						c.solving = false;
						this.clearSolvePreview(c, target);
						restorePoint();
					}
					if (this.deps.calculationAbortControllers.get(c) === cancellation)
						this.deps.calculationAbortControllers.delete(c);
				}
				return;
			}
			c.solveBackend = 'clarabel-wasm';

			// Build-once Study path: commit the new operating point (no re-parse). The
			// selected nodal value sensitivity column is computed in the same
			// solve and comes back with it, so there is no second solve to reconcile it.
			let initial: BasePoint | undefined;
			const study = await this.host.getStudy(
				c,
				studyInputJson,
				!this.host.isBackendCase(c) && target === null && !c.perturbed
					? (point) => (initial = point)
					: undefined
			);
			if (!current()) return;
			if (study) {
				const cached = this.host.caseStudies.get(c);
				try {
					const committed =
						initial && !c.perturbed
							? initial
							: await study.commit(c.id, this.host.caseDeltas(c), this.host.caseRatings(c), target);
					const { iterations, sensitivity } = committed;
					const solution =
						cached?.study === study && cached.ignoresRecordedSettings
							? withoutIgnoredSettings(committed.solution)
							: committed.solution;
					if (!current(study)) return;
					if (!c.baseSolution && cached?.study === study) c.baseSolution = cached.baseSolution;
					c.solution = solution;
					c.iterations = iterations;
					if (!c.baseSolution && Object.keys(this.host.caseDeltas(c)).length === 0)
						c.baseSolution = solution;
					c.solveMs = Math.round(performance.now() - t0);
					// The commit carried the sensitivity column; accept it for the selection
					// through the same seq-guarded setter every sensitivity source goes through.
					this.host.finishSolve(c, seq, target);
					// A selection made during the first solve did not accompany the commit.
					if (target === null) this.host.resumeSelection(c);
					else if (sensitivity) this.host.acceptSensitivity(c, sensitivity, target);
					return;
				} catch (e) {
					if (!current(cached && study)) return;
					const msg = errorText(e);
					// An infeasible edit leaves the study usable for a retry.
					if (isInfeasible(e)) {
						this.rejectSolve(c, target);
						const reason = target && 'branch' in target ? 'with this rating' : 'at this demand';
						this.host.app.error = `${this.host.caseName(c)}: ${formulationLabel(c.formulation)} has no solution ${reason}`;
						return;
					}
					// Any other commit failure is unexpected; drop the Study so the next solve
					// rebuilds, then fall through to the server fallback.
					this.host.disposeStudy(c);
					c.solveFallbackReason ??= `browser study commit failed: ${msg}`;
				}
			}

			// The server stream below only solves DC OPF, so it is valid only for the
			// DC formulation. For AC OPF / SOCWR the Study is the sole solver (nothing
			// is solved on the server), so a Study failure there is terminal: surface
			// it rather than silently returning a DC solution.
			if (c.formulation !== 'dcopf') {
				if (seq !== (c.solveSeq ?? 0)) return;
				this.rejectSolve(c, target);
				const why = c.solveFallbackReason ?? 'browser study unavailable';
				this.host.app.error = `${this.host.caseName(c)}: ${formulationLabel(c.formulation)} runs only in the browser Study, which is unavailable: ${why}`;
				return;
			}

			// Neither the server stream nor any other path can apply rating edits;
			// falling through would silently solve at base ratings, so stop here instead.
			if (this.host.hasRatingEdits(c)) {
				if (seq !== (c.solveSeq ?? 0)) return;
				this.rejectSolve(c, target);
				this.host.app.error = this.deps.ratingEditsFallbackError(c);
				return;
			}

			// Fallback: the server stream for backend cases. The Study is the only
			// browser solver, so a local case with a failed Study is terminal.
			if (seq !== (c.solveSeq ?? 0)) return;
			if (this.host.isBackendCase(c)) {
				this.host.serverSolve(c, target, seq);
				return;
			}
			this.rejectSolve(c, target);
			const failure = browserSolveFailure(c.label, c.solveFallbackReason);
			this.deps.fail(failure.message, null, {
				detail: failure.detail,
				stage: 'Solve'
			});
		});
	};
	private rejectSolve(c: SolvableCase, target: SensTarget | null) {
		c.solving = false;
		c.failedCalculation = c.formulation;
		c.predictedObjective = null;
		this.host.clearPointSensitivity(c);
		this.clearSolvePreview(c, target);
	}

	serverSolve = (c: CaseState, target: SensTarget | null, seq = c.solveSeq) => {
		if (hasCustomCalculationSettings(c)) {
			if (seq !== c.solveSeq) return;
			this.rejectSolve(c, target);
			this.deps.fail("Server can't apply settings");
			return;
		}
		// Known-disabled server compute (or no backend at all): show the notice
		// instead of opening a stream that answers 403 without a readable body
		// (EventSource hides it).
		const api = this.host.api;
		if (this.host.serverComputeOff || !api) {
			if (seq !== c.solveSeq) return;
			this.rejectSolve(c, target);
			this.deps.fail(this.deps.computeOffNotice(c), () => this.host.runSolve(c, target));
			return;
		}
		c.solveBackend = 'rust-server';
		c.solveFallbackReason ??= 'browser solve unavailable';
		// The server computes bus columns only; a branch target streams no sensitivity.
		const sensBus = target && 'bus' in target ? target.bus : null;
		c.closeStream = api.openSolveStream(c.id, c.deltas, sensBus, {
			onsolution: (sol) => {
				if (seq !== c.solveSeq) return;
				c.solution = sol;
				c.iterations = sol.iterations ?? [];
				c.solveMs = sol.solve_ms;
			},
			onsensitivity: (col) => {
				if (seq !== c.solveSeq) return;
				this.host.acceptSensitivity(c, col, target);
			},
			onfail: (msg) => {
				if (seq !== c.solveSeq) return;
				this.rejectSolve(c, target);
				this.deps.fail(
					`${this.host.caseName(c)}: ${formulationLabel(c.formulation)} ${msg}`,
					() => this.host.runSolve(c, target),
					{
						title: `${formulationLabel(c.formulation)} failed`,
						stage: 'Solve'
					}
				);
			},
			ondone: () => {
				if (seq !== c.solveSeq || c.failedCalculation) return;
				this.host.finishSolve(c, seq, target);
				if (target === null) this.host.resumeSelection(c);
			}
		});
	};
}
