<script lang="ts">
	import {
		busFields,
		type DrawingBusField,
		type DrawingResults
	} from '../diagram/drawing-presentation.js';
	let {
		fields,
		available,
		onchange,
		heading
	}: {
		fields: DrawingBusField[];
		available: DrawingResults['available'];
		onchange: (fields: DrawingBusField[]) => void;
		heading: string;
	} = $props();
	const names = { voltage: 'Voltage', angle: 'Angle', price: 'Price' };
</script>

<div role="group" aria-label={heading}>
	<strong>{heading}</strong>
	{#each busFields as field (field)}
		<label>
			<input
				type="checkbox"
				checked={fields.includes(field)}
				disabled={!available[field] && !fields.includes(field)}
				onchange={(e) =>
					onchange(
						busFields.filter((key) =>
							key === field ? e.currentTarget.checked : fields.includes(key)
						)
					)}
			/>
			{names[field]}
		</label>
	{/each}
</div>

<style>
	div {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: 8px;
	}
	strong {
		font-weight: 600;
	}
	label {
		display: inline-flex;
		align-items: center;
		gap: 3px;
	}
</style>
