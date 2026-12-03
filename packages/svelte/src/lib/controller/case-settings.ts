import {
	createStudy,
	resolveSettings,
	settingsCatalog,
	solveAcOpfModule,
	solveAcScenario,
	solveAcOpfModuleControlled,
	solveResponseToSolution,
	type AcOpfOutcome,
	type BrowserStudy,
	type Calculation,
	type Formulation,
	type McPfOptions,
	type ResolvedSettings,
	type LimitViolation,
	type SolveResponse,
	type StoppedSolve
} from '@tellegen/engine';
import {
	applyAcOpfEvent,
	clearAcOpfNotices,
	limitViolationsOf,
	restoreResultRecord,
	resultRecord,
	startAcOpfProgress
} from './acopf-progress.js';
import { solveBackendLabel } from '../format.js';
import type { SensitivityColumn, Solution } from '../api.js';
import type { Controller } from '../controller.svelte.js';
import { LocalCase, MulticonductorCase, type SolvableCase } from '../state.svelte.js';

export function sameSettings(a: unknown, b: unknown): boolean {
	if (a && b && typeof a === 'object' && typeof b === 'object') {
		const x = a as Record<string, unknown>,
			y = b as Record<string, unknown>;
		return (
			Object.keys(x).length === Object.keys(y).length &&
			Object.keys(x).every((k) => sameSettings(x[k], y[k]))
		);
	}
	return Object.is(a, b);
}

/** Run the accepted AC physics at the active demand and ratings. */
export async function solveAcCasePoint(
	url: string,
	input: string,
	deltas: Record<number, number>,
	rates: Record<number, number>,
	settings: ResolvedSettings,
	signal: AbortSignal
): Promise<SolveResponse> {
	if (
		!Object.keys(deltas).length &&
		!Object.keys(rates).length &&
		!Object.keys(settings.effective).length
	)
		return solveAcOpfModule(url, input, signal);
	return (await solveAcScenario(url, input, { deltas, rates }, settings, signal)).response;
}

/** The unedited case can be infeasible even when the requested edited point is feasible. */
export async function optionalAcBaseSolution(
	url: string,
	input: string,
	settings: ResolvedSettings,
	signal: AbortSignal
) {
	try {
		return solveResponseToSolution(await solveAcCasePoint(url, input, {}, {}, settings, signal));
	} catch {
		signal.throwIfAborted();
		return null;
	}
}

export function acOpfSolveDetail(response: SolveResponse): string {
	const diagnostics = response.iterations;
	return diagnostics && !Array.isArray(diagnostics) && 'nlp_iterations' in diagnostics
		? `${diagnostics.total_nlp_iterations ?? diagnostics.nlp_iterations} NLP iterations${diagnostics.recovered_by ? ' (recovered)' : ''}`
		: solveBackendLabel('pounce-wasi');
}

/** Whether this engine build knows `name` as a calculation. */
export function isCalculation(name: string): name is Calculation {
	return settingsCatalog.calculations.some((c) => c.calculation === name);
}

export function defaultCalculationSettings(calculation: Calculation): ResolvedSettings {
	const descriptor = settingsCatalog.calculations.find((c) => c.calculation === calculation);
	const effective = descriptor && 'defaults' in descriptor ? { ...descriptor.defaults } : {};
	return {
		version: 1,
		calculation,
		engine_defaults: effective,
		baseline: effective,
		overrides: {},
		effective
	};
}
/** `solution` without the `settings_ignored` notices of a Study built from a
 * module whose saved settings are for another calculation. A Study built with
 * explicit settings reports none, and the import log already named any saved
 * option this engine does not know. */
export function withoutIgnoredSettings<T extends Solution>(solution: T): T {
	const diagnostics = solution.diagnostics;
	if (!diagnostics?.some((d) => d.code === 'settings_ignored')) return solution;
	return {
		...solution,
		diagnostics: diagnostics.filter((d) => d.code !== 'settings_ignored')
	};
}
/** Prefer the accepted settings for the requested formulation. */
export async function calculationSettings(
	c: SolvableCase,
	formulation = c.formulation
): Promise<ResolvedSettings> {
	if (c.settings.accepted?.calculation === formulation) return c.settings.accepted;
	// The nonlinear optimizer has its own WASI build and no public numerical overrides.
	if (formulation === 'acopf') return defaultCalculationSettings(formulation);
	const current = formulation === c.formulation;
	const baseline = { ...c.settings.baselines[formulation] };
	const formula =
		current && formulation === 'dcopf' ? c.solution?.branch_susceptance_formula : null;
	if (formula && (formula !== 'series_susceptance' || baseline.branch_susceptance_formula != null))
		baseline.branch_susceptance_formula = formula;
	return resolveSettings({
		calculation: formulation,
		baseline,
		// The displayed point may have come from a precomputed server result.
		// Only a deliberate formulation switch takes options staged for the next run.
		overrides: current ? {} : (c.settings.options[formulation] ?? {})
	});
}

export function hasCustomCalculationSettings(c: SolvableCase): boolean {
	const accepted = c.settings.accepted;
	return !!accepted && !sameSettings(accepted.effective, accepted.engine_defaults);
}

type SettingsHost = Pick<
	Controller,
	| 'acOpfAvailable'
	| 'app'
	| 'bumpRevision'
	| 'caseDeltas'
	| 'caseRatings'
	| 'caseStudies'
	| 'disposeStudy'
	| 'disposed'
	| 'ensureStudyInputJson'
	| 'finishSolve'
	| 'formulationAvailable'
	| 'isActiveSolveCase'
	| 'loadAcOpf'
	| 'refreshPointSensitivity'
	| 'selectionTarget'
	| 'solveMultiCase'
>;

/** Settings validation and explicit runs share one transaction and cancellation path. */
export class CaseSettingsActions {
	constructor(
		private readonly host: SettingsHost,
		private readonly backend: {
			url: () => string | null;
			calculationAbortControllers: Map<SolvableCase, AbortController>;
		}
	) {}
	/** Read selected next-run settings without changing a result or starting work. */
	inspectSettings = (c: SolvableCase | MulticonductorCase) => {
		const calculation =
			c.settings.calculation ?? (c instanceof MulticonductorCase ? 'mc_ac_pf' : c.formulation);
		const descriptor = settingsCatalog.calculations.find((d) => d.calculation === calculation);
		const baseline =
			c instanceof MulticonductorCase
				? {
						...c.distribution?.pf_options,
						...c.settings.baselines[calculation]
					}
				: { ...c.settings.baselines[calculation] };
		const selected =
			c instanceof MulticonductorCase
				? { ...c.mcOptions }
				: (c.settings.options[calculation] ?? {});
		const defaults = descriptor && 'defaults' in descriptor ? descriptor.defaults : {};
		const effective =
			c instanceof MulticonductorCase
				? { ...defaults, ...baseline, ...selected }
				: (c.settings.resolved[calculation]?.effective ?? {
						...defaults,
						...baseline,
						...selected
					});
		const accepted =
			c instanceof MulticonductorCase
				? c.result?.load_model?.options
				: c.settings.accepted?.effective;
		return {
			case_id: c.id,
			settings_revision: c.settings.revision,
			calculation,
			baseline,
			selected: effective,
			accepted: accepted ?? null,
			accepted_calculation:
				c instanceof MulticonductorCase
					? c.result
						? 'mc_ac_pf'
						: null
					: c.solution
						? c.formulation
						: null,
			pending:
				!!accepted &&
				(!sameSettings(effective, accepted) ||
					(!(c instanceof MulticonductorCase) && calculation !== c.formulation)),
			fields: descriptor?.fields ?? []
		};
	};

	/** A newer choice, solve or removal invalidates unfinished settings work. */
	private settingsGuard(c: SolvableCase | MulticonductorCase) {
		const sequence = c.solveSeq;
		const request = c.settings.request;
		return () => {
			if (
				this.host.disposed ||
				c.solveSeq !== sequence ||
				c.settings.request !== request ||
				(request && !request.current())
			)
				throw new DOMException('Case changed', 'AbortError');
		};
	}

	/** Share one case-local request across the selector, Settings and DC variant controls. */
	applySettings = async (
		c: SolvableCase | MulticonductorCase,
		calculation: string,
		patch: Record<string, unknown>,
		expectedRevision: number,
		reset = false,
		current = () => true
	) => {
		if (c.solving || this.host.disposed) return;
		const request = { calculation, current };
		c.settings.request = request;
		const check = this.settingsGuard(c);
		try {
			if (calculation === 'acopf') {
				const available = await this.host.loadAcOpf();
				check();
				if (!available) throw new Error('AC OPF solver failed to load');
			}
			await this.updateSettings(c, calculation, patch, expectedRevision, reset);
			check();
			await this.runSettings(c);
		} finally {
			if (c.settings.request === request) c.settings.request = null;
		}
	};

	/** Validate all requested values in Rust before applying any settings. */
	updateSettings = async (
		c: SolvableCase | MulticonductorCase,
		calculation: string,
		patch: Record<string, unknown>,
		expectedRevision: number,
		reset = false,
		signal?: AbortSignal
	) => {
		signal?.throwIfAborted();
		if (c.solving) throw new Error('Settings cannot change during a calculation.');
		if (c.settings.revision !== expectedRevision) throw new Error('Settings changed; run again');
		if (
			!isCalculation(calculation) ||
			(c instanceof MulticonductorCase
				? calculation !== 'mc_ac_pf'
				: !this.host.formulationAvailable(c, calculation as Formulation))
		)
			throw new Error('This calculation is unavailable for the selected case.');
		if (c instanceof LocalCase && c.declaredFormulation && calculation !== c.declaredFormulation)
			throw new Error('This PowerIO instance requires its declared calculation.');
		// An undefined value (a cleared field) removes that override, so the
		// setting falls back to the case baseline or engine default.
		const overrides = reset
			? {}
			: Object.fromEntries(
					Object.entries({
						...c.settings.options[calculation],
						...patch
					}).filter(([, value]) => value !== undefined)
				);
		const check = this.settingsGuard(c);
		const caseRevision = c.revisionGeneration;
		const baseline =
			c instanceof MulticonductorCase
				? {
						...c.distribution?.pf_options,
						...c.settings.baselines[calculation]
					}
				: { ...c.settings.baselines[calculation] };
		let resolved: ResolvedSettings;
		try {
			resolved = await resolveSettings({ calculation, baseline, overrides });
		} finally {
			signal?.throwIfAborted();
			check();
		}
		if (
			c.solving ||
			c.revisionGeneration !== caseRevision ||
			c.settings.revision !== expectedRevision
		)
			throw new Error('Settings changed; run again');
		c.settings.options = {
			...c.settings.options,
			[calculation]: { ...resolved.overrides }
		};
		c.settings.resolved = { ...c.settings.resolved, [calculation]: resolved };
		c.settings.calculation = calculation;
		c.settings.revision++;
		if (c instanceof MulticonductorCase) c.mcOptions = { ...resolved.effective } as McPfOptions;
		return this.inspectSettings(c);
	};

	canCancelSettings = (c: SolvableCase | MulticonductorCase) =>
		c instanceof MulticonductorCase
			? !!c.solveAbort
			: this.backend.calculationAbortControllers.has(c);
	cancelSettings = (c: SolvableCase | MulticonductorCase) => {
		if (c instanceof MulticonductorCase) c.solveAbort?.abort();
		else this.backend.calculationAbortControllers.get(c)?.abort();
	};

	/** Explicit solve. A candidate Study replaces the accepted Study only after success. */
	runSettings = async (c: SolvableCase | MulticonductorCase, signal?: AbortSignal) => {
		signal?.throwIfAborted();
		if (c.solving) throw new Error('Already running');
		const snapshot = this.inspectSettings(c);
		const initialRevision = c.revisionGeneration;
		const check = this.settingsGuard(c);
		const calculation = snapshot.calculation as Calculation;
		let resolved: ResolvedSettings;
		try {
			resolved =
				calculation === 'acopf'
					? defaultCalculationSettings(calculation)
					: await resolveSettings({
							calculation,
							baseline: snapshot.baseline,
							overrides:
								c instanceof MulticonductorCase
									? snapshot.selected
									: (c.settings.options[calculation] ?? {})
						});
		} finally {
			check();
		}
		signal?.throwIfAborted();
		if (c.solving) throw new Error('Already running');
		if (
			c.revisionGeneration !== initialRevision ||
			c.settings.revision !== snapshot.settings_revision
		)
			throw new Error('Settings changed; run again');
		if (c instanceof MulticonductorCase) {
			const result = await this.host.solveMultiCase(
				c,
				resolved.effective as McPfOptions,
				signal,
				c.mcRequiresEnergizedSolve
			);
			c.settings.accepted = resolved;
			return result;
		}
		const formulation = calculation as Formulation;
		const sequence = ++c.solveSeq;
		const revision = c.revisionGeneration;
		const settingsRevision = c.settings.revision;
		const started = performance.now();
		const cancellation = new AbortController();
		const cancel = () => cancellation.abort();
		signal?.addEventListener('abort', cancel, { once: true });
		this.backend.calculationAbortControllers.set(c, cancellation);
		c.settings.explicitRun = resolved;
		c.solving = true;
		c.failedCalculation = null;
		if (this.host.isActiveSolveCase(c)) this.host.app.error = null;
		const previous = resultRecord(c);
		clearAcOpfNotices(c);
		/** Only the latest solve of the case may write it. */
		const latest = () => sequence === c.solveSeq;
		let study: BrowserStudy | null = null;
		let violations: LimitViolation[] | null = null;
		try {
			const input = await this.host.ensureStudyInputJson(c);
			cancellation.signal.throwIfAborted();
			if (!input) throw new Error('Case input missing; add the case again');
			let solution: Solution;
			let sensitivity: SensitivityColumn | null = null;
			let baseSolution: Solution | null = null;
			let iterations: typeof c.iterations = [];
			let solveDetail: string | null = null;
			if (formulation === 'acopf') {
				const wasmUrl = this.backend.url();
				if (!this.host.acOpfAvailable || !wasmUrl)
					throw new Error('AC OPF requires its isolated browser solver.');
				startAcOpfProgress(c);
				let checkpoint: StoppedSolve | undefined;
				let outcome: AcOpfOutcome;
				try {
					outcome = await solveAcOpfModuleControlled(wasmUrl, input, {
						signal: cancellation.signal,
						settings: resolved.effective,
						edits: { deltas: this.host.caseDeltas(c), rates: this.host.caseRatings(c) },
						onProgress: (event) => {
							if (sequence !== c.solveSeq) return;
							checkpoint = applyAcOpfEvent(c, event) ?? checkpoint;
						}
					});
				} catch (error) {
					if (latest()) {
						c.acOpfProgress = null;
						// Stopped: keep the last checkpoint; the previous result stays.
						if (cancellation.signal.aborted) {
							restoreResultRecord(c, previous);
							c.acOpfStopped = checkpoint ?? null;
						}
					}
					throw error;
				}
				if (latest()) c.acOpfProgress = null;
				if (outcome.kind === 'stopped') {
					if (latest()) {
						restoreResultRecord(c, previous);
						c.acOpfStopped = outcome.stopped;
					}
					throw new DOMException('AC OPF stopped', 'AbortError');
				}
				const response = outcome.response;
				violations = limitViolationsOf(response);
				solution = solveResponseToSolution(response);
				solveDetail = acOpfSolveDetail(response);
				baseSolution = c.perturbed
					? ((c.formulation === formulation ? c.baseSolution : null) ??
						(await optionalAcBaseSolution(wasmUrl, input, resolved, cancellation.signal)))
					: solution;
			} else {
				study = await createStudy(input, formulation, {
					isolated: true,
					signal: cancellation.signal,
					settings: { calculation: formulation, overrides: resolved.effective }
				});
				cancellation.signal.throwIfAborted();
				baseSolution = await study.currentSolution();
				cancellation.signal.throwIfAborted();
				const target =
					formulation !== 'acpf' && this.host.isActiveSolveCase(c) && !this.host.app.studyView
						? this.host.selectionTarget
						: null;
				const committed = await study.commit(
					c.id,
					this.host.caseDeltas(c),
					this.host.caseRatings(c),
					target,
					cancellation.signal
				);
				solution = committed.solution;
				iterations = committed.iterations;
				sensitivity = committed.sensitivity;
			}
			cancellation.signal.throwIfAborted();
			if (
				sequence !== c.solveSeq ||
				revision !== c.revisionGeneration ||
				settingsRevision !== c.settings.revision
			)
				throw new Error('Case changed during the calculation');
			this.host.disposeStudy(c);
			c.formulation = formulation;
			c.failedCalculation = null;
			c.settings.accepted = resolved;
			c.settings.revision++;
			c.settings.resolved = { ...c.settings.resolved, [formulation]: resolved };
			c.solution = solution;
			c.limitViolations = violations;
			c.baseSolution = baseSolution;
			c.iterations = iterations;
			c.solveDetail = solveDetail;
			c.solveBackend = formulation === 'acopf' ? 'pounce-wasi' : 'clarabel-wasm';
			c.solveMs = Math.round(performance.now() - started);
			if (study) {
				this.host.caseStudies.set(c, {
					study,
					studyInputJson: input,
					formulation,
					baseSolution: baseSolution!,
					settings: resolved
				});
				study = null;
			}
			this.host.bumpRevision(c);
			if (
				this.host.isActiveSolveCase(c) &&
				!this.host.app.studyView &&
				this.host.app.displayMode !== 'demand'
			)
				this.host.app.displayMode =
					formulation === 'acpf' || formulation === 'acopf' ? 'voltage' : 'price';
			this.host.finishSolve(c, sequence, null);
			this.host.refreshPointSensitivity(c, sensitivity);
			return solution;
		} catch (error) {
			cancellation.signal.throwIfAborted();
			// The result on screen stays; the status line names the calculation that failed.
			if (sequence === c.solveSeq && (error as Error)?.name !== 'AbortError') {
				c.failedCalculation = formulation;
				c.settings.failedAttempt = { sequence, settings: resolved };
			}
			throw error;
		} finally {
			study?.free();
			if (sequence === c.solveSeq) {
				c.solving = false;
				c.settings.explicitRun = null;
			}
			if (this.backend.calculationAbortControllers.get(c) === cancellation)
				this.backend.calculationAbortControllers.delete(c);
			signal?.removeEventListener('abort', cancel);
		}
	};
}
