<script lang="ts">
	import { getAppState, getController } from '../context.svelte.js';
	import { lineName } from '../format.js';
	import { assessLoading, isRated, gaugeText } from '../diagram/transmission-results.js';

	const app = getAppState();
	const ctrl = getController();

	// The active result's binding lines (see `ctrl.bindingRule`), joined to the network for
	// identity, heaviest first. Each row is a button: the keyboard path for branch selection.
	const bindingLines = $derived.by(() => {
		const c = ctrl.activeSolvable;
		const rule = ctrl.bindingRule;
		if (!c?.network || !c.solution || !rule) return [];
		if (!rule.count) return [];
		const byId = new Map(c.network.branches.map((b) => [b.id, b]));
		return c.solution.flows
			.filter(rule.binds)
			.flatMap((f) => {
				const branch = byId.get(f.branch);
				return branch ? [{ branch, loading: f.loading }] : [];
			})
			.sort((a, b) => b.loading - a.loading);
	});

	// With no binding constraints, offer one concrete line to inspect.
	// Compare reported loading only where the solve supplied a stated rating.
	const peak = $derived.by(() => {
		const c = ctrl.activeSolvable;
		if (
			!c?.network ||
			!c.solution ||
			ctrl.bindingRule?.count ||
			c.solution.limit_violations ||
			c.solving ||
			c.failedCalculation ||
			c.acOpfStopped ||
			(c.solveBackend && c.solveMs == null)
		)
			return;
		let best: (typeof c.solution.flows)[number] | undefined;
		for (const f of c.solution.flows) {
			if ((!best || f.loading > best.loading) && isRated(assessLoading(f, true))) best = f;
		}
		if (!best) return;
		const id = best.branch;
		const branch = c.network.branches.find((b) => b.id === id);
		if (!branch || branch.status !== 1) return;
		const state = assessLoading(best, true);
		return { branch, loading: best.loading, state };
	});
	/** Rows shown before "Show all": the panel scrolls as one, with no list scrolling inside it. */
	const FIRST = 5;
	/** The case whose list is unfolded: another case starts folded again. */
	let expandedFor = $state<string | null>(null);
	const expanded = $derived(!!ctrl.activeSolvable && expandedFor === ctrl.activeSolvable.id);
	const shown = $derived.by(() => {
		if (expanded || bindingLines.length <= FIRST) return bindingLines;
		const first = bindingLines.slice(0, FIRST);
		// The selected line stays in view, even when it is further down the list.
		const selected = bindingLines.find(
			(row, i) => i >= FIRST && row.branch.id === app.selectedBranch
		);
		return selected ? [...first, selected] : first;
	});

	function select(branchId: number) {
		const c = ctrl.activeSolvable;
		if (!c) return;
		if (ctrl.isBackendCase(c)) ctrl.selectBranch(c.id, branchId, { focus: true });
		else ctrl.selectLocalBranch(c.id, branchId, { focus: true });
	}
</script>

{#if bindingLines.length > 0}
	<section class="binding-lines" aria-label={ctrl.bindingRule?.label}>
		<ul>
			{#each shown as { branch, loading } (branch.id)}
				<li>
					<button
						class={{ selected: branch.id === app.selectedBranch }}
						aria-current={branch.id === app.selectedBranch ? 'true' : undefined}
						onclick={() => select(branch.id)}
					>
						<span>{lineName(branch)}</span>
						<span class="load">{gaugeText(loading)}</span>
					</button>
				</li>
			{/each}
		</ul>
		{#if bindingLines.length > FIRST}
			<button
				class="more"
				aria-expanded={expanded}
				onclick={() => (expandedFor = expanded ? null : (ctrl.activeSolvable?.id ?? null))}
			>
				{expanded ? 'Show fewer' : `Show all ${bindingLines.length.toLocaleString('en-US')}`}
			</button>
		{/if}
	</section>
{:else if peak}
	{@const row = peak}
	<button
		type="button"
		class={['peak', row.state]}
		aria-current={row.branch.id === app.selectedBranch ? 'true' : undefined}
		onclick={() => select(row.branch.id)}
	>
		<span>Peak loading</span>
		<strong>{lineName(row.branch)}</strong>
		<span class="value">
			{gaugeText(row.loading)}{#if row.state === 'warning'}
				· Near limit{:else if row.state === 'at-limit'}
				· At rating{:else if row.state === 'violation'}
				· Over rating{/if}
		</span>
		<svg
			aria-hidden="true"
			width="12"
			height="12"
			viewBox="0 0 12 12"
			fill="none"
			stroke="currentColor"
			stroke-width="1.5"
		>
			<path d="m4 2 4 4-4 4" />
		</svg>
	</button>
{/if}

<style>
	.peak {
		width: 100%;
		display: flex;
		align-items: center;
		flex-wrap: wrap;
		gap: 4px 8px;
		margin: -4px 0 var(--space-sm);
		padding: 4px 0;
		color: var(--text-secondary);
		font: inherit;
		font-size: var(--fs-label);
		border: 0;
		background: none;
		text-align: left;
		cursor: pointer;
	}
	.peak strong {
		font-weight: 500;
		color: var(--text-accent);
		overflow-wrap: anywhere;
	}
	.peak:hover strong {
		text-decoration: underline;
		text-underline-offset: 3px;
	}
	.value {
		margin-left: auto;
		color: var(--text-primary);
		font-weight: 600;
	}
	.peak.warning .value {
		color: var(--text-warning);
	}
	.peak.at-limit .value,
	.peak.violation .value {
		color: var(--text-danger);
	}
	@media (pointer: coarse) {
		.peak {
			min-height: 44px;
		}
	}

	/* Under the stat boxes, at the panel's own edge, like the rows below it. */
	.binding-lines {
		margin: 0 0 var(--space-lg);
	}

	/* Rows reach past the text by a few pixels, so a hover or selection has room. */
	ul {
		margin: 0 calc(-1 * var(--space-xs));
		padding: 0;
		list-style: none;
	}

	li button {
		display: flex;
		align-items: baseline;
		gap: var(--space-lg);
		width: 100%;
		min-height: 24px;
		padding: var(--space-3xs) var(--space-xs);
		text-align: left;
		font-size: var(--fs-data);
		color: var(--ink);
		background: none;
		border: 0;
		border-radius: 0;
		cursor: pointer;
	}

	/* The rule above each row spans the text column, as the panel's other rules do; the
	   button's hover area reaches past it. */
	li {
		position: relative;
	}

	li::before {
		content: '';
		position: absolute;
		top: 0;
		left: var(--space-xs);
		right: var(--space-xs);
		border-top: 1px solid var(--line);
		pointer-events: none;
	}

	.load {
		margin-left: auto;
		text-align: right;
		color: var(--text-danger);
		font-variant-numeric: tabular-nums;
	}

	li button:hover {
		background: var(--surface-hover);
		text-decoration: none;
		box-shadow: none;
	}

	li button.selected {
		background: var(--surface-hover);
		box-shadow: inset 2px 0 0 var(--accent);
	}

	.more {
		margin-top: var(--space-2xs);
		padding: 0;
		font-size: var(--fs-label);
		color: var(--accent);
		background: none;
		border: 0;
		cursor: pointer;
	}

	.more:hover {
		text-decoration: underline;
	}

	/* Each row is a tap target that reframes the map, so give it a finger's worth
	   of height. */
	@media (hover: none), (pointer: coarse) {
		li button {
			min-height: 44px;
			align-items: center;
			padding-block: var(--space-xs);
		}

		.more {
			min-height: 44px;
		}
	}
</style>
