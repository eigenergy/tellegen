<script lang="ts">
	import LineSample from './LineSample.svelte';
	import { getAppState, getController } from '../context.svelte.js';
	import { lineName } from '../format.js';
	import { assessLoading, gaugeText, isRated } from '../diagram/transmission-results.js';

	const app = getAppState();
	const ctrl = getController();

	// Include unenforced overloads alongside the solver's active limits.
	const bindingLines = $derived.by(() => {
		const c = ctrl.activeSolvable;
		const rule = ctrl.bindingRule;
		if (!c?.network || !c.solution || !rule || (!rule.count && !rule.stats.overloads)) return [];
		const byId = new Map(c.network.branches.map((b) => [b.id, b]));
		return c.solution.flows
			.filter((flow) => rule.binds(flow) || rule.overloaded(flow))
			.flatMap((flow) => {
				const branch = byId.get(flow.branch);
				if (!branch || branch.status !== 1) return [];
				const loading = isRated(assessLoading(flow, true)) ? flow.loading : null;
				return [{ branch, loading }];
			})
			.sort((a, b) => (b.loading ?? -1) - (a.loading ?? -1));
	});

	const peak = $derived(
		bindingLines.length || ctrl.activeSolvable?.solution?.limit_violations
			? undefined
			: ctrl.peakRatedLine
	);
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
						<span class="load">{loading == null ? '—' : gaugeText(loading)}</span>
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
			<LineSample rating={row.rating} loading={row.loading} />
			{gaugeText(row.loading)}{#if row.state === 'warning'}, near limit{:else if row.state === 'at-limit'},
				at rating{:else if row.state === 'violation'}, over rating{/if}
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
	@media (min-width: 961px) and (min-height: 500px) {
		.peak {
			margin: 0;
			padding: 10px 0;
			gap: 6px 12px;
			font-size: var(--fs-data);
		}
		.binding-lines li button {
			min-height: 36px;
		}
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
		background: var(--accent-soft);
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
