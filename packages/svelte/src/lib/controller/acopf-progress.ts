import {
	solveAcOpfModuleControlled,
	type ResolvedSettings,
	type StoppedSolve
} from '@tellegen/engine';
import {
	LIVE_REPORTS,
	iterationSample,
	type IterationSample,
	type IterationTrace
} from '../iteration-trace.js';
import type { SolvableCase } from '../state.svelte.js';

/** Live samples stay separate from the complete record of the displayed solution. */
export interface AcOpfProgress {
	phase: string;
	iteration: number;
	elapsed: number;
	primal: number;
	samples: readonly IterationSample[];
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
	const history: IterationSample[] = [];
	let attempt: string | undefined;
	let start = 0;
	let nextPaint = 0;
	let totalIterations: number | undefined;
	let result: IterationTrace['outcome'] = 'failed';
	// POUNCE's constraint tolerance, separate from the final power balance check.
	const constraintTolerance = settings.effective.accuracy === 'tight' ? 1e-10 : 1e-8;
	try {
		const outcome = await solveAcOpfModuleControlled(url, input, {
			signal,
			settings: settings.effective,
			edits: { deltas, rates },
			everyIteration: !!c,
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
							start = history.length;
							attempt = event.label;
							nextPaint = 0;
							if (c.acOpfProgress) {
								c.acOpfProgress = { ...c.acOpfProgress, phase, samples: [], primal: Number.NaN };
							}
						} else {
							const primal = event.primal_infeasibility;
							const sample = iterationSample(event);
							if (attempt) sample.attempt = attempt;
							history.push(sample);
							// Keep the hot path free of reactive writes between repaints.
							if (event.elapsed_s + 1e-9 < nextPaint) return;
							nextPaint = event.elapsed_s + 0.1;
							c.acOpfProgress = {
								phase: event.restoration ? 'Recovering feasibility' : phase,
								iteration: event.iteration,
								elapsed: event.elapsed_s,
								primal,
								samples: history.slice(Math.max(start, history.length - LIVE_REPORTS)),
								constraintTolerance
							};
						}
					}
				: undefined
		});
		signal.throwIfAborted();
		if (outcome.kind === 'solved') {
			const counts = outcome.response.iterations;
			if (counts && 'total_nlp_iterations' in counts) totalIterations = counts.total_nlp_iterations;
			result = 'solved';
			return outcome.response;
		}
		result = outcome.stopped.reason === 'requested' ? 'cancelled' : outcome.stopped.reason;
		if (c && sequence === c.solveSeq) c.acOpfStopped = outcome.stopped;
		throw new DOMException('AC OPF stopped', 'AbortError');
	} finally {
		running = false;
		if (c && sequence === c.solveSeq) {
			c.acOpfTrace = {
				samples: history,
				totalIterations,
				constraintTolerance,
				outcome: signal.aborted ? 'cancelled' : result
			};
			if (signal.aborted) {
				const point = checkpoint ?? c.acOpfStopped;
				const last = history.at(-1);
				if (point) {
					// Preserve the point's iteration and residual as a pair.
					c.acOpfStopped = last
						? { ...point, lastReport: { iteration: last.iter, primal: last.inf_pr } }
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
