import { solveAcOpfModuleControlled, type ResolvedSettings, type StoppedSolve } from '@tellegen/engine';
import type { SolvableCase } from '../state.svelte.js';

/** Live samples stay separate from the complete record of the displayed solution. */
export interface AcOpfProgress {
	phase: string;
	iteration: number;
	elapsed: number;
	primal: number;
}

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
	let phase = 'Solving';
	try {
		const outcome = await solveAcOpfModuleControlled(url, input, {
			signal,
			settings: settings.effective,
			edits: { deltas, rates },
			onProgress: c
				? (event) => {
						if (sequence !== c.solveSeq || signal.aborted) return;
						if (event.event === 'checkpoint') {
							checkpoint = event.point;
						} else if (event.event === 'phase') {
							phase =
								event.label === 'base solve'
									? 'Solving'
									: event.label.replace(/^recovery attempt (\d+)$/, 'Retrying (attempt $1)');
							if (c.acOpfProgress) c.acOpfProgress = { ...c.acOpfProgress, phase };
						} else {
							c.acOpfProgress = {
								phase: event.restoration ? 'Recovering feasibility' : phase,
								iteration: event.iteration,
								elapsed: event.elapsed_s,
								primal: event.primal_infeasibility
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
		if (c && sequence === c.solveSeq) {
			if (signal.aborted && checkpoint) c.acOpfStopped = checkpoint;
			c.acOpfProgress = null;
		}
	}
}

export function stoppedWords(stop: StoppedSolve, hasResult: boolean): string {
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
	return `AC OPF stopped${why}${when}.${residual} ${hasResult ? 'Showing the previous result.' : 'No solution was accepted.'}`;
}
