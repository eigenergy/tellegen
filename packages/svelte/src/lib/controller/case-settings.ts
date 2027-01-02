import {
	createStudy,
	resolveSettings,
	settingsCatalog,
	solveResponseToSolution,
	type BrowserStudy,
	type Calculation,
	type Formulation,
	type McPfOptions,
	type ResolvedSettings,
	type SolveResponse
} from '@tellegen/engine';
import { caseRevision } from './case-revision.js';
import { solveAcCasePoint } from './acopf-progress.js';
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

/** Sensitivity columns describe the accepted point, independent of next-run controls. */
export function acPointSettings(c: SolvableCase) {
	return c.settings.accepted?.calculation === 'acopf'
		? c.settings.accepted.effective
		: c.settings.baselines.acopf;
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
	| 'calculationOffered'
	| 'caseDeltas'
	| 'caseRatings'
	| 'caseStudies'
	| 'clearPointSensitivity'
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
		current = () => true,
		retry?: ResolvedSettings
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
			if (!retry) await this.updateSettings(c, calculation, patch, expectedRevision, reset);
			check();
			// A time simulation uses these options too, and runs on its own.
			if (c instanceof MulticonductorCase && c.time.active) return;
			await this.runSettings(c, undefined, retry);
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
				: calculation === 'acopf'
					? !this.host.calculationOffered(c, calculation)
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
		if (c instanceof MulticonductorCase) return c.solveAbort?.abort();
		const cancel = this.backend.calculationAbortControllers.get(c);
		if (!cancel || cancel.signal.aborted) return;
		// Stop can arrive during input loading or the baseline, outside the live solve.
		if ((c.settings.explicitRun?.calculation ?? c.formulation) === 'acopf')
			c.acOpfStopped = {
				reason: 'requested',
				iterations: c.acOpfProgress?.iteration ?? 0,
				response: null,
				max_violation: null,
				feasible: null
			};
		cancel.abort();
	};

	/** Explicit solve. A candidate Study replaces the accepted Study only after success. */
	runSettings = async (
		c: SolvableCase | MulticonductorCase,
		signal?: AbortSignal,
		retry?: ResolvedSettings
	) => {
		signal?.throwIfAborted();
		if (c.solving) throw new Error('Already running');
		const snapshot = this.inspectSettings(c);
		const initialRevision = c.revisionGeneration;
		const revision = c instanceof MulticonductorCase ? null : caseRevision(c);
		const check = this.settingsGuard(c);
		const calculation = (retry?.calculation ?? snapshot.calculation) as Calculation;
		let resolved: ResolvedSettings;
		try {
			resolved =
				retry ?? await resolveSettings({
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
			c.settings.revision !== snapshot.settings_revision ||
			(!(c instanceof MulticonductorCase) && caseRevision(c) !== revision)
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
		const started = performance.now();
		const cancellation = new AbortController();
		const cancel = () => cancellation.abort();
		signal?.addEventListener('abort', cancel, { once: true });
		this.backend.calculationAbortControllers.set(c, cancellation);
		c.settings.explicitRun = resolved;
		c.settings.stoppedEdit = undefined;
		c.solving = true;
		c.acOpfProgress = null;
		c.acOpfStopped = null;
		c.failedCalculation = null;
		if (this.host.isActiveSolveCase(c)) this.host.app.error = null;
		let study: BrowserStudy | null = null;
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
				// An embedded control or WebMCP can stage settings without starting the solver.
				const available = this.host.acOpfAvailable || (await this.host.loadAcOpf());
				cancellation.signal.throwIfAborted();
				if (!available || !wasmUrl)
					throw new Error('AC OPF requires its isolated browser solver.');
				const response = await solveAcCasePoint(
					wasmUrl,
					input,
					this.host.caseDeltas(c),
					this.host.caseRatings(c),
					resolved,
					cancellation.signal,
					c
				);
				solution = solveResponseToSolution(response);
				solveDetail = acOpfSolveDetail(response);
				const sameModel =
					c.formulation === formulation &&
					sameSettings(c.settings.accepted?.effective, resolved.effective);
				baseSolution = c.perturbed
					? ((sameModel ? c.baseSolution : null) ??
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
				c.studyInputJson !== input ||
				caseRevision(c) !== revision
			)
				throw new Error('Case changed during the calculation');
			this.host.disposeStudy(c);
			c.formulation = formulation;
			c.failedCalculation = null;
			c.settings.accepted = resolved;
			c.settings.revision++;
			if (!retry) c.settings.resolved = { ...c.settings.resolved, [formulation]: resolved };
			c.solution = solution;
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
				if (!c.acOpfStopped) c.settings.explicitRun = null;
			}
			if (this.backend.calculationAbortControllers.get(c) === cancellation)
				this.backend.calculationAbortControllers.delete(c);
			signal?.removeEventListener('abort', cancel);
		}
	};
}
