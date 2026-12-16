import { exportNetworkCase, type ContingencyDeck } from '@tellegen/engine';
import type { Controller, SolvableCase } from '@tellegen/svelte';
import { caseRevision } from '@tellegen/svelte/webmcp';
import { TellegenToolError } from '@tellegen/webmcp';
import { createSubscriber } from 'svelte/reactivity';

export type ContingencyAttachment = Readonly<{
	deck: Readonly<ContingencyDeck>;
	revision: string;
}>;

// Case identity distinguishes closing and reopening the same file. A subscription
// to one case must stay valid when a different case receives an attachment.
function newSlot() {
	let changed: (() => void) | undefined;
	return {
		value: null as ContingencyAttachment | null,
		subscribe: createSubscriber((notify) => {
			changed = notify;
			return () => {
				changed = undefined;
			};
		}),
		notify: () => changed?.()
	};
}

const slots = new WeakMap<SolvableCase, ReturnType<typeof newSlot>>();

function slot(c: SolvableCase) {
	let current = slots.get(c);
	if (!current) {
		current = newSlot();
		slots.set(c, current);
	}
	return current;
}

export function contingencyAttachment(c: SolvableCase): ContingencyAttachment | null {
	const current = slot(c);
	current.subscribe();
	return current.value;
}

/** Installing the same files again creates a new grant boundary. */
export function setContingencyDeck(c: SolvableCase, deck: ContingencyDeck | null) {
	const current = slot(c);
	if (deck) {
		const copy = { ...deck };
		if (deck.includes) copy.includes = Object.freeze({ ...deck.includes });
		current.value = Object.freeze({ deck: Object.freeze(copy), revision: crypto.randomUUID() });
	} else {
		current.value = null;
	}
	current.notify();
	return current.value;
}

/** Materialize committed MW demand and rating edits in an independent study copy.
 * The screen starts from the case dispatch. A preview or a saved view cannot
 * supply the electrical input for a different live case. */
export async function loadContingencyInput(
	ctrl: Controller,
	c: SolvableCase,
	signal?: AbortSignal
) {
	signal?.throwIfAborted();
	const revision = caseRevision(c);
	const attachment = contingencyAttachment(c);
	const original = c.studyInputJson;
	function check() {
		signal?.throwIfAborted();
		if (ctrl.app.studyView || ctrl.app.activeMulti || ctrl.activeSolvable !== c)
			throw new TellegenToolError('STALE_CASE', 'Select the live balanced case and try again.');
		if (c.solving)
			throw new TellegenToolError('CASE_SOLVING', 'Wait for the case calculation to finish.');
		if (
			caseRevision(c) !== revision ||
			contingencyAttachment(c) !== attachment ||
			(original && original !== c.studyInputJson)
		)
			throw new TellegenToolError(
				'STALE_REVISION',
				'The case or study files changed. Retry on the current revision.'
			);
	}
	check();
	const input = await ctrl.ensureStudyInputJson(c);
	check();
	if (!input || input !== c.studyInputJson)
		throw new TellegenToolError(
			'CASE_DATA_UNAVAILABLE',
			'Open the balanced electrical case to screen outages.'
		);
	const deltas = { ...ctrl.caseDeltas(c) };
	const rates = { ...ctrl.caseRatings(c) };
	const edited =
		Object.values(deltas).some((v) => v !== 0) || Object.values(rates).some((v) => v !== 0);
	const moduleJson = edited
		? (await exportNetworkCase(input, { deltas, rates }, 'pio-module')).text
		: input;
	check();
	if (input !== c.studyInputJson)
		throw new TellegenToolError(
			'STALE_REVISION',
			'The source module changed. Retry on the current revision.'
		);
	return { moduleJson, revision, attachment };
}
