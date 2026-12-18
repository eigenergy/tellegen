import type { PowerIoDiagnostic } from '@tellegen/engine';
import type { TellegenUiConfig } from './context.svelte.js';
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
		private config: Pick<TellegenUiConfig, 'caseFiles' | 'onAction'>
	) {}

	get enabled(): boolean {
		return this.config.caseFiles !== false;
	}

	get active(): LocalCase | null {
		const app = this.ctrl.app;
		return app.studyView || app.activeMulti || app.activeWater || app.active
			? null
			: app.activeLocal;
	}

	/** What the last export of this case could not carry over, for the Log. */
	diagnostics(lc: LocalCase | null | undefined): PowerIoDiagnostic[] {
		const notes = this.#notes;
		return lc && notes && notes.id === lc.id ? notes.list : [];
	}
	canSave(lc: LocalCase): boolean {
		return this.enabled && lc === this.active && !!(lc.summary && lc.studyInputJson);
	}

	unavailable(lc: LocalCase | null): string | null {
		if (!lc || !this.canSave(lc))
			return this.ctrl.app.studyView
				? 'A saved study is open'
				: 'Open a case file to save or export it';
		return this.busy ? 'An export is in progress' : this.ctrl.caseExportUnavailableReason(lc);
	}

	/** Keep Save solution visible when the last run failed or edits made it stale. */
	offersSolution(lc: LocalCase): boolean {
		return this.canSave(lc) && lc.formulation === 'dcopf';
	}

	solutionUnavailable(lc: LocalCase): string | null {
		return (
			this.unavailable(lc) ??
			(this.ctrl.inspectedPoint
				? 'Leave contingency inspection to save the base solution'
				: this.ctrl.canSaveSolution(lc)
					? null
					: 'Solve the current DC OPF case before saving')
		);
	}

	layoutLabel(lc: LocalCase): string | null {
		if (!this.canSave(lc) || (!lc.view && !lc.diagram)) return null;
		return lc.displayMode === 'diagram' ? 'Save drawing' : 'Save geography';
	}

	/** The name of the action that places the case on the map, or null when
	 * its positions come from its file. */
	placeLabel(lc: LocalCase): string | null {
		if (
			lc !== this.active ||
			lc.displayMode === 'diagram' ||
			!lc.topology ||
			lc.coordsKind === 'file'
		)
			return null;
		return lc.coordsKind === 'synthetic_pending'
			? 'Place on map'
			: lc.coordsKind === 'geofile'
				? 'Place manually'
				: 'Move layout';
	}

	move(lc: LocalCase) {
		if (!this.busy && this.placeLabel(lc)) this.ctrl.moveLocalCase(lc);
	}

	remove(lc: LocalCase) {
		if (!this.busy && lc === this.active) void this.ctrl.removeLocalCase(lc);
	}

	/** Recheck ownership on invocation, even for an already-open format submenu. */
	private async run(lc: LocalCase, action: () => Promise<unknown>) {
		if (this.busy || !this.canSave(lc)) return;
		this.busy = true;
		try {
			this.config.onAction?.('export');
			if (this.canSave(lc)) await action();
		} catch (error) {
			this.ctrl.app.reportError(error, { title: 'Export failed', stage: 'Export' });
		} finally {
			this.busy = false;
		}
	}

	saveCase(lc: LocalCase) {
		if (this.unavailable(lc)) return;
		return this.run(lc, () => {
			this.#notes = null;
			return this.ctrl.saveCaseModule(lc);
		});
	}

	saveSolution(lc: LocalCase) {
		if (this.solutionUnavailable(lc)) return;
		return this.run(lc, () => {
			this.#notes = null;
			return this.ctrl.saveSolutionModule(lc);
		});
	}

	exportCase(lc: LocalCase, token: string) {
		if (this.unavailable(lc) || !this.formats.some((format) => format.token === token)) return;
		return this.run(lc, async () => {
			this.#notes = { id: lc.id, list: await this.ctrl.exportCaseAs(lc, token) };
		});
	}

	downloadLayout(lc: LocalCase) {
		if (this.layoutLabel(lc)) return this.run(lc, () => this.ctrl.downloadGeoLayer(lc));
	}
}
