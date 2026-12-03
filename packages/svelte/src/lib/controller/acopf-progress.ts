/** Progress, stops and soft-limit results of a browser AC OPF solve, shared by
 * the automatic re-solve and the explicit Run of the settings panel. */

import type {
	LimitViolation,
	SolveEvent,
	SolveIteration,
	SolveResponse,
	StoppedSolve
} from '@tellegen/engine';
import type { SolvableCase, SolveBackend } from '../state.svelte.js';

/** Where a running AC OPF is: the phase, and the latest iteration's numbers. */
export interface AcOpfProgress {
	phase: string;
	iteration: number;
	primal: number;
	dual: number;
	barrier: number;
	restoration: boolean;
	elapsed: number;
}

/** The settings an AC OPF runs with: the accepted ones once a solve accepted
 * them, else the ones resolved in the panel. */
export function acOpfSettings(c: SolvableCase): Record<string, unknown> {
	if (c.settings.accepted?.calculation === 'acopf') return c.settings.accepted.effective;
	return c.settings.resolved.acopf?.effective ?? {};
}

/** Clear a case's AC OPF notices: progress, a stopped solve, violations.
 * Every new calculation of the case starts from none. */
export function clearAcOpfNotices(c: SolvableCase) {
	c.acOpfProgress = null;
	c.acOpfStopped = null;
	c.limitViolations = null;
	c.solverLog = null;
}

/** Clear a case's progress and stop record before a new AC OPF. */
export function startAcOpfProgress(c: SolvableCase) {
	clearAcOpfNotices(c);
	c.iterations = [];
}

/** What the card shows about the result on screen: kept before a solve so a
 * stopped one can put it back. */
export interface ResultRecord {
	solveBackend: SolveBackend | null;
	solveMs: number | null;
	solveDetail: string | null;
	iterations: SolvableCase['iterations'];
}

export function resultRecord(c: SolvableCase): ResultRecord {
	return {
		solveBackend: c.solveBackend,
		solveMs: c.solveMs,
		solveDetail: c.solveDetail,
		iterations: c.iterations
	};
}

/** Put back the record of the result on screen after a stopped solve, so the
 * card describes that result again and does not read the stop as a failure. */
export function restoreResultRecord(c: SolvableCase, record: ResultRecord) {
	c.solveBackend = record.solveBackend;
	c.solveMs = record.solveMs;
	c.solveDetail = record.solveDetail;
	c.iterations = record.iterations;
}

/** Record one progress event on the case; returns the point a checkpoint
 * carries, for the caller to keep in case the solve is stopped. */
export function applyAcOpfEvent(c: SolvableCase, event: SolveEvent): StoppedSolve | undefined {
	switch (event.event) {
		case 'phase':
			c.acOpfProgress = {
				...(c.acOpfProgress ?? {
					iteration: 0,
					primal: Number.NaN,
					dual: Number.NaN,
					barrier: Number.NaN,
					restoration: false,
					elapsed: 0
				}),
				phase: phaseLabel(event.label)
			};
			return undefined;
		case 'iteration': {
			c.acOpfProgress = {
				phase: c.acOpfProgress?.phase ?? 'Solving',
				iteration: event.iteration,
				primal: event.primal_infeasibility,
				dual: event.dual_infeasibility,
				barrier: event.barrier,
				restoration: event.restoration,
				elapsed: event.elapsed_s
			};
			const point: SolveIteration = {
				iter: event.iteration,
				objective: event.objective,
				inf_pr: event.primal_infeasibility,
				inf_du: event.dual_infeasibility
			};
			c.iterations = [...c.iterations, point];
			return undefined;
		}
		case 'checkpoint':
			return event.point;
	}
}

/** The solver's phase in words. */
function phaseLabel(label: string): string {
	if (label === 'base solve') return 'Solving';
	const attempt = /^recovery attempt (\d+)$/.exec(label);
	return attempt ? `Retrying (attempt ${attempt[1]})` : label;
}

/** The soft-limit violations a response lists, or null when the solve had
 * hard limits. */
export function limitViolationsOf(response: SolveResponse): LimitViolation[] | null {
	return response.limit_violations ?? null;
}

/** A stopped solve in words: why, after how many iterations, and how far its
 * last point is from a solution. */
export function stoppedWords(stopped: StoppedSolve): string {
	const why =
		stopped.reason === 'time_limit'
			? 'Stopped at its time limit'
			: stopped.reason === 'iteration_limit'
				? 'Stopped at its iteration limit'
				: 'Stopped';
	return `${why} after ${stopped.iterations} iterations; largest residual ${stopped.max_violation.toExponential(1)} pu. Not a solution: the previous result stays on screen.`;
}
