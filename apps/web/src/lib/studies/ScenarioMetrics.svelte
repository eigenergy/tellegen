<script lang="ts">
	import type { ScenarioMetrics } from '@tellegen/engine';
	let { metrics, units }: { metrics: ScenarioMetrics; units?: unknown } = $props();
	function unit(name: string, fallback: string) {
		const value = units && typeof units === 'object' ? Reflect.get(units, name) : null;
		return typeof value === 'string' && value ? value : fallback;
	}
	const loadingUnit = $derived(unit('max_loading', 'fraction'));
	const number = new Intl.NumberFormat(undefined, { maximumFractionDigits: 5 });
</script>

{#if metrics.generation_cost_per_hour != null}<p>
		{number.format(metrics.generation_cost_per_hour)}
		{unit('generation_cost_per_hour', 'case cost units/h')} generation cost
	</p>{/if}
{#if metrics.lmp_stddev != null}<p>
		{number.format(metrics.lmp_stddev)}
		{unit('lmp_stddev', 'case cost units/MWh')} LMP standard deviation
	</p>{/if}
<small>{metrics.price_count} of {metrics.bus_count} bus prices available</small>
{#if metrics.max_loading != null}<small>
		{loadingUnit === 'fraction'
			? number.format(metrics.max_loading * 100) + '%'
			: number.format(metrics.max_loading) + ' ' + loadingUnit} maximum line loading
	</small>{/if}
{#if metrics.min_voltage != null}<small>
		{number.format(metrics.min_voltage)}
		{unit('min_voltage', 'pu')} minimum voltage
	</small>{/if}
{#if !metrics.fully_served}<p>Demand was unserved.</p>{/if}

<style>
	p,
	small {
		margin: 0;
	}
	small {
		display: block;
		color: var(--text-secondary);
		font-size: 12px;
	}
</style>
