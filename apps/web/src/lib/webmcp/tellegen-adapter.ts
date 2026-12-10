import { createTellegenWebMcpAdapter as bindAdapter } from '@tellegen/svelte/webmcp';
import type { Controller } from '@tellegen/svelte';
import type { StudyWorkspace } from '../studies/workspace.svelte.js';
import { configuredComparisons } from '../studies/comparisons.js';
export { caseRevision, webMcpSessionId } from '@tellegen/svelte/webmcp';
export function createTellegenWebMcpAdapter(
	ctrl: Controller,
	planning: Parameters<typeof bindAdapter>[1],
	workspace: StudyWorkspace
) {
	configuredComparisons(ctrl);
	const adapter = bindAdapter(ctrl, planning, workspace);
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
	return adapter;
}
