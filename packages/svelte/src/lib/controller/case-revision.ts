import type { SolvableCase } from '../state.svelte.js';

export function randomId(prefix: string): string {
	const uuid = globalThis.crypto?.randomUUID?.();
	if (uuid) return `${prefix}-${uuid}`;
	if (globalThis.crypto?.getRandomValues) {
		const bytes = globalThis.crypto.getRandomValues(new Uint8Array(16));
		return `${prefix}-${[...bytes].map((value) => value.toString(16).padStart(2, '0')).join('')}`;
	}
	const id = `${Date.now().toString(36)}-${Math.random().toString(36).slice(2)}`;
	return `${prefix}-${id}`;
}

export const SESSION_ID = randomId('session');
let revisionSequence = 0;
const revisions = new WeakMap<
	SolvableCase,
	{
		fingerprint: string;
		solution: SolvableCase['solution'];
		input: SolvableCase['studyInputJson'];
		settingsRevision: number;
		revision: string;
		point: string;
	}
>();

export function sortedEdits(edits: Record<number, number>): Array<[number, number]> {
	return Object.entries(edits)
		.map(([id, value]) => [Number(id), value] as [number, number])
		.sort(([a], [b]) => a - b);
}

/** A previous solution can remain visible during a retry or after failure.
 * It must not be returned as the answer for the current inputs. A hosted
 * result loaded directly need not have a local solve time. */
export function resultPendingOrFailed(c: SolvableCase): boolean {
	return (
		c.solving ||
		!!c.failedCalculation ||
		!!(c.solution?.formulation && c.solution.formulation !== c.formulation) ||
		(c.solveSeq > 0 && c.solveMs == null && (c.solveBackend != null || !!c.solveFallbackReason))
	);
}

/** A Study is built with the accepted settings or the original case baseline.
 * Editing the controls for the next calculation does not change either. */
function studySettings(c: SolvableCase) {
	return c.settings.accepted?.calculation === c.formulation
		? c.settings.accepted.effective
		: (c.settings.baselines[c.formulation] ?? {});
}

export function studySettingsKey(c: SolvableCase): string {
	return JSON.stringify(studySettings(c));
}

function revisionsFor(c: SolvableCase) {
	const fingerprint = JSON.stringify([
		c.id,
		c.revisionGeneration,
		c.formulation,
		studySettings(c),
		sortedEdits(c.deltas),
		sortedEdits(c.ratings)
	]);
	const current = revisions.get(c);
	// A hosted case may fetch its input lazily. Replacing a known module,
	// even through a host assignment, always invalidates the previous point.
	const input = c.studyInputJson;
	const samePoint =
		current?.fingerprint === fingerprint &&
		current.solution === c.solution &&
		(current.input == null || current.input === input);
	const settingsRevision = c.settings.revision;
	if (samePoint && current.settingsRevision === settingsRevision) {
		current.input ??= input;
		return current;
	}
	const revision = `${SESSION_ID}:r${++revisionSequence}`;
	const point = samePoint ? current.point : revision;
	const next = { fingerprint, solution: c.solution, input, settingsRevision, revision, point };
	revisions.set(c, next);
	return next;
}

/** The accepted operating point survives changes to next-run controls.
 * Requests already in flight still use the full revision below. */
export function studyRevision(c: SolvableCase): string {
	return revisionsFor(c).point;
}

/** An opaque session-scoped optimistic concurrency token. It advances whenever
 * electrical inputs, settings or the formulation change, or the controller accepts a new solution. */
export function caseRevision(c: SolvableCase): string {
	return revisionsFor(c).revision;
}
