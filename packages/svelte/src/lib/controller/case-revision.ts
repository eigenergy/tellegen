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
	{ fingerprint: string; revision: string; solution: SolvableCase['solution'] }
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

function caseFingerprint(c: SolvableCase): string {
	return JSON.stringify([
		c.id,
		c.revisionGeneration,
		c.settings.revision,
		c.formulation,
		sortedEdits(c.deltas),
		sortedEdits(c.ratings)
	]);
}

/** An opaque session-scoped optimistic concurrency token. It advances whenever
 * electrical inputs, settings or the formulation change, or the controller accepts a new solution. */
export function caseRevision(c: SolvableCase): string {
	const fingerprint = caseFingerprint(c);
	const current = revisions.get(c);
	if (current?.fingerprint === fingerprint && current.solution === c.solution)
		return current.revision;
	const revision = `${SESSION_ID}:r${++revisionSequence}`;
	revisions.set(c, { fingerprint, revision, solution: c.solution });
	return revision;
}
