import { solveAcOpfModuleControlled, type ResolvedSettings, type StoppedSolve } from '@tellegen/engine';
import type { SolveIteration } from '../api.js';
import type { SolvableCase } from '../state.svelte.js';

// The worker reports up to ten times a second. Keep a short rolling window
// even for a run with no time limit.
const MAX_SAMPLES = 96;
type Sample = Pick<SolveIteration, 'iter' | 'inf_pr'>;

/** Live samples stay separate from the complete record of the displayed solution. */
export interface AcOpfProgress {
	phase: string;
	iteration: number;
	elapsed: number;
	primal: number;
	samples: readonly Sample[];
	constraintTolerance: number;
}

/** The last reported iteration can be newer than the saved physical point. */
export type AcOpfStop = StoppedSolve & {
	lastReport?: Pick<AcOpfProgress, 'iteration' | 'primal'>;
};

/** The automatic re-solve and the settings panel use the same edited case.
 * A background baseline has no case to publish progress to. */
export async function solveAcCasePoint(
	url: string,
	input: string,
	deltas: Record<number, number>,
	rates: Record<number, number>,
	settings: ResolvedSettings,
	signal: AbortSignal,
	c?: SolvableCase
) {
	const sequence = c?.solveSeq;
	let checkpoint: StoppedSolve | undefined;
	let running = true;
	let phase = 'Solving';
	let samples: Sample[] = [];
	// POUNCE's constraint tolerance, separate from the final power balance check.
	const constraintTolerance = settings.effective.accuracy === 'tight' ? 1e-10 : 1e-8;
	try {
		const outcome = await solveAcOpfModuleControlled(url, input, {
			signal,
			settings: settings.effective,
			edits: { deltas, rates },
			onProgress: c
				? (event) => {
						if (!running || sequence !== c.solveSeq || signal.aborted) return;
						if (event.event === 'checkpoint') {
							checkpoint = event.point;
						} else if (event.event === 'phase') {
							phase =
								event.label === 'base solve'
									? 'Solving'
									: event.label.replace(/^recovery attempt (\d+)$/, 'Retrying (attempt $1)');
							samples = [];
							if (c.acOpfProgress) {
								c.acOpfProgress = { ...c.acOpfProgress, phase, samples, primal: Number.NaN };
							}
						} else {
							// Restoration solves a different problem. Start a fresh line when
							// regular iterations resume, or after a gap in the reported values.
							const primal = event.primal_infeasibility;
							samples =
								!event.restoration && Number.isFinite(primal) && primal >= 0
									? [...samples.slice(1 - MAX_SAMPLES), { iter: event.iteration, inf_pr: primal }]
									: [];
							c.acOpfProgress = {
								phase: event.restoration ? 'Recovering feasibility' : phase,
								iteration: event.iteration,
								elapsed: event.elapsed_s,
								primal,
								samples,
								constraintTolerance
							};
						}
					}
				: undefined
		});
		signal.throwIfAborted();
		if (outcome.kind === 'solved') return outcome.response;
		if (c && sequence === c.solveSeq) c.acOpfStopped = outcome.stopped;
		throw new DOMException('AC OPF stopped', 'AbortError');
	} finally {
		running = false;
		if (c && sequence === c.solveSeq) {
			if (signal.aborted) {
				const point = checkpoint ?? c.acOpfStopped;
				const last = c.acOpfProgress;
				if (point) {
					// Preserve the point's iteration and residual as a pair.
					c.acOpfStopped = last
						? { ...point, lastReport: { iteration: last.iteration, primal: last.primal } }
						: point;
				}
			}
			c.acOpfProgress = null;
		}
	}
}

export function stoppedWords(stop: AcOpfStop, hasResult: boolean): string {
	const why =
		stop.reason === 'time_limit'
			? ' at the time limit'
			: stop.reason === 'iteration_limit'
				? ' at the iteration limit'
				: '';
	const when = stop.iterations
		? ` after ${stop.iterations} iteration${stop.iterations === 1 ? '' : 's'}`
		: '';
	const residual =
		stop.max_violation == null ? '' : ` Largest residual ${stop.max_violation.toExponential(1)}.`;
	const shown = hasResult ? 'Showing the previous result.' : 'No solution was accepted.';
	if (stop.reason === 'requested') {
		let report = '';
		if (stop.lastReport) {
			const { iteration, primal } = stop.lastReport;
			const value = Number.isFinite(primal) ? `, infeasibility ${primal.toExponential(1)}` : '';
			report = ` Last report at iteration ${iteration}${value}.`;
		}
		const saved = stop.response
			? `Checkpoint at iteration ${stop.iterations}.${residual}`
			: 'No checkpoint was available.';
		return `AC OPF stopped.${report} ${saved} ${shown}`;
	}
	return `AC OPF stopped${why}${when}.${residual} ${shown}`;
}
