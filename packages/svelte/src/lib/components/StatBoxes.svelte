<script lang="ts">
	import type { Stat } from '../diagram/verdict.js';

	/** A row of labelled numbers: the label small above, the value large below. */
	let {
		stats,
		label = 'Result',
		inline = false
	}: { stats: Stat[]; label?: string; inline?: boolean } = $props();

	/** A value too long for half the row spans the row, so it is never cut off; a box left alone
	 * in its row spans it too, so no half row stays empty. The value has one size everywhere, so
	 * a cost such as $4,815,984/h takes the whole row rather than shrinking. */
	const LONG = 11;
	const spans = $derived.by(() => {
		let column = 0;
		return stats.map((stat, i) => {
			const wide =
				stat.value.length > LONG ||
				(column === 0 && (i === stats.length - 1 || stats[i + 1].value.length > LONG));
			column = wide ? 0 : 1 - column;
			return wide;
		});
	});
</script>

{#if stats.length}
	<dl class={['stats', { inline }]} aria-label={label}>
		{#each stats as stat, i (stat.label)}
			<div class={['stat', stat.tone, { wide: spans[i] }]} title={stat.title}>
				<dt>{stat.label}</dt>
				<dd>
					<!-- A new value arrives with a short settle, so a re-solve visibly lands; the
					     number itself is never interpolated, so no figure is shown that the solver did not produce. -->
					{#key stat.value}<span class="value" title={stat.value}>{stat.value}</span>{/key}
					{#if stat.sub}<span class="sub">{stat.sub}</span>{/if}
				</dd>
			</div>
		{/each}
	</dl>
{/if}

<style>
	.value {
		animation: value-settle var(--dur-settle) var(--ease-settle);
	}
	@keyframes value-settle {
		from {
			opacity: 0.25;
			transform: translateY(3px);
		}
	}
	:global(.tellegen:not([data-motion])) .value {
		animation: none;
	}
	/* Two equal columns wherever the boxes appear, so the Network panel and the diagram match. */
	.stats {
		display: grid;
		grid-template-columns: repeat(2, minmax(0, 1fr));
		gap: 8px;
		margin: 0 0 var(--space-lg);
	}

	.inline {
		gap: var(--space-md);
		padding-block: var(--space-md);
		border-block: 1px solid var(--line);
	}
	@media (min-width: 961px) and (min-height: 500px) {
		.inline {
			padding-block: 18px;
			margin-bottom: 10px;
			gap: 20px;
		}
		.inline dd {
			margin-top: 6px;
		}
	}
	.inline .stat {
		border: 0;
		background: none;
		padding: 0;
	}
	.inline .value {
		font-size: var(--fs-display);
		white-space: normal;
		overflow-wrap: anywhere;
		letter-spacing: -0.015em;
	}
	.inline dt {
		white-space: normal;
	}
	.wide {
		grid-column: 1 / -1;
	}
	.stat {
		min-width: 0;
		padding: 8px 10px;
		border: 1px solid var(--line);
		border-radius: var(--radius-control);
		background: var(--panel);
	}
	dt {
		display: flex;
		align-items: center;
		gap: 6px;
		font-size: var(--fs-label);
		color: var(--text-secondary);
		white-space: nowrap;
		overflow: hidden;
		text-overflow: ellipsis;
	}
	dd {
		display: flex;
		flex-wrap: wrap;
		align-items: baseline;
		gap: 2px 8px;
		min-width: 0;
		margin: 2px 0 0;
		font-variant-numeric: tabular-nums lining-nums;
	}
	.value {
		max-width: 100%;
		overflow: hidden;
		text-overflow: ellipsis;
		font-family: var(--font-wide);
		font-size: var(--fs-display);
		font-weight: 600;
		line-height: var(--lh-tight);
		color: var(--ink);
		white-space: nowrap;
	}
	.sub {
		font-size: var(--fs-label);
		color: var(--text-secondary);
		white-space: nowrap;
	}
	/* Colour by tone, the same as the map: red at or over a limit. A box near a limit
	   keeps the ink colour, so every label in a row reads alike. */
	.failure .value {
		color: var(--alarm);
	}
	/* A value that is a short status, not a number: no figure to make large. */
	.pending .value {
		font-size: var(--fs-body);
		font-weight: 400;
		line-height: calc(var(--fs-display) * var(--lh-tight));
		color: var(--text-secondary);
	}
</style>
