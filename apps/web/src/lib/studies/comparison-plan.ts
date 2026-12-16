import type { ComparisonSpec } from '@tellegen/svelte/webmcp';
import type { Kind, RankBy } from './comparison-format.js';

let key = 0;
export const newEdit = () => ({
	key: ++key,
	kind: 'bus' as Kind,
	ids: [] as string[],
	delta: 10,
	manual: false,
	target: ''
});
export const newAlternative = (name: string) => ({ key: ++key, name, edits: [newEdit()] });
export function initialPlan(caseId: string, formulation: string) {
	return {
		caseId,
		formulation,
		lastRun: undefined as string | undefined,
		grouped: false,
		kind: 'bus' as Kind,
		ids: [] as string[],
		delta: 10,
		scope: 'pick',
		manual: '',
		region: 'bay-area',
		area: undefined as number | undefined,
		polygon: '',
		alternatives: [newAlternative('Plan A'), newAlternative('Plan B')],
		priority: undefined as RankBy | undefined,
		useLimit: false,
		limit: 10
	};
}
export type Plan = ReturnType<typeof initialPlan>;
export function comparisonRequest(plan: Plan, rank: RankBy, prices: boolean): ComparisonSpec {
	const request: ComparisonSpec = { rank_by: rank };
	if (prices && plan.useLimit) request.max_lmp_stddev_ratio = 1 + plan.limit / 100;
	if (plan.grouped) {
		request.scenarios = plan.alternatives.map(({ name, edits }) => {
			const target = (edit: ReturnType<typeof newEdit>) => {
				const id = edit.manual ? edit.target.trim() : edit.ids[0];
				if (!id) throw new Error('Select equipment for each change in ' + name + '.');
				return id;
			};
			return {
				id: name.trim(),
				demand: edits
					.filter((e) => e.kind === 'bus')
					.map((e) => ({ bus_id: target(e), delta_mw: e.delta })),
				ratings: edits
					.filter((e) => e.kind === 'branch')
					.map((e) => ({ branch_id: target(e), delta_mw: e.delta }))
			};
		});
	} else {
		const sweep: NonNullable<ComparisonSpec['sweep']> = { kind: plan.kind, delta_mw: plan.delta };
		if (plan.scope === 'pick') sweep.ids = [...plan.ids];
		if (plan.scope === 'ids')
			sweep.ids = plan.manual
				.trim()
				.split(/[,\s]+/)
				.filter(Boolean);
		if (sweep.ids && !sweep.ids.length) throw new Error('Select at least one site.');
		if (plan.scope === 'area') sweep.area = plan.area;
		if (plan.scope === 'region') sweep.region = plan.region;
		if (plan.scope === 'polygon')
			sweep.polygon = plan.polygon
				.trim()
				.split(/\n+/)
				.map((line) => {
					const coordinates = line
						.trim()
						.split(/[,\s]+/)
						.map(Number);
					if (coordinates.length !== 2 || !coordinates.every(Number.isFinite))
						throw new Error('Enter one longitude and latitude per line.');
					return coordinates;
				});
		request.sweep = sweep;
	}
	return request;
}
