import {
	errorCode,
	openContingencyStudy,
	type BrowserContingencyStudy,
	type ContingencyDeck,
	type ContingencySettings
} from '@tellegen/engine';
import type { Controller } from '@tellegen/svelte';
import {
	DEFAULT_OUTPUT_BUDGET,
	TellegenToolError,
	type ContingencyInput,
	type TellegenWebMcpAdapter,
	type ToolPayload
} from '@tellegen/webmcp';
import { contingencyAttachment, loadContingencyInput } from '../contingency/input.svelte.js';
import type { CaseAccess } from './case-access.svelte.js';
import { ranked, readings } from './contingency-report.js';

export function settings(input: ContingencyInput, deck?: ContingencyDeck): ContingencySettings {
	const options = {
		rating: input.rating,
		threshold: input.threshold,
		islands: input.islands,
		monitor: { kv: input.monitor_kv, areas: input.monitor_areas }
	};
	const outages = { kv: input.outage_kv, areas: input.outage_areas };
	return input.mode === 'dc'
		? { mode: 'dc', options, outages, deck }
		: {
				mode: 'ac',
				setup: input.base_start ? { pf: { start: input.base_start } } : undefined,
				options: { ...options, prefilter: input.prefilter, base_rating: input.base_rating },
				outages,
				deck
			};
}

function denied(): never {
	throw new TellegenToolError('APPROVAL_REQUIRED', 'Host approval is required for this call.');
}

// Do not reveal file text, names or parser context, even in engine errors.
function failure(error: unknown): never {
	if (error instanceof TellegenToolError) throw error;
	switch (errorCode(error)) {
		case 'unsupported':
			throw new TellegenToolError(
				'FORMULATION_UNAVAILABLE',
				'Use a compatible engine with contingency support and dedicated workers.'
			);
		case 'out_of_range':
			throw new TellegenToolError(
				'OUTPUT_TOO_LARGE',
				'Reduce length or narrow the monitors and try again.'
			);
		case 'invalid_input':
		case 'invalid_request':
			throw new TellegenToolError(
				'INVALID_INPUT',
				'Check the selected contingencies, filters, ratings and attached files in the local contingency study.'
			);
		default:
			throw new TellegenToolError(
				'TOOL_FAILED',
				'The contingency study could not be completed. Check the case and solver in the local study.'
			);
	}
}

function attachRevision(result: ToolPayload, revision: string): ToolPayload {
	const data = { ...result, deck_revision: revision };
	if (JSON.stringify({ ok: true, data }).length <= DEFAULT_OUTPUT_BUDGET) return data;
	return {
		active: true,
		case_id: result.case_id,
		view: 'live_case',
		revision: result.revision,
		deck_revision: revision,
		output_truncated: true
	};
}

export function bindContingencyTools(
	adapter: TellegenWebMcpAdapter,
	ctrl: Controller,
	access: CaseAccess
) {
	const inspect = adapter.inspectCase;
	adapter.inspectCase = async (signal) => {
		if (!access.allowed) denied();
		const grant = access.authority.signal;
		const result = await inspect(signal);
		signal.throwIfAborted();
		if (!access.allowed || access.authority.signal !== grant || grant.aborted) denied();
		const c = ctrl.activeSolvable;
		if (!c || access.offer.live !== c || result.case_id !== c.id) return result;
		const attachment = contingencyAttachment(c);
		return attachment ? attachRevision(result, attachment.revision) : result;
	};

	const running = new WeakSet<AbortSignal>();
	adapter.contingency = async (input, caller) => {
		caller.throwIfAborted();
		if (!access.allowed || access.offer.id !== input.case_id) denied();
		const c = ctrl.activeSolvable;
		if (!c || access.offer.live !== c || ctrl.app.studyView || ctrl.app.activeMulti)
			throw new TellegenToolError(
				'CASE_UNAVAILABLE',
				'Select a live balanced network and call inspect_case.'
			);
		const grant = access.authority.signal;
		const pending = new AbortController();
		const signal = pending.signal;
		const cancel = () => pending.abort();
		function check() {
			if (
				!access.allowed ||
				grant.aborted ||
				access.authority.signal !== grant ||
				access.offer.live !== c
			)
				denied();
			signal.throwIfAborted();
			if (input.expected_revision !== access.offer.revision)
				throw new TellegenToolError(
					'STALE_REVISION',
					'Call inspect_case and use the current case revision.'
				);
		}
		check();
		if (running.has(grant))
			throw new TellegenToolError(
				'CASE_SOLVING',
				'Wait for the current contingency check to finish.'
			);
		running.add(grant);
		caller.addEventListener('abort', cancel, { once: true });
		grant.addEventListener('abort', cancel, { once: true });
		let study: BrowserContingencyStudy | undefined;
		try {
			const attachment = contingencyAttachment(c);
			if (input.deck_revision !== undefined && input.deck_revision !== attachment?.revision)
				throw new TellegenToolError(
					'STALE_REVISION',
					'Call inspect_case and confirm the attached file revision.'
				);
			const deck = input.deck_revision ? attachment?.deck : undefined;
			if (deck?.con !== undefined && (input.outage_kv || input.outage_areas))
				throw new TellegenToolError(
					'INVALID_INPUT',
					'Use automatic outage filters only without a named contingency file.'
				);
			const { moduleJson } = await loadContingencyInput(ctrl, c, signal);
			check();
			study = await openContingencyStudy(moduleJson, settings(input, deck), { signal });
			check();
			const info = study.inspect();
			if (input.action === 'screen') {
				if (input.start > info.total)
					throw new TellegenToolError(
						'INVALID_INPUT',
						'The requested range starts after the last contingency.'
					);
				const result = await study.screen({
					start: input.start,
					length: Math.min(input.length ?? 256, info.max_length),
					signal
				});
				check();
				return ranked(input, info, result);
			}
			const named = 'case' in input;
			if ((info.scope === 'list') !== named)
				throw new TellegenToolError(
					'INVALID_INPUT',
					'Select a branch from a sweep or a case position from the attached list.'
				);
			const target = named ? { case: input.case } : { branch: input.branch };
			const base = await study.operatingPoint({ signal });
			check();
			const fast = await study.detail(target, { signal });
			check();
			const post = input.verify ? await study.detail(target, { signal, verify: true }) : fast;
			check();
			return readings(input, info, base, post, input.verify ? fast : undefined);
		} catch (error) {
			check();
			failure(error);
		} finally {
			caller.removeEventListener('abort', cancel);
			grant.removeEventListener('abort', cancel);
			study?.dispose();
			running.delete(grant);
		}
	};
}
