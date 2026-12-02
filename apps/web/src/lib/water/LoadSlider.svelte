<script lang="ts">
	import { thumbAlignedPos } from '@tellegen/svelte';

	/** A data center's computing load: drag for a rough value, type for an exact one. */
	let {
		value = $bindable(),
		min = 10,
		max = 500,
		step = 5,
		id
	}: { value: number; min?: number; max?: number; step?: number; id: string } = $props();

	const THUMB = 20;
	const fill = $derived(
		thumbAlignedPos(Math.max(0, Math.min(1, (value - min) / (max - min))), THUMB)
	);
	/** The typed text, kept while it is being edited so a half-typed number is not replaced. */
	let typed = $state<string | null>(null);
	function commit(text: string) {
		const n = Number(text);
		if (text.trim() !== '' && Number.isFinite(n) && n >= 0) value = Math.round(n * 10) / 10;
		typed = null;
	}
</script>

<div class="load">
	<label for={id}>Computing load</label>
	<span class="entry">
		<input
			class="number"
			type="number"
			inputmode="decimal"
			min="0"
			{step}
			aria-label="Computing load, MW"
			value={typed ?? value}
			oninput={(e) => (typed = e.currentTarget.value)}
			onchange={(e) => commit(e.currentTarget.value)}
			onkeydown={(e) => {
				if (e.key === 'Enter') commit(e.currentTarget.value);
			}}
		/>
		MW
	</span>
	<input
		{id}
		class="range"
		type="range"
		{min}
		{max}
		{step}
		style:--fill={fill}
		value={Math.min(max, value)}
		oninput={(e) => (value = Number(e.currentTarget.value))}
	/>
</div>

<style>
	.load {
		display: grid;
		grid-template-columns: 1fr auto;
		align-items: center;
		gap: 2px var(--space-sm);
	}
	label {
		color: var(--text-primary);
	}
	.entry {
		display: flex;
		align-items: center;
		gap: 6px;
		color: var(--text-secondary);
	}
	.number {
		width: 5.5em;
		min-height: 30px;
		padding: 3px 8px;
		box-sizing: border-box;
		border: 1px solid var(--line);
		border-radius: var(--radius-control);
		background: var(--surface-control);
		color: var(--text-primary);
		font: inherit;
		font-weight: 600;
		text-align: right;
		font-variant-numeric: tabular-nums;
	}
	.range {
		grid-column: 1 / -1;
		-webkit-appearance: none;
		appearance: none;
		width: 100%;
		height: 6px;
		margin: 0;
		padding: 10px 0;
		box-sizing: content-box;
		background:
			linear-gradient(90deg, var(--accent) 0 var(--fill), transparent var(--fill) 100%), var(--line);
		background-clip: content-box;
		border-radius: 3px;
		cursor: pointer;
	}
	.range::-webkit-slider-thumb {
		-webkit-appearance: none;
		appearance: none;
		width: 20px;
		height: 20px;
		border-radius: 50%;
		background: var(--accent);
		border: 3px solid var(--surface-control);
		box-shadow: var(--shadow-thumb);
	}
	.range::-moz-range-thumb {
		width: 20px;
		height: 20px;
		border-radius: 50%;
		background: var(--accent);
		border: 3px solid var(--surface-control);
		box-shadow: var(--shadow-thumb);
	}
	.range:focus-visible,
	.number:focus-visible {
		outline: 2px solid var(--focus-ring);
		outline-offset: 2px;
	}
	@media (pointer: coarse) {
		.range {
			padding: 19px 0;
		}
		.range::-webkit-slider-thumb {
			width: 26px;
			height: 26px;
		}
		.range::-moz-range-thumb {
			width: 26px;
			height: 26px;
		}
		.number {
			min-height: 44px;
			font-size: 16px;
		}
	}
</style>
