import { solveResponseToSolution, type StudyView } from '@tellegen/engine';

/** Preserve the solve's rating provenance when reading nullable study fields. */
export function studyDiagramSolution(view: StudyView) {
	return solveResponseToSolution({
		formulation: view.formulation,
		status: view.status,
		objective: view.objective,
		lmp: view.lmp,
		vm: view.vm,
		va: view.va,
		w: view.w,
		flows: view.flows?.map((f) => ({
			branch: f.branch,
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
		})),
		dispatch: view.dispatch
	});
}
