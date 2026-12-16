import {
	createTellegenWebMcpAdapter as bindAdapter,
	caseRevision,
	isDynamicsAttachment
} from '@tellegen/svelte/webmcp';
import { LocalCase, type Controller } from '@tellegen/svelte';
import { TellegenToolError, type MaybePromise, type ToolPayload } from '@tellegen/webmcp';
import type { StudyWorkspace } from '../studies/workspace.svelte.js';
import { createStudyAdapter } from '../studies/adapter.js';
import { bindContingencyTools } from './contingency.js';
import type { CaseAccess } from './case-access.svelte.js';
import { configuredComparisons } from '../studies/comparisons.js';
export { caseRevision, webMcpSessionId } from '@tellegen/svelte/webmcp';
export function createTellegenWebMcpAdapter(
	ctrl: Controller,
	planning: Parameters<typeof bindAdapter>[1],
	workspace: StudyWorkspace,
	access: CaseAccess
) {
	const service = configuredComparisons(ctrl);
	const adapter = bindAdapter(ctrl, planning, workspace, access.visible);
	const studies = createStudyAdapter(workspace);
	adapter.studies = {
		...studies,
		async execute(name, input, signal) {
			const result = await studies.execute(name, input, signal);
			if (name === 'inspect_study') return result;
			signal.throwIfAborted();
			// Evidence appends a record without projecting new geometry. Refresh
			// the same view so its revision also reflects the completed save.
			if (name === 'record_study_evidence' && ctrl.app.studyView?.studyId === result.id)
				await workspace.showView();
			access.review.recordStudy(signal, result);
			return result;
		}
	};
	const receipt = async (signal: AbortSignal, work: Promise<ToolPayload> | ToolPayload) => {
		const result = await work;
		access.review.record(signal, result);
		return result;
	};
	const editable =
		<T>(run: (input: T, signal: AbortSignal) => MaybePromise<ToolPayload>) =>
		async (input: T, signal: AbortSignal) => {
			const c = ctrl.activeSolvable;
			const previous = c && { demand: { ...c.deltas }, ratings: { ...c.ratings } };
			const formulation = c?.formulation;
			const result = await run(input, signal);
			if (c && previous && ctrl.activeSolvable === c && caseRevision(c) === result.revision)
				result.undo_job_id = service.recordApplied(c, previous, formulation);
			return receipt(signal, result);
		};
	adapter.updateCase = editable(adapter.updateCase);
	adapter.resetCase = editable(adapter.resetCase);
	if (adapter.files) {
		const attach = adapter.files.importCase;
		adapter.files.importCase = async (input, signal) => {
			if (isDynamicsAttachment(input.fileName)) {
				const target = ctrl.app.activeLocal;
				const previous = target && ctrl.dynamics.attachments[target.id];
				const revision = target && caseRevision(target);
				try {
					return await receipt(signal, attach(input, signal));
				} catch (error) {
					// The dynamics loader can install an attachment before reporting
					// an error. Preserve Undo for that exact rejected replacement.
					const next = target && ctrl.dynamics.attachments[target.id];
					if (
						target &&
						ctrl.app.activeLocal === target &&
						next &&
						next !== previous &&
						next.status === 'failed' &&
						next.fileName === input.fileName &&
						next.text === input.text &&
						revision === caseRevision(target)
					)
						access.review.record(signal, { revision });
					throw error;
				}
			}
			// Use the file picker's parser, but bind the receipt to its own
			// activation. Never scan the open case list or global activity log.
			const opened: ToolPayload[] = [];
			await ctrl.ingestFiles([new File([input.text], input.fileName)], undefined, {
				signal,
				opened(c) {
					access.review.recordImport(signal, c);
					opened.push({
						case_id: c.id,
						kind: c instanceof LocalCase ? 'local' : 'distribution',
						calculation:
							c instanceof LocalCase
								? 'balanced'
								: c.mcPfSupported
									? 'multiconductor_ac_pf'
									: 'display_only'
					});
				}
			});
			signal.throwIfAborted();
			if (opened.length !== 1)
				throw new TellegenToolError(
					'IMPORT_FAILED',
					'The submitted text could not be opened as a case.'
				);
			return { case_id: opened[0].case_id, view: 'live_case', opened };
		};
	}
	if (adapter.simulateDynamics) {
		const simulate = adapter.simulateDynamics;
		adapter.simulateDynamics = (input, signal) => receipt(signal, simulate(input, signal));
	}
	if (adapter.settings) {
		const run = adapter.settings;
		adapter.settings = (input, signal) => receipt(signal, run(input, signal));
	}
	if (adapter.solveMulticonductorPowerFlow) {
		const solve = adapter.solveMulticonductorPowerFlow;
		adapter.solveMulticonductorPowerFlow = (input, signal) => receipt(signal, solve(input, signal));
	}
	if (adapter.comparison) {
		const run = adapter.comparison;
		adapter.comparison = (name, input, signal) => receipt(signal, run(name, input, signal));
	}
	// Registration itself must not reveal whether a private file has a
	// usable network, a solution or a pending proposal.
	if (adapter.planning) {
		const inspect = adapter.inspectCase;
		adapter.inspectCase = async (signal) => {
			const result = await inspect(signal);
			const staged = result.staged_proposal;
			if (staged && typeof staged === 'object' && !Array.isArray(staged))
				staged.approval_required = true;
			return result;
		};
		const available = adapter.planning.planningAvailable;
		adapter.planning.planningAvailable = () => access.allowed && available();
		const apply = adapter.planning.applyCapacityPlan;
		adapter.planning.applyCapacityPlan = (input, signal) => receipt(signal, apply(input, signal));
	}
	adapter.saveAnalysis = async (input, signal) => {
		signal.throwIfAborted();
		const id = await workspace.saveComparison(
			String(input.title),
			String(input.job_id),
			input.scenario_ids as string[],
			signal
		);
		return { analysis_id: id };
	};
	bindContingencyTools(adapter, ctrl, access);
	return adapter;
}
