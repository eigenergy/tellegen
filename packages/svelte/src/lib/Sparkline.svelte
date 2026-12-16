<script lang="ts">
	import type { SolveIteration } from './api.js';
	import IterationChart from './components/IterationChart.svelte';

	let { iterations }: { iterations: SolveIteration[] } = $props();
</script>

<IterationChart {iterations} />
