import {
	diagnoseLoadService,
	type LoadServicePolicy,
	type LoadServiceReport
} from '@tellegen/engine';
import type { Controller } from '../controller.svelte.js';
import type { SolvableCase } from '../state.svelte.js';
import { caseRevision } from './case-revision.js';
import { calculationSettings } from './case-settings.js';

const diagnoses = new WeakMap<SolvableCase, { key: string; report: LoadServiceReport }>();

function diagnosisError(code: string, message: string): Error {
	return Object.assign(new Error(message), {
		code,
		stage: 'diagnose_live_case'
	});
}

/** Diagnose the last failed candidate, or the accepted point, on a separate worker. */
export async function diagnoseLiveCase(
	ctrl: Controller,
	signal?: AbortSignal,
	policy: LoadServicePolicy = { mode: 'minimum_unserved' }
): Promise<LoadServiceReport> {
	signal?.throwIfAborted();
	if (ctrl.app.activeMulti)
		throw diagnosisError(
			'FORMULATION_UNAVAILABLE',
			'Load-service optimization for multiconductor cases requires the native mc-opf feature.'
		);
	const source = ctrl.activeSolvable;
	if (!source || ctrl.app.studyView)
		throw diagnosisError('INVALID_INPUT', 'Select a live case to diagnose.');
	if (source.solving) throw diagnosisError('CASE_SOLVING', 'Wait for the active solve to finish.');
	const revision = caseRevision(source);
	const formulation = source.failedCalculation ?? source.formulation;
	const attempt = source.settings.failedAttempt;
	const failed =
		attempt &&
		attempt.settings.calculation === source.failedCalculation &&
		attempt.sequence === source.solveSeq
			? attempt
			: null;
	const point = failed?.edit ?? source;
	const key = JSON.stringify([
		revision,
		formulation,
		failed?.settings.effective,
		failed?.edit,
		policy
	]);
	const cached = diagnoses.get(source);
	if (cached?.key === key) return cached.report;
	const assertCurrent = () => {
		signal?.throwIfAborted();
		if (
			ctrl.app.studyView ||
			ctrl.activeSolvable !== source ||
			source.solving ||
			caseRevision(source) !== revision ||
			source.settings.failedAttempt !== attempt ||
			(source.failedCalculation ?? source.formulation) !== formulation
		)
			throw diagnosisError('STALE_REVISION', 'The case changed during diagnosis.');
	};
	const [input, settings] = await Promise.all([
		ctrl.ensureStudyInputJson(source),
		failed?.settings ?? calculationSettings(source, formulation)
	]);
	assertCurrent();
	if (!input) throw diagnosisError('INVALID_INPUT', 'The case input is unavailable.');
	const report = await diagnoseLoadService(
		input,
		formulation,
		{ deltas: point.deltas, rates: point.ratings },
		settings,
		ctrl.acOpfWasmUrl,
		signal,
		policy
	);
	assertCurrent();
	diagnoses.set(source, { key, report });
	return report;
}
