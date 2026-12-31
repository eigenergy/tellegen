<script lang="ts">
	import { diagnoseLiveCase } from '../controller/diagnose.js';
	import { caseRevision, resultPendingOrFailed } from '../controller/case-revision.js';
	import { getAppState, getController } from '../context.svelte.js';
	import {
		cleanStatus,
		resultStatus,
		costPerHour,
		duration,
		iterationCount,
		savedVerdict,
		solveVerdict,
		solutionLabel
	} from '../diagram/verdict.js';
	import { formulationLabel, objectiveKind, solveBackendLabel } from '../format.js';
	import IterationInspector from './IterationInspector.svelte';
	import IterationChart from './IterationChart.svelte';
	import LoadServiceDiagnosis from './LoadServiceDiagnosis.svelte';
	import { stoppedWords } from '../controller/acopf-progress.js';
	import type { LimitViolation } from '@tellegen/engine';
	import PanelFrame from './PanelFrame.svelte';

	/** Render inside another panel (the shell puts it in the Network panel)
	 * instead of registering a Solver panel of its own. */
	let { embedded = false }: { embedded?: boolean } = $props();
	let open = $state(true);

	const ctrl = getController();
	const app = getAppState();
	const saved = $derived(app.studyView);
	const active = $derived(ctrl.activeSolvable);
	/** A calculation the user chose that failed, while the previous result stays on screen. */
	const attempted = $derived(saved || active?.solving ? null : (active?.failedCalculation ?? null));
	/** The convergence record: an interior-point trace (an array) or, for AC power flow, the
	 * Newton summary the engine returns in its place. */
	const record = $derived<unknown>(
		saved ? saved.solution?.iterations : attempted ? [] : (active?.iterations ?? [])
	);
	const trace = $derived(Array.isArray(record) ? record : []);
	const count = $derived(iterationCount(record));
	const failed = $derived(
		!saved && !!active && !active.solving && !active.acOpfStopped && resultPendingOrFailed(active)
	);
	const solution = $derived(saved ? saved.solution : active?.solution);
	const status = $derived(resultStatus(solution));
	const verdict = $derived(
		saved
			? savedVerdict({ status })
			: active
				? solveVerdict({
						formulation: attempted ?? active.formulation,
						solving: active.solving,
						failed,
						status: attempted ? null : status,
						failure: failed ? app.error : null
					})
				: null
	);
	/** Named only when a server took part; the browser engine is the default. */
	const server = $derived(
		!attempted &&
			(active?.solveBackend === 'rust-server' ||
				active?.solveBackend === 'clarabel-wasm-server-sensitivity')
			? solveBackendLabel(active.solveBackend)
			: null
	);
	const fallback = $derived(
		!attempted && active?.solveBackend === 'rust-server' ? active.solveFallbackReason : null
	);
	/** The calculation behind the result on screen. */
	const calculation = $derived(saved ? saved.formulation : (active?.formulation ?? null));
	const statusText = $derived(solutionLabel(solution, calculation));
	const ms = $derived(saved || attempted ? null : (active?.solveMs ?? null));
	/** The served base result of a hosted case: solved ahead of time, so it has no
	 * iterations or time of its own. */
	const precomputed = $derived(
		!saved &&
			!attempted &&
			!!active?.solution &&
			!active.solving &&
			active.solution === active.baseSolution &&
			(!active.solveBackend ||
				(active.solveSeq === 0 && active.solveBackend === 'clarabel-wasm-server-sensitivity')) &&
			count === null &&
			active.solveMs == null
	);
	const failure = $derived(failed ? app.error : null);
	/** A running AC OPF's progress, shown once it has run for a second. */
	const live = $derived(
		!saved && active?.solving && active.acOpfProgress && active.acOpfProgress.elapsed >= 1
			? active.acOpfProgress
			: null
	);
	const stopped = $derived(!saved && !active?.solving ? (active?.acOpfStopped ?? null) : null);
	const violations = $derived(
		!saved && !active?.solving ? active?.solution?.limit_violations : null
	);
	/** Amounts are in their kind's units (MVA, pu, radians), so they rank
	 * within a kind: ratings first, then voltage, then angle. */
	const group = (v: LimitViolation) =>
		v.kind === 'thermal' ? 0 : v.kind.startsWith('voltage') ? 1 : 2;
	const rankedViolations = $derived(
		[...(violations ?? [])].sort((a, b) => group(a) - group(b) || b.amount - a.amount)
	);
	const VIOLATION_WORDS: Record<string, [string, string, number]> = {
		thermal: ['over its rating', 'MVA', 1],
		voltage_min: ['below its band', 'pu', 3],
		voltage_max: ['above its band', 'pu', 3],
		angle_min: ['angle below its band', '°', 2],
		angle_max: ['angle above its band', '°', 2]
	};
	function violationText(v: LimitViolation): string {
		const [words, unit, digits] = VIOLATION_WORDS[v.kind] ?? [v.kind, '', 3];
		const amount = v.amount * (unit === '°' ? 180 / Math.PI : 1);
		const size = amount < 10 ** -digits ? amount.toExponential(1) : amount.toFixed(digits);
		const where = v.branch !== undefined ? `Line ${v.uid ?? v.branch}` : `Bus ${v.uid ?? v.bus}`;
		return `${where} ${words} by ${size} ${unit}`;
	}
	function selectViolation(v: LimitViolation) {
		if (!active) return;
		// As the binding-lines list does: hosted and local cases select apart.
		const hosted = ctrl.isBackendCase(active);
		if (v.branch !== undefined) {
			if (hosted) ctrl.selectBranch(active.id, v.branch, { focus: true });
			else void ctrl.selectLocalBranch(active.id, v.branch, { focus: true });
		} else if (v.bus !== undefined) {
			if (hosted) ctrl.selectBus(active.id, v.bus);
			else void ctrl.selectLocalBus(active.id, v.bus);
		}
	}
	/** The AC OPF solver log, shown under Details. */
	const solverLog = $derived(
		!saved && !attempted && !active?.solving
			? active?.acOpfStopped
				? active.acOpfStopped.response?.solver_log
				: active?.solution?.solver_log
			: null
	);
	const hasDetails = $derived(
		precomputed ||
			!!failure ||
			!!solverLog ||
			trace.length > 1 ||
			!!status ||
			count !== null ||
			ms !== null ||
			!!server ||
			(!attempted && !!active?.solveDetail)
	);
</script>

{#snippet card()}
	<div
		class="solvecard"
		data-calculation={active?.solving ? undefined : (calculation ?? undefined)}
	>
		<!-- In the Network panel the Calculation row already says "Solving…". -->
		{#if verdict && !(embedded && verdict.tone === 'pending' && !saved)}
			<p class={['verdict', verdict.tone]} role="status">{verdict.text}</p>
		{/if}
		{#if failed && active && !saved}
			{#key caseRevision(active) + ':' + (attempted ?? active.formulation)}
				<LoadServiceDiagnosis run={(signal) => diagnoseLiveCase(ctrl, signal)} />
			{/key}
		{/if}
		{#if live && active}
			<div class="live">
				<div class="live-head">
					<!-- Only the phase is announced; the numbers change ten times a second. -->
					<span role="status">{live.phase}</span>
					{#if ctrl.canCancelSettings(active)}
						<button type="button" class="text" onclick={() => ctrl.cancelSettings(active)}>
							Stop
						</button>
					{/if}
				</div>
				<dl>
					<div>
						<dt>Iteration</dt>
						<dd class="num">{live.iteration}</dd>
					</div>
					<div>
						<dt>Infeasibility</dt>
						<dd class="num">{Number.isFinite(live.primal) ? live.primal.toExponential(1) : '–'}</dd>
					</div>
					<div>
						<dt>Elapsed (solver)</dt>
						<dd class="num">{live.elapsed.toFixed(1)} s</dd>
					</div>
				</dl>
				<IterationChart iterations={live.samples} constraintTolerance={live.constraintTolerance} />
			</div>
		{/if}
		{#if stopped && active}
			<p class="stopped" role="status">{stoppedWords(stopped, !!active.solution)}</p>
			<button type="button" class="text" onclick={() => ctrl.retryAcOpf(active)}>
				Run again
			</button>
		{/if}
		{#if !saved && active && !active.solving && active.acOpfTrace}
			{#key active.acOpfTrace}
				<IterationInspector label="AC OPF" trace={active.acOpfTrace} />
			{/key}
		{/if}
		{#if violations}
			<div class="violations" role="group" aria-label="Limit violations">
				<p class="violations-head">
					{#if failed || stopped}Previous result:
					{/if}
					{#if violations.length}
						{violations.length} limit{violations.length === 1 ? '' : 's'} exceeded{#if active?.solution?.violation_cost != null},
							{costPerHour(active.solution.violation_cost)} penalty{/if}
					{:else}All limits satisfied{/if}
				</p>
				{#if violations.length}
					<ul>
						{#each rankedViolations as v (`${v.kind}:${v.branch ?? ''}:${v.bus ?? ''}`)}
							<li>
								<button type="button" class="text" onclick={() => selectViolation(v)}>
									{violationText(v)}
								</button>
							</li>
						{/each}
					</ul>
				{/if}
			</div>
		{/if}
		{#if hasDetails && !active?.solving}
			<details class="internals">
				<summary>
					<span>Details</span>
					{#if embedded && calculation && (active?.solution || saved?.solution)}
						<span class="result-state">
							{#if failed || stopped}Previous result:
							{/if}
							{formulationLabel(
								calculation
							)}{#if status && !failed && !stopped && cleanStatus(status)}, {statusText}{/if}
						</span>
					{/if}
				</summary>
				{#if trace.length > 1}
					{#key trace}
						<IterationChart iterations={trace} />
					{/key}
				{/if}
				<dl>
					{#if calculation && !embedded}
						<div>
							<dt>Calculation</dt>
							<dd>
								{formulationLabel(
									attempted ?? calculation,
									attempted
										? undefined
										: saved
											? objectiveKind(saved.solution)
											: active?.solution?.objective_kind
								)}
							</dd>
						</div>
					{/if}
					{#if status && !failed}
						<div>
							<dt>Status</dt>
							<dd>{statusText}</dd>
						</div>
					{/if}
					{#if count !== null}
						<div>
							<dt>Iterations</dt>
							<dd class="num">{count}</dd>
						</div>
					{/if}
					{#if ms !== null}
						<div>
							<dt>Time</dt>
							<dd class="num">{duration(ms)}</dd>
						</div>
					{:else if precomputed}
						<div>
							<dt>Source</dt>
							<dd>Precomputed</dd>
						</div>
					{/if}
					{#if !saved && !attempted && active?.solveDetail}
						<div>
							<dt>Method</dt>
							<dd>{active.solveDetail}</dd>
						</div>
					{/if}
					{#if saved && !embedded}
						<div>
							<dt>Saved state</dt>
							<dd>{saved.label}</dd>
						</div>
					{/if}
					{#if server}
						<div>
							<dt>Solver</dt>
							<dd>{server}</dd>
						</div>
					{/if}
					{#if fallback}
						<div>
							<dt>Fallback</dt>
							<dd>{fallback}</dd>
						</div>
					{/if}
				</dl>
				{#if failure}<pre class="failure-text">{failure}</pre>{/if}
				{#if solverLog}
					<details class="solver-log">
						<summary>Solver log</summary>
						<pre>{solverLog}</pre>
					</details>
				{/if}
			</details>
		{/if}
	</div>
{/snippet}

{#if saved || (active && (active.solving || hasDetails || !!active.acOpfStopped))}
	{#if embedded}
		<section class="embedded" aria-label="Solver">{@render card()}</section>
	{:else}
		<PanelFrame id="solver" title="Solver" side="right" order={10} width={320} bind:open>
			{@render card()}
		</PanelFrame>
	{/if}
{/if}

<style>
	.solvecard {
		padding: var(--space-lg) var(--space-xl) var(--space-md);
	}

	/* In the Network panel the solver's line is a quiet status under the numbers. */
	.embedded .verdict {
		font-weight: 400;
		color: var(--text-secondary);
	}
	.embedded .verdict.failure {
		font-weight: 600;
		color: var(--alarm);
	}

	.embedded .solvecard {
		margin: 4px 0 12px;
		padding: 0;
	}

	.verdict {
		margin: 0 0 var(--space-sm);
		font-size: var(--fs-body);
		font-weight: 600;
		line-height: var(--lh-snug);
		color: var(--ink);
		text-wrap: pretty;
	}

	.verdict.failure {
		color: var(--alarm);
	}

	.verdict.pending {
		font-weight: 400;
		color: var(--text-secondary);
	}

	dl {
		margin: 0;
		font-size: var(--fs-label);
	}

	dl div {
		display: flex;
		justify-content: space-between;
		align-items: baseline;
		gap: var(--space-lg);
		padding: var(--space-3xs) 0;
	}

	dt {
		flex: none;
		color: var(--text-secondary);
	}

	dd {
		min-width: 0;
		margin: 0;
		text-align: right;
		overflow-wrap: anywhere;
	}

	.num {
		font-family: var(--font-sans);
		font-variant-numeric: tabular-nums;
	}

	.internals {
		margin-top: var(--space-sm);
		border-top: 1px solid var(--line);
		padding-top: var(--space-xs);
	}

	.embedded .internals {
		margin-top: 0;
		border-top: 0;
		padding-top: 0;
	}

	/* The log keeps the solver's columns: it scrolls rather than wraps. */
	.solver-log pre {
		margin: var(--space-3xs) 0 0;
		max-height: 16rem;
		overflow: auto;
		font: var(--fs-label) / var(--lh-snug) var(--font-code);
		white-space: pre;
		color: var(--text-secondary);
	}

	.failure-text {
		margin: var(--space-xs) 0 0;
		font: var(--fs-label) / var(--lh-snug) var(--font-code);
		white-space: pre-wrap;
		overflow-wrap: anywhere;
		color: var(--text-secondary);
	}

	summary {
		cursor: pointer;
		font-size: var(--fs-label);
		color: var(--text-secondary);
		padding: var(--space-3xs) 0;
	}

	summary:hover {
		color: var(--ink);
	}

	.result-state {
		margin-left: var(--space-sm);
		color: var(--ink);
		font-weight: 500;
	}
	@media (min-width: 961px) and (min-height: 500px) {
		.embedded .internals summary {
			padding: 10px 0;
			font-size: var(--fs-body);
		}
		.embedded .result-state {
			float: right;
		}
		.embedded .solvecard {
			margin: 0;
		}
	}
	.internals[open] summary {
		margin-bottom: var(--space-xs);
	}

	.live {
		margin-bottom: var(--space-sm);
	}

	.live-head {
		display: flex;
		justify-content: space-between;
		align-items: baseline;
		gap: var(--space-md);
		font-size: var(--fs-body);
		font-weight: 600;
	}

	.stopped {
		margin: 0 0 var(--space-sm);
		font-size: var(--fs-label);
		line-height: var(--lh-snug);
		color: var(--text-secondary);
		text-wrap: pretty;
	}

	.violations {
		margin-bottom: var(--space-sm);
		font-size: var(--fs-label);
	}

	.violations-head {
		margin: 0 0 var(--space-3xs);
		font-weight: 600;
	}

	.violations ul {
		max-height: 13.5rem;
		overflow: auto;
		margin: 0;
		padding: 0;
		list-style: none;
	}

	button.text {
		border: 0;
		background: none;
		font: inherit;
		font-weight: 600;
		color: var(--text-link, var(--accent));
		cursor: pointer;
		min-height: 2.25rem;
		min-width: 3rem;
		padding: 0 var(--space-2xs, 4px);
	}

	.violations button {
		display: block;
		width: 100%;
		font-weight: 400;
		color: var(--ink);
		text-align: left;
		padding: var(--space-2xs, 4px) 0;
	}

	button.text:hover {
		color: var(--text-link, var(--accent));
		text-decoration: underline;
	}

	button.text:focus-visible {
		outline: 2px solid var(--accent);
		outline-offset: -2px;
	}

	@media (hover: none), (pointer: coarse) {
		button.text {
			min-height: 44px;
		}
	}
</style>
