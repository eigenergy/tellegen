import type { CapacityPlanOutcomeJson, CapacityPlanSpecJson } from '@tellegen/engine';

/** Optional host-owned persistence and approval boundaries. The adapter never creates a store,
 * writes browser storage, or approves a proposal on the host's behalf. */
export interface CapacityStudyBinding {
	studyId: string;
	revision: number;
	proposal: string;
	goal: string;
	base: string;
	state: string;
}

export interface CaseEvidenceContext {
	studyId: string;
	revision: number;
	state: string;
	goal: string | null;
	caseId: string;
	caseRevision: string;
}

export interface CapacityPlanActivity {
	id: string;
	proposalId: string | null;
	caseId: string;
	sessionId: string;
	sourceDigest: string;
	revision: string;
	formulation: string;
	spec: CapacityPlanSpecJson;
	outcome: CapacityPlanOutcomeJson;
	displayProposal: { branchId: string; deltaMw: number }[];
	decision: 'pending' | 'applied' | 'rejected' | 'expired' | 'no_change';
	startedAt: number;
	durationMs: number;
	undo?: { jobId: string; revision: string };
}

export interface StagedCapacityProposal {
	study?: CapacityStudyBinding;
	proposalId: string;
	activityId: string;
	caseId: string;
	sessionId: string;
	revision: string;
	changes: { branchId: string; legacyId: number; deltaMw: number }[];
	createdAt: number;
}

export interface PlanningActivityStore {
	readonly entries: readonly CapacityPlanActivity[];
	readonly proposal: StagedCapacityProposal | null;
	/** Supplying this hook opts into a host-owned approval step before Apply. */
	isApproved?(proposal: StagedCapacityProposal): boolean;
	stage(proposal: StagedCapacityProposal): void;
	append(activity: CapacityPlanActivity): void;
	commitApplied(proposal: StagedCapacityProposal, undo?: CapacityPlanActivity['undo']): void;
	subscribe(listener: () => void): () => void;
}

/** Planning hosts with a separate approval step can check it directly. */
export interface WebMcpPlanningHost extends PlanningActivityStore {
	isApproved(proposal: StagedCapacityProposal): boolean;
}

export interface WebMcpStudyHost {
	readonly document: { id: string; revision: number } | null;
	captureCaseEvidence(): CaseEvidenceContext | null;
	recordCaseEvidence(
		context: CaseEvidenceContext,
		tool: string,
		input: unknown,
		result: unknown,
		signal: AbortSignal
	): Promise<void>;
	planCapacity(
		spec: CapacityPlanSpecJson,
		caseId: string,
		revision: string,
		signal: AbortSignal,
		elements: Readonly<Record<string, number>>
	): Promise<{ outcome: CapacityPlanOutcomeJson; binding: CapacityStudyBinding }>;
	applyCapacity(
		binding: CapacityStudyBinding,
		applyToLiveCase: () => boolean,
		signal: AbortSignal
	): Promise<unknown>;
}
