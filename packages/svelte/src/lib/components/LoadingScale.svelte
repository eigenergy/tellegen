<script lang="ts">
	import { CHANNEL_MAX, CHANNEL_TRACK, FILL_MIN, fillWidth } from '../channels.js';
	import { LOADING_ATTENTION, LOADING_AT_LIMIT, branchColor, type RGBA } from '../colors.js';
	import { prefersReducedMotion } from 'svelte/motion';
	import { getAppState, getUiConfig } from '../context.svelte.js';

	let { flowDirections, unit }: { flowDirections: boolean; unit: string } = $props();
	const config = getUiConfig();
	const app = getAppState();
	const action = $derived(app.flowPaused ? 'Animate flow arrows' : 'Pause flow arrows');
	const track = $derived(CHANNEL_TRACK[config.theme === 'dark' ? 'dark' : 'light']);
	const css = ([r, g, b, a]: RGBA) => 'rgb(' + r + ' ' + g + ' ' + b + ' / ' + a / 255 + ')';

	// A continuous section through one channel. The track stays constant and
	// the fill grows from its visibility floor through the rating and beyond.
	const end = 1.25;
	const x = (v: number) => (100 * v) / end;
	const y = (v: number) => fillWidth(CHANNEL_MAX, v) / 2;
	const cuts = [0, FILL_MIN / CHANNEL_MAX, LOADING_ATTENTION, LOADING_AT_LIMIT, end];
	const segments = cuts.slice(1).map((to, i) => {
		const from = cuts[i];
		return {
			from,
			color: css(branchColor(from, true)),
			path: [
				x(from) + ',' + -y(from),
				x(to) + ',' + -y(to),
				x(to) + ',' + y(to),
				x(from) + ',' + y(from)
			].join(' ')
		};
	});
</script>

<div
	class="loading"
	role="group"
	aria-label="Branch loading"
	title="Track width follows the {unit} rating. Fill width follows loading. Amber begins at 90%, red at the rating."
>
	<div class="caption">
		<strong>Branch loading</strong>
		{#if flowDirections}
			<span class="flow" title="Direction of active power flow">
				<svg
					viewBox="0 0 22 12"
					width="22"
					height="12"
					role="img"
					aria-label="Active power direction"
				>
					<path d="M0 6h22" stroke="currentColor" stroke-width="1.5" />
					<path d="M7 1 17 6 7 11Z" fill="currentColor" />
				</svg>
				MW
				{#if !prefersReducedMotion.current}
					<button
						type="button"
						title={action}
						aria-label={action}
						onclick={() => (app.flowPaused = !app.flowPaused)}
					>
						<svg width="12" height="12" viewBox="0 0 12 12" aria-hidden="true">
							<path
								fill="currentColor"
								d={app.flowPaused ? 'M2 1L11 6 2 11Z' : 'M2 1H5V11H2ZM7 1H10V11H7Z'}
							/>
						</svg>
					</button>
				{/if}
			</span>
		{/if}
	</div>
	<svg class="channel" viewBox="0 -8 100 16" preserveAspectRatio="none" aria-hidden="true">
		<rect x="0" y={-CHANNEL_MAX / 2} width="100" height={CHANNEL_MAX} fill={css(track)} />
		{#each segments as segment (segment.from)}
			<polygon points={segment.path} fill={segment.color} />
		{/each}
	</svg>
	<div class="ticks">
		<span>0%</span>
		<span class="low" style:left="{x(LOADING_ATTENTION)}%">
			{Math.round(100 * LOADING_ATTENTION)}%
		</span>
		<span class="high" style:left="{x(LOADING_AT_LIMIT)}%">
			{Math.round(100 * LOADING_AT_LIMIT)}%
		</span>
	</div>
</div>

<style>
	.loading {
		color: var(--text-secondary);
		font-size: var(--fs-label);
		font-variant-numeric: tabular-nums;
		line-height: 1.25;
	}
	.caption,
	.flow {
		display: flex;
		align-items: center;
		gap: 4px;
	}
	.caption {
		justify-content: space-between;
		flex-wrap: wrap;
	}
	button {
		display: grid;
		place-items: center;
		width: 26px;
		height: 24px;
		margin-block: -5px;
		border: 0;
		border-radius: var(--radius-sm);
		background: none;
		color: var(--text-accent);
		cursor: pointer;
	}
	button:hover {
		background: var(--surface-hover);
	}
	@media (pointer: coarse) {
		button {
			width: 44px;
			height: 44px;
			margin: 0;
		}
	}
	strong {
		color: var(--ink);
		font-weight: 600;
	}
	.channel {
		display: block;
		width: 100%;
		height: 16px;
	}
	.ticks {
		position: relative;
	}
	.ticks span:not(:first-child) {
		position: absolute;
		top: 0;
	}
	.low {
		transform: translateX(-100%);
		padding-right: 2px;
	}
	.high {
		padding-left: 2px;
	}
	.low::after,
	.high::before {
		content: '';
		position: absolute;
		height: 6px;
		top: -3px;
		border-left: 1px solid var(--text-secondary);
	}
	.low::after {
		right: 0;
	}
	.high::before {
		left: 0;
	}
</style>
