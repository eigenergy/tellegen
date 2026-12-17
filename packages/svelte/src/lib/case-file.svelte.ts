import type { PowerIoDiagnostic } from '@tellegen/engine';
import type { Controller } from './controller.svelte.js';
import { CASE_EXPORT_FORMATS } from './export-formats.js';
import type { LocalCase } from './state.svelte.js';

/** The File actions of a local case: save, export and layout download. The
 * header's File menu and the Network panel's File list on a phone both run
 * these, so the two offer the same actions under the same conditions. */
export class CaseFileActions {
	readonly formats = CASE_EXPORT_FORMATS;
	/** An action is running; the others wait for it. */
	busy = $state(false);
	/** What the last export could not carry over, and the case it exported. */
	#notes = $state.raw<{ id: string; list: PowerIoDiagnostic[] } | null>(null);

	constructor(
		private ctrl: Controller,
		private onAction?: (action: 'export') => void
	) {}

	/** What the last export of this case could not carry over, for the Log. */
	diagnostics(lc: LocalCase | null | undefined): PowerIoDiagnostic[] {
		const notes = this.#notes;
		return lc && notes && notes.id === lc.id ? notes.list : [];
	}
	/** The case has a network to save. */
	canSave(lc: LocalCase): boolean {
		return !!(lc.summary && lc.studyInputJson);
	}
	/** Why the case cannot be saved or exported now; null when it can. */
	unavailable(lc: LocalCase): string | null {
		return this.canSave(lc) ? this.ctrl.caseExportUnavailableReason(lc) : 'Not available';
	}
	/** The case has a solution that saves with it. */
	hasSolution(lc: LocalCase): boolean {
		return lc.formulation === 'dcopf' && !!lc.solution;
	}
	/** The name of the layout download, or null when the case has no layout. */
	layoutLabel(lc: LocalCase): string | null {
		if (!lc.view && !lc.diagram) return null;
		return lc.displayMode === 'diagram' ? 'Save drawing' : 'Save geography';
	}
	/** The name of the action that places the case on the map, or null when
	 * its positions come from its file. */
	placeLabel(lc: LocalCase): string | null {
		if (lc.displayMode === 'diagram' || !lc.topology || lc.coordsKind === 'file') return null;
		return lc.coordsKind === 'synthetic_pending'
			? 'Place on map'
			: lc.coordsKind === 'geofile'
				? 'Place manually'
				: 'Move layout';
	}

	private async run(action: () => Promise<unknown>) {
		this.onAction?.('export');
		this.busy = true;
		try {
			await action();
		} finally {
			this.busy = false;
		}
	}
	saveCase = (lc: LocalCase) =>
		this.run(() => {
			this.#notes = null;
			return this.ctrl.saveCaseModule(lc);
		});
	saveSolution = (lc: LocalCase) =>
		this.run(() => {
			this.#notes = null;
			return this.ctrl.saveSolutionModule(lc);
		});
	exportCase = (lc: LocalCase, token: string) =>
		this.run(async () => {
			this.#notes = { id: lc.id, list: await this.ctrl.exportCaseAs(lc, token) };
		});
	downloadLayout = (lc: LocalCase) => this.run(() => this.ctrl.downloadGeoLayer(lc));
}
