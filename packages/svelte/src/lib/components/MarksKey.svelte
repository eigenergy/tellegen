<script lang="ts">
	import { getUiConfig } from '../context.svelte.js';
	import { drawnMark, inked, markInk, type NetworkMarks } from '../network-marks.js';
	import LineSample from './LineSample.svelte';

	/** The key to a set of marks on the map: only the marks it actually draws,
	 * each as a sample of the line the map draws for it. `rings` is off where
	 * the rows beside the key already show the ring. */
	let {
		marks,
		rings = true,
		diagram = false
	}: { marks: NetworkMarks; rings?: boolean; diagram?: boolean } = $props();
	const config = getUiConfig();
	const theme = $derived(config.theme === 'dark' ? 'dark' : 'light');
	const drawn = $derived.by(() => {
		const has = {
			out: false,
			over: false,
			more: false,
			less: false,
			ring: rings && marks.buses.size > 0
		};
		for (const branch of marks.branches.keys()) {
			const mark = drawnMark(marks, branch);
			if (!mark) continue;
			if (mark.state) has[mark.state] = true;
			else if (!inked(mark, marks.scale)) continue;
			else if (mark.change > 0) has.more = true;
			else if (mark.change < 0) has.less = true;
		}
		return has;
	});
	/** The rating every sample is drawn for. */
	const RATING = 250;
</script>

{#if Object.values(drawn).some(Boolean)}
	<ul class="marks-key" aria-label={diagram ? 'Diagram key' : 'Map key'}>
		{#if drawn.out}
			<li><LineSample {diagram} rating={RATING} out />Out of service</li>
		{/if}
		{#if drawn.over}
			<li><LineSample {diagram} rating={RATING} loading={0.8} after={1.3} />Over its rating</li>
		{/if}
		{#if drawn.more}
			<li><LineSample {diagram} rating={RATING} loading={0.3} after={0.75} />More flow</li>
		{/if}
		{#if drawn.less}
			<li><LineSample {diagram} rating={RATING} loading={0.75} after={0.3} />Less flow</li>
		{/if}
		{#if drawn.ring}
			<li><i class="ring" style:border-color={markInk(theme, 'more')}></i>Generation responds</li>
		{/if}
	</ul>
{/if}

<style>
	.marks-key {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-3xs) var(--space-md);
		margin: var(--space-sm) 0;
		padding: 0;
		list-style: none;
		font-size: var(--fs-label);
		color: var(--text-secondary);
	}
	li {
		display: flex;
		align-items: center;
		gap: var(--space-xs);
		white-space: nowrap;
	}
	.ring {
		box-sizing: border-box;
		width: 10px;
		height: 10px;
		border: 2px solid;
		border-radius: 50%;
	}
</style>
