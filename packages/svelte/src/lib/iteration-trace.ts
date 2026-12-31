import type { SolveEvent } from '@tellegen/engine';

/** One solver report. Phase names identify distinct subproblems. */
export interface IterationSample {
	iter: number;
	inf_pr: number;
	phase?: string;
	inf_du?: number;
	objective?: number;
	barrier?: number;
	elapsed_s?: number;
}

/** Shared by balanced and multiconductor OPF events. */
export function iterationSample(event: Extract<SolveEvent, { event: 'iteration' }>): IterationSample {
	return {
		iter: event.iteration,
		inf_pr: event.primal_infeasibility,
		inf_du: event.dual_infeasibility,
		objective: event.objective,
		barrier: event.barrier,
		elapsed_s: event.elapsed_s,
		phase: event.restoration ? 'Restoration' : 'Regular'
	};
}

/** Call once per report within an attempt. Keep snapshots immutable for reactive hosts. */
export function appendIteration<T extends IterationSample>(
	history: readonly T[],
	report: T,
	capacity = 96
): T[] {
	if (!Number.isSafeInteger(capacity) || capacity < 1) {
		throw new RangeError('Iteration capacity must be a positive integer');
	}
	return [...history.slice(Math.max(0, history.length + 1 - capacity)), report];
}

export const plotBounds = { left: 46, right: 292, top: 20, bottom: 82 };

type Segment = { points: string[]; x: number; y: number };

/** Project nonnegative residuals. Never join different problems or bridge missing data. */
export function iterationPlot(
	samples: readonly IterationSample[],
	tolerance: number | undefined,
	metric: 'inf_pr' | 'inf_du'
) {
	const live = tolerance !== undefined && Number.isFinite(tolerance) && tolerance > 0;
	const floor = live ? tolerance : 1e-9;
	const bottom = Math.log10(floor);
	let top = Math.max(0, Math.floor(bottom) + 1);
	let ordered = true;
	for (const [i, sample] of samples.entries()) {
		const value = sample[metric];
		if (value !== undefined && Number.isFinite(value) && value > 0) {
			top = Math.max(top, Math.ceil(Math.log10(value)));
		}
		if (
			!Number.isSafeInteger(sample.iter) ||
			sample.iter < 0 ||
			(i > 0 && sample.iter <= samples[i - 1].iter)
		) {
			ordered = false;
		}
	}

	// Some solvers restart numbering in restoration. Label the fallback axis explicitly.
	const first = ordered ? (samples[0]?.iter ?? 0) : 1;
	const last = ordered ? (samples.at(-1)?.iter ?? 0) : samples.length;
	const { left, right, top: yMin, bottom: yMax } = plotBounds;
	const segments: Segment[] = [];
	let segment: Segment | undefined;
	const phases: { name: string; x: number; at: number }[] = [];
	for (const [i, sample] of samples.entries()) {
		const at = ordered ? sample.iter : i + 1;
		const x = left + ((at - first) / Math.max(1, last - first)) * (right - left);
		const phase = sample.phase || 'Regular';
		if (phase !== phases.at(-1)?.name) {
			phases.push({ name: phase, x, at });
			segment = undefined;
		}
		const value = sample[metric];
		if (value === undefined || !Number.isFinite(value) || value < 0) {
			segment = undefined;
			continue;
		}
		const y = yMin + ((top - Math.log10(Math.max(floor, value))) / (top - bottom)) * (yMax - yMin);
		if (!segment) {
			segment = { points: [], x, y };
			segments.push(segment);
		}
		segment.points.push(`${x.toFixed(1)},${y.toFixed(1)}`);
	}
	return { live, first, last, ordered, top, floor, segments, phases };
}
