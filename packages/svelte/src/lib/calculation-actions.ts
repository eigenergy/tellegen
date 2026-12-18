import { validateMcPfOptions, type Formulation } from '@tellegen/engine';
import type { TellegenUiConfig } from './context.svelte.js';
import type { Controller } from './controller.svelte.js';
import { calculationChoice } from './display.js';
import { formulationLabel } from './format.js';
import type { AppState, MulticonductorCase, SolvableCase } from './state.svelte.js';

/** The menu, palette and selector operate on the same editable network. */
export function calculationCase(ctrl: Controller): SolvableCase | null {
	const { app, activeSolvable } = ctrl;
	return !app.studyView && !app.activeWater && !app.activeMulti && activeSolvable?.network
		? activeSolvable
		: null;
}

export function calculationName(c: SolvableCase, id: Formulation) {
	return formulationLabel(id, id === c.formulation ? c.solution?.objective_kind : undefined);
}

export function calculationStatus(c: SolvableCase, ctrl: Controller) {
	const choice = calculationChoice(c);
	return choice.id === 'acopf' && ctrl.acOpfLoading
		? 'Loading…'
		: choice.starting
			? 'Starting…'
			: 'Solving…';
}

export function calculationActions(
	ctrl: Controller,
	current: () => SolvableCase | null,
	onAction: TellegenUiConfig['onAction']
) {
	/** A Run command may repeat a finished calculation. Selecting the checked
	 * radio is a no-op. A different choice can supersede pending validation. */
	function canRun(c: SolvableCase, id: Formulation, repeat = false): boolean {
		const choice = calculationChoice(c);
		return (
			current() === c &&
			!c.solving &&
			(choice.id !== id || (repeat && !choice.busy)) &&
			ctrl.calculationOffered(c, id)
		);
	}

	function choose(c: SolvableCase, id: Formulation, repeat = false) {
		if (!canRun(c, id, repeat)) return;
		onAction?.('analysis');
		void ctrl.chooseCalculation(c, id);
	}

	function stop(c: SolvableCase) {
		if (c !== current() || !calculationChoice(c).busy || !ctrl.canCancelSettings(c)) return;
		onAction?.('stop');
		ctrl.cancelSettings(c);
	}

	return { canRun, choose, stop };
}

/** Match the distribution controls, including their energized-only scope. */
export function powerFlowCase(app: AppState): MulticonductorCase | null {
	const c = app.activeMulti;
	return c &&
		!app.studyView &&
		!app.activeWater &&
		!c.dispatch.active &&
		c.mcPfSupported &&
		!validateMcPfOptions(c.mcOptions)
		? c
		: null;
}
