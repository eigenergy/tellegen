<script lang="ts">
	import type { ComparisonRow } from '@tellegen/svelte/webmcp';
	let { failure, code }: { failure: NonNullable<ComparisonRow['failure']>; code?: string } =
		$props();
</script>

<details>
	<summary>Failure details</summary>
	<p>{failure.kind} · {failure.operation} · {failure.stage}{code ? ' · ' + code : ''}</p>
	{#if failure.equipment?.bus_ids.length}<p>Buses · {failure.equipment.bus_ids.join(', ')}</p>{/if}
	{#if failure.equipment?.branch_ids.length}<p>
			Branches · {failure.equipment.branch_ids.join(', ')}
		</p>{/if}
	{#each Object.entries(failure.evidence ?? {}) as [key, value] (key)}
		<p>{key} · {value}</p>
	{/each}
</details>
