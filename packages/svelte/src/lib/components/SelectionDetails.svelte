<script lang="ts">
	import { getAppState, getController } from '../context.svelte.js';
	import DemandSlider from './DemandSlider.svelte';
	import PowerFlowDetails from './PowerFlowDetails.svelte';
	import RatingSlider from './RatingSlider.svelte';
	import ResponseTrace from './ResponseTrace.svelte';
	import SensitivityReadout from './SensitivityReadout.svelte';
	import TopMovers from './TopMovers.svelte';

	let { onframe }: { onframe?: () => void } = $props();
	const app = getAppState();
	const ctrl = getController();
</script>

{#if ctrl.inspectedPoint}
	<SensitivityReadout {onframe} />
{:else if app.studyView || ctrl.activeFormulation === 'acpf'}
	<PowerFlowDetails {onframe} />
{:else}
	<SensitivityReadout {onframe} />
	{#if app.selectedBus !== null}
		<DemandSlider />
		<ResponseTrace />
	{:else if ctrl.selectedSensitivity || app.sensitivityLoading || ctrl.committedRating !== 0}
		<RatingSlider />
	{/if}
	{#if ctrl.showMoverSlot}<TopMovers />{/if}
{/if}
