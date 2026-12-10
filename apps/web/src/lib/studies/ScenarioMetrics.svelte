<script lang="ts">
	import type { ScenarioMetrics } from '@tellegen/engine';
	import type { ComparisonRow } from '@tellegen/svelte/webmcp';
	let { metrics, units, row }: { metrics: ScenarioMetrics; units?: unknown; row?: ComparisonRow } =
		$props();
	const reasons = {
		unserved_demand: 'Some demand was unserved.',
		missing_rank_metric: 'The ranking metric is unavailable.',
		missing_bus_prices: 'The price-dispersion limit needs a price at every bus.',
		price_dispersion_limit: 'Price dispersion exceeds the limit.'
	};
	const eligibility = $derived.by(() => {
		if (row?.eligible) return 'Qualifies';
		if (row?.ineligible_reason) return reasons[row.ineligible_reason];
		if (!metrics.fully_served) return reasons.unserved_demand;
		return row ? 'Outside limits' : null;
	});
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
{#if eligibility}<p>{eligibility}</p>{/if}
{#if metrics.solver_termination === 'AlmostSolved'}<small>
		The solver returned a reduced-accuracy estimate.
	</small>{/if}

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
