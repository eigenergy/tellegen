import { generateSynthetic, type Solution } from '@tellegen/engine';
import { getController, type LocalCase } from '@tellegen/svelte';
import { exampleIntegrity, publicRequest } from './public-cache.js';
import { gridPreset } from './demos/grid.js';

export type Generated = Awaited<ReturnType<typeof generateSynthetic>> & { solution?: Solution };
declare const __TELLEGEN_GRID_PRESET__: string | null;

export async function generateGrid(
	seed: number,
	first: boolean,
	signal: AbortSignal
): Promise<Generated> {
	const path = __TELLEGEN_GRID_PRESET__;
	const integrity = first && seed === gridPreset.request.seed && path && exampleIntegrity(path);
	if (path && integrity) {
		try {
			const response = await fetch(publicRequest(path, integrity), { signal });
			if (response.ok) {
				const { ingest, report, solution }: Omit<Generated, 'moduleJson'> = await response.json();
				if (report.provenance.seed === seed && ingest.module_json)
					return { ingest, report, solution, moduleJson: ingest.module_json };
			}
		} catch {
			// A missing or stale preset must not prevent local generation.
			signal.throwIfAborted();
		}
	}
	return generateSynthetic({ ...gridPreset.request, seed }, { signal });
}

// Agent access to a generated case always requires the same authorization
// as other local work, even before the first edit.
const grids = new WeakMap<LocalCase, { view: LocalCase['view']; seed: number }>();
export const isGeneratedGrid = (local: LocalCase) => grids.has(local);

export function generatedGrid() {
	const ctrl = getController();
	const { app } = ctrl;

	async function open(grid: Generated, signal: AbortSignal) {
		signal.throwIfAborted();
		const seed = grid.report.provenance.seed;
		const local = await ctrl.openBalancedModule({
			name: 'Synthetic grid · seed ' + seed,
			payload: grid.ingest,
			formulation: 'dcopf',
			publicExample: true,
			activate: false
		});
		signal.throwIfAborted();
		if (grid.solution) local.baseSolution = local.solution = grid.solution;
		grids.set(local, { view: local.view, seed });
		ctrl.addAndActivateLocal(local);
	}

	function visible() {
		const local = app.activeLocal;
		if (!local?.view || local.schematic || app.studyView) return;
		return grids.get(local)?.view === local.view ? local : undefined;
	}

	function fit() {
		const local = visible();
		if (local) void app.requestFrame(local.id);
	}

	function suggestion() {
		const local = visible();
		if (
			!local?.solution ||
			grids.get(local)?.seed !== gridPreset.request.seed ||
			local.formulation !== 'dcopf' ||
			local.perturbed ||
			local.solving ||
			local.failedCalculation ||
			local.acOpfStopped ||
			(local.solveBackend && local.solveMs == null) ||
			app.selectedBus !== null ||
			app.selectedBranch !== null
		)
			return;
		return gridPreset.comparison;
	}
	return { open, visible, fit, suggestion };
}
