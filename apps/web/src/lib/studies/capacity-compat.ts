import type { CapacityPlanOutcomeJson, CapacityPlanSpecJson } from '@tellegen/svelte';
import type { StudyBundle, StudyView } from '@tellegen/engine';
import type { GoalDraft } from './workspace.svelte.js';

export type { CapacityStudyBinding } from '@tellegen/svelte/webmcp';

/** Compare the electrical goal independent of object key order and omitted
 * optional fields. Decision-array order determines the planner's edit vector. */
export function sameCapacityDefinition(left: unknown, right: unknown): boolean {
	const canonical = (value: unknown) =>
		JSON.stringify(value, (_key, item: unknown) =>
			item && typeof item === 'object' && !Array.isArray(item)
				? Object.fromEntries(
						Object.entries(item)
							.filter(([, v]) => v != null)
							.sort(([a], [b]) => a.localeCompare(b))
					)
				: item
		);
	return canonical(left) === canonical(right);
}

export function capacityGoal(
	spec: CapacityPlanSpecJson,
	elements: Readonly<Record<string, number>>
) {
	return {
		title: 'Capacity upgrade study',
		formulation: 'dcopf',
		request: 'Lower price',
		interpretation: `Lower weighted price at ${spec.objective.weights.length} buses with line capacity upgrades.`,
		objective: {
			kind: 'weighted_observable',
			operand: { Price: 'Active' },
			weights: spec.objective.weights.map((w) => ({ element: w.bus, weight: w.weight }))
		},
		decisions: {
			variables: spec.candidates.map((id) => {
				const element = elements[id];
				if (!Object.hasOwn(elements, id) || element === undefined)
					throw new Error(`Candidate ${id} has no matching source line`);
				return {
					id,
					element,
					intervention: 'branch_rating',
					lower: 0,
					upper: spec.max_increase_per_branch_mw,
					increment: spec.increment_mw,
					budget_weight: 1
				};
			}),
			total_budget: spec.budget_mw,
			max_changed_elements: spec.max_changed_lines,
			demand: null
		}
	} satisfies GoalDraft;
}

/** Preserve the capacity tool's response shape while the Study owns exact trials. */
export function capacityOutcome(
	bundle: StudyBundle,
	proposal: string,
	spec: CapacityPlanSpecJson
): CapacityPlanOutcomeJson {
	const d = bundle.document,
		record = d.experiments[proposal];
	if (!record?.start_state || !record.goal) throw new Error('Capacity Study has no starting state');
	// Count the solver runs for preparing the starting point separately from trial runs.
	const setupRunCount = Math.max(0, record.solve_count - record.trials.length);
	const view = (id: string) => JSON.parse(bundle.artifacts[d.states[id].view!].text) as StudyView;
	const phi = (id: string) => {
		const prices = new Map(view(id).lmp?.map((x) => [x.bus, x.value]));
		return spec.objective.weights.reduce((sum, w) => {
			const value = prices.get(w.bus);
			if (value === undefined) throw new Error(`Saved price is unavailable at bus ${w.bus}`);
			return sum + value * w.weight;
		}, 0);
	};
	const evidence = record.evidence.map((id) => JSON.parse(bundle.artifacts[id].text));
	const directions = evidence.find((e) => Array.isArray(e.directions))?.directions ?? [];
	const baseline = phi(record.start_state);
	let parentValue = baseline,
		parentChanges = spec.candidates.map(() => 0),
		iteration = -1;
	let acceptedValue = baseline,
		acceptedChanges = parentChanges,
		acceptedRunNumber = setupRunCount;
	const iterations = record.trials.map((trial, index) => {
		const details = JSON.parse(bundle.artifacts[trial.evidence[0]].text);
		if (details.iteration !== iteration) {
			iteration = details.iteration;
			parentValue = acceptedValue;
			parentChanges = acceptedChanges;
		}
		const predicted = (trial.predicted_value ?? parentValue) - parentValue;
		const exact = trial.exact_value == null ? null : trial.exact_value - parentValue;
		const error = exact === null ? null : Math.abs(exact - predicted);
		if (trial.accepted) {
			acceptedValue = trial.exact_value!;
			acceptedChanges = trial.changes;
			acceptedRunNumber = setupRunCount + index + 1;
		}
		return {
			gradient: (directions[iteration]?.gradient ?? []).map(
				(g: { decision: string; value: number }) => ({ branch: g.decision, value: g.value })
			),
			delta_mw: spec.candidates
				.map((branch, i) => ({ branch, delta_mw: trial.changes[i] - parentChanges[i] }))
				.filter((x) => Math.abs(x.delta_mw) > 1e-9),
			predicted_phi_delta: predicted,
			exact_phi_delta: exact,
			first_order_error: error,
			first_order_error_rel: error === null || exact === 0 ? null : error / Math.abs(exact!),
			accepted: trial.accepted,
			reason:
				trial.failure ??
				(trial.accepted
					? 'Accepted after the solver confirmed the improvement'
					: 'Candidate not selected')
		};
	});
	const selected = d.recommended_state ?? record.start_state;
	return {
		baseline: {
			phi: baseline,
			declared_objective: view(record.start_state).objective ?? 0,
			exact_solve: setupRunCount
		},
		exact_verified_result: {
			phi: phi(selected),
			declared_objective: view(selected).objective ?? 0,
			exact_solve: acceptedRunNumber
		},
		baseline_phi: baseline,
		final_phi: phi(selected),
		proposal: spec.candidates
			.map((branch, i) => ({ branch, delta_mw: acceptedChanges[i] }))
			.filter((x) => Math.abs(x.delta_mw) > 1e-9),
		spent_budget_mw: acceptedChanges.reduce((sum, x) => sum + Math.abs(x), 0),
		iterations,
		exact_solves: record.solve_count
	};
}
