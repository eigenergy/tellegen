import { getController, type LocalCase } from '@tellegen/svelte';
import type { Layer } from '@deck.gl/core';
import { transfers, type Generated } from './geography.js';

// This preset has a public map. Keep user-generated studies behind the same
// agent permission as other local work, even before the first edit.
const grids = new WeakMap<
	LocalCase,
	{ view: LocalCase['view']; example: boolean; layers: Layer[] }
>();
export const isGeneratedGrid = (local: LocalCase) => grids.has(local);

export function michiganMap() {
	const ctrl = getController();
	const { app } = ctrl;

	async function open(grid: Generated, signal: AbortSignal) {
		if (signal.aborted) return;
		const local = await ctrl.openBalancedModule({
			name: 'Synthetic grid · seed ' + grid.report.provenance.seed,
			payload: grid.ingest,
			formulation: 'dcopf',
			publicExample: true,
			activate: false
		});
		if (signal.aborted) return;
		// Only the integrity-checked preset includes a solved point. Any edit
		// uses the regular interactive engine, just like other public examples.
		if (grid.solution) local.baseSolution = local.solution = grid.solution;
		const view = local.view;
		if (view) {
			const layers: Layer[] = [];
			// A planned DC tie isn't an AC branch in the solved network.
			const links = transfers(view, grid.report);
			if (links.length) {
				const { PathLayer } = await import('@deck.gl/layers');
				if (signal.aborted) return;
				layers.push(
					new PathLayer({
						id: 'michigan-transfers',
						data: links,
						getPath: (path) => path,
						getWidth: 3,
						widthUnits: 'pixels',
						getColor: [220, 124, 29]
					})
				);
			}
			grids.set(local, {
				view,
				example: String(grid.report.provenance.seed) === '42' && view.buses.length === 60,
				layers
			});
		}
		ctrl.addAndActivateLocal(local);
	}

	function scene() {
		const local = app.activeLocal;
		if (!local || local.schematic || app.studyView) return;
		const scene = grids.get(local);
		if (scene && scene.view === local.view) return scene;
	}

	function fit() {
		if (app.activeLocal && scene()) void app.requestFrame(app.activeLocal.id);
	}

	function suggestion() {
		const local = app.activeLocal;
		if (
			!scene()?.example ||
			!local?.solution ||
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
		return { sites: ['Grand Rapids', 'Kalamazoo'], delta: 250 };
	}
	return { open, scene, fit, suggestion };
}
