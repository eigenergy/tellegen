import { solveResponseToSolution, type StudyView } from '@tellegen/engine';

/** Preserve the solve's rating provenance when reading nullable study fields. */
export function studyDiagramSolution(view: StudyView) {
	return solveResponseToSolution({
		...view,
		initialization: view.initialization
			? { ...view.initialization, restart: view.initialization.restart ?? undefined }
			: undefined,
		diagnostics: view.diagnostics?.map((d) => ({ ...d, unserved_mw: d.unserved_mw ?? undefined })),
		constraints: view.constraints?.map((c) => ({
			...c,
			lower: c.lower ?? undefined,
			upper: c.upper ?? undefined,
			shadow_price: c.shadow_price ?? undefined
		})),
		branch_constraints: view.branch_constraints?.map((c) => ({
			...c,
			relief_per_mw: c.relief_per_mw ?? undefined
		})),
		flows: view.flows?.map((f) => ({
			branch: f.branch,
			uid: f.uid ?? undefined,
			pf: f.pf,
			loading: f.loading,
			loading_info: f.loading_info
				? {
						basis: f.loading_info.basis,
						rating: f.loading_info.rating ?? undefined,
						rating_source: f.loading_info.rating_source ?? undefined,
						limiting_end: f.loading_info.limiting_end ?? undefined
					}
				: undefined,
			qf: f.qf ?? undefined,
			pt: f.pt ?? undefined,
			qt: f.qt ?? undefined
		}))
	});
}
