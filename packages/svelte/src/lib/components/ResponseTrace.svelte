<script lang="ts">
	import { getController, getUiConfig } from '../context.svelte.js';
	import { readable } from '../format.js';
	import { markInk } from '../network-marks.js';
	import MarksKey from './MarksKey.svelte';

	// The reading beside the map's change ink: the buses whose generation
	// supplies a step of demand at the selected bus, then the key to the lines
	// the map inks. Hidden while the map draws another panel's marks.
	const ctrl = getController();
	const config = getUiConfig();
	const theme = $derived(config.theme === 'dark' ? 'dark' : 'light');
	const reading = $derived(ctrl.responseReading);
	const marks = $derived(ctrl.responseMarks);
	const shown = $derived(marks !== null && ctrl.networkMarks === marks);
	const network = $derived(ctrl.activeSolvable?.network);
	const mw = (value: number) => readable(value, 'MW', true);
	const labels = $derived(new Map(network?.buses.map((b) => [b.id, b.name])));
</script>

{#if reading && network && shown}
	<section class="response" aria-label="Network response" data-testid="response-trace">
		<header>
			<h4>
				{#if reading.perMw}Each MW added here{:else}{mw(reading.step).text} here{/if}
			</h4>
			<span class="basis">Linear estimate</span>
		</header>
		<table>
			<tbody>
				<tr><th colspan="2" scope="rowgroup">Generation change</th></tr>
				{#each reading.supply as source (source.bus)}
					{@const name = labels.get(source.bus)}
					<tr>
						<td>
							<i
								class="ring"
								style:border-color={markInk(theme, source.change >= 0 ? 'more' : 'less')}
							></i>Bus {source.bus}{#if name}<span class="name">{name}</span>{/if}
						</td>
						<td title={mw(source.change).exact}>{mw(source.change).text}</td>
					</tr>
				{/each}
				{#if reading.remaining}
					<tr>
						<td>{reading.remaining} other {reading.remaining === 1 ? 'bus' : 'buses'}, net</td>
						<td title={mw(reading.remainingChange).exact}>{mw(reading.remainingChange).text}</td>
					</tr>
				{/if}
			</tbody>
		</table>
		{#if marks}<MarksKey {marks} rings={false} />{/if}
	</section>
{/if}

<style>
	.response {
		margin-top: var(--space-lg);
		padding-top: var(--space-md);
		border-top: 1px solid var(--line);
		font-size: var(--fs-label);
	}
	header {
		display: flex;
		align-items: baseline;
		justify-content: space-between;
		gap: var(--space-sm);
	}
	h4 {
		margin: 0;
		font-size: var(--fs-body);
		font-weight: 600;
		color: var(--ink);
		font-variant-numeric: tabular-nums;
	}
	.basis,
	.name,
	th {
		color: var(--text-secondary);
	}
	table {
		width: 100%;
		border-collapse: collapse;
	}
	th {
		padding: var(--space-sm) 0 var(--space-3xs);
		font-weight: 400;
		text-align: left;
	}
	td {
		padding: var(--space-3xs) 0;
		border-top: 1px solid var(--line);
		vertical-align: baseline;
	}
	td:last-child {
		text-align: right;
		white-space: nowrap;
		font-variant-numeric: tabular-nums;
	}
	.name {
		margin-left: var(--space-xs);
	}
	/* The ring the map draws at a bus whose generation responds. */
	.ring {
		display: inline-block;
		width: 10px;
		height: 10px;
		margin-right: var(--space-sm);
		border: 2px solid;
		border-radius: 50%;
		vertical-align: middle;
	}
</style>
