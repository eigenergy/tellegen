<script lang="ts">
	import { signed } from './cartography';
	let {
		title,
		unit,
		before,
		after,
		kind,
		testId
	}: {
		title: string;
		unit: string;
		before: number;
		after: number | null;
		kind: 'water' | 'power';
		testId?: string;
	} = $props();
	const delta = $derived(after === null ? null : after - before);
	const digits = $derived(kind === 'power' ? 3 : 1);
	const pretty = (n: number) =>
		n.toLocaleString('en-US', { minimumFractionDigits: digits, maximumFractionDigits: digits });
	function ceiling(v: number) {
		const power = 10 ** Math.floor(Math.log10(v || 1));
		return Math.ceil(v / power) * power;
	}
	const lo = $derived(-ceiling(Math.max(0, -before, -(after ?? 0)))),
		hi = $derived(ceiling(Math.max(0, before, after ?? 0)) || 1);
	const x = (v: number) => ((v - lo) / (hi - lo)) * 100;
	const rows = $derived([
		{ label: 'Baseline', value: before },
		{ label: 'With facility', value: after }
	]);
</script>

<section class={['comparison', kind]}>
	<header>
		<h2>{title} <small>{unit}</small></h2>
		<b>{delta === null ? 'Unavailable' : signed(delta)} {delta === null ? '' : unit}</b>
	</header>
	<div class="rows">
		{#each rows as row (row.label)}<span>{row.label}</span>
			<div class="track">
				<i
					class={{ facility: row.label === 'With facility' }}
					style:left={x(Math.min(0, row.value ?? 0)) + '%'}
					style:width={Math.abs(x(row.value ?? 0) - x(0)) + '%'}
				></i>
			</div>
			<strong data-testid={row.label === 'With facility' ? testId : undefined}>
				{row.value === null ? '—' : pretty(row.value)}
			</strong>{/each}
		<div class="ticks"><span>{lo || 0}</span><span>{hi} {unit}</span></div>
	</div>
</section>

<style>
	.comparison {
		min-width: 0;
		background: white;
		border: 1px solid #c7d2cf;
		border-radius: 6px;
		padding: 10px 13px;
		--color: #a94b28;
	}
	.comparison.water {
		--color: #167466;
	}
	header {
		display: flex;
		align-items: baseline;
		justify-content: space-between;
		gap: 8px;
	}
	h2 {
		margin: 0;
		font-size: 15px;
		font-weight: 620;
		letter-spacing: -0.02em;
	}
	small {
		font-size: 10px;
		color: #566968;
		font-weight: 400;
	}
	header b {
		font-weight: 650;
		color: var(--color);
		font-size: 15px;
		white-space: nowrap;
	}
	.rows {
		display: grid;
		grid-template-columns: auto 1fr auto;
		align-items: center;
		gap: 3px 6px;
		margin-top: 7px;
		color: #556464;
		font-size: 10px;
	}
	.rows strong {
		font-size: 11px;
		color: #223a37;
		text-align: right;
	}
	.track {
		position: relative;
		height: 5px;
		background: #edf1ed;
	}
	.track i {
		position: absolute;
		height: 100%;
		background: #a3b2ab;
	}
	.track i.facility {
		background: var(--color);
	}
	.ticks {
		display: flex;
		justify-content: space-between;
		grid-column: 2;
		line-height: 1;
		font-size: 9px;
		color: #6b7d75;
	}
</style>
