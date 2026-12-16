import { getController, getPanelLayout, getUiConfig, type LocalCase } from '@tellegen/svelte';
import type { Layer } from '@deck.gl/core';
import { fitCamera } from '../demos/shared/camera.js';
import { region, transfers, type Generated } from './geography.js';

export function michiganMap() {
	const ctrl = getController();
	const { app } = ctrl;
	const layout = getPanelLayout();
	const ui = getUiConfig();
	// Only the exact geometry opened by this preset gets the local reference
	// map. A file, a sidecar or a restored view cannot opt in through its name.
	const scenes = new WeakMap<
		LocalCase,
		{ view: LocalCase['view']; layers: () => Layer[]; example: boolean }
	>();
	const covered = () => ({
		top: layout.top,
		left: layout.compact ? 0 : layout.dockWidth('left') + 16,
		right: layout.compact ? 0 : layout.dockWidth('right') + 16,
		bottom: Math.max(app.sheetInset, app.dockInset, 48)
	});

	async function open(grid: Generated, signal: AbortSignal) {
		const { mapLayers } = await import('./layers.js');
		if (signal.aborted) return;
		// No public-example designation. The local layers need neither remote
		// tiles nor a change to case or tool permissions.
		const local = await ctrl.openBalancedModule({
			name: 'Synthetic grid · seed ' + grid.report.provenance.seed,
			payload: grid.ingest,
			formulation: 'dcopf',
			activate: false
		});
		if (signal.aborted) return;
		const view = local.view;
		if (view) {
			const links = transfers(view, grid.report);

			scenes.set(local, {
				view,
				example: String(grid.report.provenance.seed) === '42' && view.buses.length === 60,
				layers: () =>
					mapLayers(
						view,
						links,
						covered(),
						ui.theme === 'dark',
						layout.compact ? layout.viewportWidth : null
					)
			});
		}
		ctrl.addAndActivateLocal(local, { frame: !view });
		// Allow the new dock or sheet to report its measured size before fitting.
		await new Promise<void>((done) =>
			requestAnimationFrame(() => requestAnimationFrame(() => done()))
		);
		if (
			signal.aborted ||
			!view ||
			local.view !== view ||
			app.activeLocal !== local ||
			local.schematic ||
			app.studyView
		)
			return;

		fit();
	}

	function scene() {
		const local = app.activeLocal;
		if (!local || local.schematic || app.studyView) return;
		const scene = scenes.get(local);
		if (scene && scene.view === local.view) return scene;
	}

	function fit() {
		const local = app.activeLocal;
		if (!local || !scene()) return;
		const { viewportWidth: width, viewportHeight: height } = layout;
		const insets = covered();
		const box = {
			left: insets.left,
			top: insets.top,
			right: width - insets.right,
			bottom: height - insets.bottom
		};
		if (box.right - box.left < 96 || box.bottom - box.top < 96) {
			void app.requestFrame(local.id);
			return;
		}
		app.requestCamera({
			...fitCamera(region, box, { left: 0, top: 0, right: width, bottom: height }),
			bearing: 0,
			pitch: 0
		});
	}

	function layers() {
		return scene()?.layers() ?? [];
	}

	// These are inputs. Both trials run against the user's actual baseline.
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
	return { open, layers, fit, suggestion };
}
