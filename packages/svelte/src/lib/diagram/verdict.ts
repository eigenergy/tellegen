/** The result's key numbers and the solver's one-word status. Pure, so the wording is tested
 * without a renderer. */

import { formulationLabel } from '../format.js';
import type { BranchConstraintResult, Formulation, ObjectiveKind } from '@tellegen/engine';

export type VerdictTone = 'ok' | 'warning' | 'failure' | 'pending';

export interface Verdict {
	text: string;
	tone: VerdictTone;
}

/** Both saved views and live solutions carry the solver's diagnostics.
 * The wire status alone does not distinguish reduced tolerances. */
export function resultStatus(
	solution?: {
		status?: string | null;
		diagnostics?: readonly { code: string }[] | null;
	} | null
) {
	return solution?.diagnostics?.some((d) => d.code === 'reduced_accuracy')
		? 'reduced_accuracy'
		: solution?.status;
}

/**
 * Name a result consistently in the network and in saved studies. A power
 * flow converges, while an optimiser reports feasibility or optimality.
 */
export function solutionLabel(
	solution: Parameters<typeof resultStatus>[0],
	calculation: Formulation | null
): string {
	const status = resultStatus(solution);
	return calculation === 'acpf' && cleanStatus(status) ? 'Converged' : statusWords(status);
}

/** Raw solver status strings mapped to plain words. Unknown strings fall back to their own
 * words, spaced and sentence-cased, so a new solver status still reads. */
const STATUS_WORDS: Record<string, string> = {
	optimal: 'Optimal',
	feasible: 'Feasible',
	converged: 'Converged',
	not_converged: 'Did not converge',
	infeasible: 'Infeasible',
	unbounded: 'Unbounded',
	solve_succeeded: 'Optimal',
	solved_to_acceptable_level: 'Acceptable',
	restoration_failed: 'Stalled',
	maximum_iterations_exceeded: 'Iteration limit',
	infeasible_problem_detected: 'Infeasible',
	rank_deficient: 'Rank deficient'
};

export function statusWords(status: string | null | undefined): string {
	if (!status) return 'Not solved';
	const key = status
		.trim()
		.toLowerCase()
		.replace(/[\s-]+/g, '_');
	const known = STATUS_WORDS[key];
	if (known) return known;
	const words = key.replace(/_/g, ' ');
	return words.charAt(0).toUpperCase() + words.slice(1);
}

/** Statuses that mean the calculation found what it set out to. */
export function cleanStatus(status: string | null | undefined): boolean {
	return CLEAN.has(statusWords(status));
}
const CLEAN = new Set(['Optimal', 'Feasible', 'Converged']);

/** The solver's iteration count from either convergence record the engine returns: the
 * interior-point trace (an array) or the Newton summary (`{ count }`). */
export function iterationCount(record: unknown): number | null {
	if (Array.isArray(record)) return record.length > 0 ? record.length : null;
	if (record && typeof record === 'object' && 'count' in record) {
		const count = (record as { count: unknown }).count;
		return typeof count === 'number' && Number.isFinite(count) ? count : null;
	}
	return null;
}

/** Elapsed solve time: milliseconds below a second, seconds above. */
export function duration(ms: number): string {
	if (ms < 1000) return `${Math.round(ms)} ms`;
	return `${(ms / 1000).toFixed(ms < 10_000 ? 1 : 0)} s`;
}

const OPF = new Set<string>(['dcopf', 'socwr', 'acopf']);

/** Fractional display tolerance for loading comparisons and percentage labels. */
export const LOADING_TOLERANCE = 1e-5;

/** Only an enforced solver constraint can establish binding. A missing set of
 * flags carries different information from a solve reporting no binding lines. */
export function bindingBranches(
	formulation: string,
	constraints?: readonly Pick<BranchConstraintResult, 'branch' | 'enforced' | 'binding'>[] | null
): Set<number> | null {
	if (!OPF.has(formulation) || !constraints) return null;
	return new Set(constraints.filter((row) => row.enforced && row.binding).map((row) => row.branch));
}

/** The panel counts a power flow's overloads or an OPF's active limits.
 * The red line colour always includes both states. */
export function limitWords(formulation?: string | null): {
	lines: string;
	key: string;
} {
	return {
		lines: formulation === 'acpf' || formulation === 'dcpf' ? 'Lines over limit' : 'Lines at limit',
		key: 'At or over limit'
	};
}

export interface SolveVerdictInput {
	formulation: Formulation;
	solving: boolean;
	/** The latest solve ended without a result. */
	failed: boolean;
	/** The solver's own status for the result, when it reports one. */
	status?: string | null;
	/** The engine's failure text, when the solve failed. */
	failure?: string | null;
}

/** One short line on the solve: "Solving…", what failed, or a status that is not clean. Null
 * when the solve succeeded cleanly: the result's numbers say the rest. */
export function solveVerdict(input: SolveVerdictInput): Verdict | null {
	if (input.solving) return { text: 'Solving…', tone: 'pending' };
	if (input.failed) {
		const infeasible = /\binfeasib/i.test(`${input.failure ?? ''} ${input.status ?? ''}`);
		const what = infeasible
			? 'infeasible'
			: /converg/i.test(input.failure ?? '')
				? 'did not converge'
				: 'failed';
		return {
			text: `${formulationLabel(input.formulation)} ${what}`,
			tone: 'failure'
		};
	}
	return input.status != null && !cleanStatus(input.status)
		? { text: statusWords(input.status), tone: 'warning' }
		: null;
}

/** A saved state's result status, as for a live result: null when the result is clean (its
 * numbers say the rest), else one or two words. */
export function savedVerdict(input: { status?: string | null }): Verdict | null {
	if (!input.status) return { text: 'Not solved', tone: 'pending' };
	return cleanStatus(input.status) ? null : { text: statusWords(input.status), tone: 'warning' };
}

/** Dollars per hour, the unit of MATPOWER generator costs: whole dollars from $100 up. */
export function costPerHour(value: number): string {
	const digits = Math.abs(value) >= 100 ? 0 : 2;
	const amount = Math.abs(value).toLocaleString('en-US', {
		minimumFractionDigits: digits,
		maximumFractionDigits: digits
	});
	return `${value < 0 ? '−' : ''}$${amount}/h`;
}

/** A labelled number: the unit of every result summary. */
export interface Stat {
	label: string;
	value: string;
	/** A unit or short name after the value, such as $/MWh. */
	sub?: string;
	/** A short tooltip on the box. */
	title?: string;
	tone?: VerdictTone;
}

export interface ResultStatsInput {
	formulation: Formulation;
	/** A solve is running, so missing values are on their way. */
	solving?: boolean;
	objective: number | null;
	objectiveKind?: ObjectiveKind | null;
	/** Lines at their limit; null when the result does not say. */
	binding: number | null;
	/** Measured overloads can also occur in an OPF with unenforced or soft limits. */
	overloads?: number;
	/** Lowest and highest bus voltage (pu), for an AC power flow. */
	voltage?: { min: number; max: number } | null;
	/** Highest line loading as a fraction of rating, when known. */
	maxLoading?: number | null;
	/** Real power lost in the branches (MW), for an AC power flow. */
	losses?: number | null;
}

/** Keep enough decimals near the rating to distinguish a warning or overload
 * from operation at the limit. */
export function percent(fraction: number): string {
	const value = fraction * 100;
	const text = value.toFixed(1);
	if (text !== '100.0' || (fraction >= 1 - LOADING_TOLERANCE && fraction <= 1 + LOADING_TOLERANCE))
		return `${text}%`;
	const precise = value.toFixed(2);
	return `${precise === '100.00' ? value.toFixed(3) : precise}%`;
}

/** The key numbers of a result depend on the calculation. An OPF reports its
 * operational cost and the lines at their limit; AC power flow its losses, heaviest line, and
 * lowest and highest voltage (the list under the boxes counts and names lines over their limit);
 * DC power flow its heaviest line and the lines over their limit. A feasibility solve
 * shows line loading without economic metrics; an AC OPF that minimized losses reports the
 * losses it reached, in MW, in place of a cost. */
export function resultStats(input: ResultStatsInput): Stat[] {
	const missing = input.solving ? '…' : '—';
	const stats: Stat[] = [];
	const maxLoading = () => {
		const m = input.maxLoading;
		stats.push({
			label: 'Max loading',
			value: m == null ? missing : percent(m),
			tone: m != null && m >= 1 - LOADING_TOLERANCE ? 'failure' : 'ok'
		});
	};
	const megawatts = (mw: number | null | undefined) =>
		mw == null
			? missing
			: `${mw.toLocaleString('en-US', { minimumFractionDigits: 1, maximumFractionDigits: 1 })} MW`;
	const linesAtLimit = () => {
		const n = input.binding;
		stats.push({
			label: limitWords(input.formulation).lines,
			value: n === null ? missing : n.toLocaleString('en-US'),
			// A line at its limit is at 100% of its rating: red, as on the map.
			tone: n ? 'failure' : 'ok'
		});
	};
	if (OPF.has(input.formulation)) {
		if (input.objectiveKind === 'feasibility') {
			maxLoading();
			return stats;
		} else if (input.objectiveKind === 'losses') {
			// The objective is the losses themselves, in MW, not a cost.
			stats.push({ label: 'Losses', value: megawatts(input.objective) });
		} else {
			stats.push({
				label: 'Operational cost',
				value: input.objective === null ? missing : costPerHour(input.objective),
				// A relaxation's cost is a lower bound on the true operating cost.
				title: input.formulation === 'socwr' ? 'Lower bound on the AC OPF cost' : undefined
			});
		}
	} else if (input.formulation === 'acpf') {
		stats.push({ label: 'Losses', value: megawatts(input.losses) });
		maxLoading();
		const v = input.voltage;
		stats.push(
			{
				label: 'Lowest voltage',
				value: v ? `${v.min.toFixed(3)} pu` : missing
			},
			{
				label: 'Highest voltage',
				value: v ? `${v.max.toFixed(3)} pu` : missing
			}
		);
		return stats;
	} else {
		maxLoading();
	}
	linesAtLimit();
	if (OPF.has(input.formulation) && input.overloads)
		stats.push({
			label: 'Lines over limit',
			value: input.overloads.toLocaleString('en-US'),
			tone: 'failure'
		});
	return stats;
}
