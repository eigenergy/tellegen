<script lang="ts">
	import type { PowerWaterResult } from '@tellegen/engine/power-water';
	import { signed } from './cartography';

	let { hours, hour }: { hours: PowerWaterResult['hours']; hour: number } = $props();
	const changes = $derived(hours.map((h) => (h.lmp === null ? null : h.lmp - h.baselineLmp)));
	const valid = $derived(changes.filter((v) => v !== null));
	const minimum = $derived(Math.min(...valid));
	const maximum = $derived(Math.max(...valid));
	const lower = $derived(minimum === 0 && maximum === 0 ? -1 : Math.min(0, minimum));
	const upper = $derived(minimum === 0 && maximum === 0 ? 1 : Math.max(0, maximum));
	const x = (h: number) => 3 + (h / 24) * 116;
	const y = (v: number) => 23 - ((v - lower) / (upper - lower)) * 20;
	const trace = $derived.by(() => {
		return changes
			.map((v, i) => {
				if (v === null) return '';
				return (
					(i === 0 || changes[i - 1] === null ? 'M' + x(i) + ' ' : 'V') + y(v) + 'H' + x(i + 1)
				);
			})
			.join(' ');
	});
	const current = $derived(changes[hour]);
</script>

<span class="price-trend" data-testid="price-sparkline">
	{#if valid.length}
		<svg viewBox="0 0 122 26" aria-hidden="true" focusable="false">
			<line x1={x(0)} x2={x(24)} y1={y(0)} y2={y(0)} stroke="#a5977f" stroke-dasharray="2 2" />
			<path d={trace} fill="none" stroke="#975923" stroke-width="1.5" stroke-linejoin="round" />
			{#if current !== null && current !== undefined}<circle
					cx={x(hour + 0.5)}
					cy={y(current)}
					r="2.8"
					fill="#703e20"
					stroke="#fff9ec"
					stroke-width=".8"
				/>{/if}
		</svg>
	{/if}
	<span>
		<strong>24 h price change</strong><small>
			{valid.length
				? signed(minimum) + ' to ' + signed(maximum) + ' $/MWh'
				: 'No hourly prices available'}
		</small>
	</span>
</span>

<style>
	.price-trend {
		display: inline-flex;
		align-items: center;
		gap: 6px;
		line-height: 1.15;
		color: #62492e;
	}
	.price-trend svg {
		width: 106px;
		height: 25px;
		flex: none;
	}
	.price-trend strong,
	.price-trend small {
		display: block;
		font-size: 11px;
		font-weight: 550;
	}
	.price-trend small {
		font-size: 10px;
		font-weight: 450;
		margin-top: 2px;
	}
	@media (max-width: 560px) {
		.price-trend {
			margin: 2px 0;
		}
		.price-trend svg {
			width: 90px;
		}
	}
</style>
