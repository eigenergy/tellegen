<script lang="ts">
	import type { McDispatchChannel } from '@tellegen/engine';
	import { getActionHandler, getController } from '../context.svelte.js';
	import { quantity } from '../format.js';
	import { dispatchId } from '../controller/mc-opf.svelte.js';
	import type { MulticonductorCase } from '../state.svelte.js';
	import McNetworkScope from './McNetworkScope.svelte';
	import TraceChart from './dynamics/TraceChart.svelte';

	let {
		mc,
		busy,
		onsettings,
		onresults
	}: {
		mc: MulticonductorCase;
		busy: boolean;
		onsettings: () => void;
		onresults?: () => void;
	} = $props();
	const study = $derived(mc.dispatch);
	const inventory = $derived(study.inventory);
	const ctrl = getController();
	const onAction = getActionHandler();
	const nonlinear = $derived(study.calculation === 'mc_ac_opf');
	const disabled = $derived(mc.solving || busy);
	let query = $state('');
	let first = $state(0);
	const count = 8;
	const axes = ['active_w', 'reactive_var'] as const;
	function name(row: McDispatchChannel) {
		return `${row.target.kind === 'generator' ? 'Generator' : 'Inverter'} ${row.target.device}, channel ${row.target.channel + 1} at ${row.bus} ${row.terminals.join('–')}`;
	}
	const channels = $derived.by(() => {
		const rows = inventory?.channels ?? [];
		const needle = query.trim().toLowerCase();
		return needle ? rows.filter((r) => name(r).toLowerCase().includes(needle)) : rows;
	});
	const offset = $derived(first < channels.length ? first : 0);
	const last = $derived(study.samples.at(-1));
	async function run(refine = false) {
		onAction?.('analysis');
		const c = mc;
		if ((await study.run(refine)) && ctrl.app.activeMulti === c) onresults?.();
	}
</script>

<section aria-label="Distribution dispatch">
	{#if inventory}
		<fieldset {disabled}>
			{#if inventory.scope}
				<McNetworkScope scope={inventory.scope} preview={inventory.selection_required} />
				{#if inventory.selection_required}
					<label class="check">
						<input type="checkbox" bind:checked={study.energizedOnly} />Use the energized network
						only
					</label>
				{/if}
			{/if}
			<label>
				Minimize
				<select bind:value={study.objective}>
					<option value="auto">
						Automatic ({inventory.default_objective === 'dispatch_cost'
							? 'dispatch cost'
							: 'source import'})
					</option>
					<option value="source_import">Net source import (kW)</option>
					<option value="dispatch_cost" disabled={inventory.default_objective !== 'dispatch_cost'}>
						Dispatch cost
					</option>
				</select>
			</label>
			{#if inventory.default_objective === 'source_import'}<p>
					No costs are stated. The objective is net source power.
				</p>{/if}

			<details open={inventory.channels.length <= count}>
				<summary>
					Device controls: {study.controls.length} of {inventory.channels.length} selected
				</summary>
				{#if !inventory.channels.length}
					<p>No generators or inverters are available. A run can check the fixed case.</p>
				{:else}
					<p>
						Unselected channels keep their baseline P and Q. Equal bounds fix a value, including
						zero.
					</p>
					{#if inventory.channels.length > count}
						<input
							type="search"
							aria-label="Find dispatch channel"
							placeholder="Device, bus or terminal"
							bind:value={query}
							oninput={() => (first = 0)}
						/>
					{/if}
					{#each channels.slice(offset, offset + count) as row (dispatchId(row.target))}
						{@const selected = study.enabled[dispatchId(row.target)]}
						<div class="channel">
							<label class="check">
								<input
									type="checkbox"
									checked={!!selected}
									onchange={(e) => study.toggle(row, e.currentTarget.checked)}
								/>
								{name(row)}
							</label>
							<button
								class="locate"
								type="button"
								onclick={() => ctrl.selectMultiBus(mc.id, row.bus)}
							>
								Baseline: {quantity(row.baseline_w / 1000, 'kW')} / {quantity(
									row.baseline_var / 1000,
									'kvar'
								)}
							</button>
							{#if selected}
								{#each axes as key (key)}
									{@const unit = key === 'active_w' ? 'W' : 'var'}
									<div class="bounds">
										{#each [0, 1] as side (side)}
											<label>
												{side ? 'Max' : 'Min'}
												{unit}
												<input
													type="number"
													step="any"
													required
													min={row[key][0] ?? undefined}
													max={row[key][1] ?? undefined}
													aria-label={`${name(row)} ${side ? 'maximum' : 'minimum'} ${unit}`}
													bind:value={selected[key][side]}
												/>
											</label>
										{/each}
									</div>
								{/each}
							{/if}
						</div>
					{:else}<p>No matching channels</p>{/each}
					{#if channels.length > count}
						<div class="actions">
							<button disabled={offset === 0} onclick={() => (first = Math.max(0, offset - count))}>
								Previous
							</button>
							<span>
								{offset + 1}–{Math.min(offset + count, channels.length)} of {channels.length}
							</span>
							<button
								disabled={offset + count >= channels.length}
								onclick={() => (first = offset + count)}
							>
								Next
							</button>
						</div>
					{/if}
				{/if}
			</details>
		</fieldset>
		<button onclick={onsettings}>Model and solver settings</button>
	{/if}
	{#if study.loading}
		<div class="actions">
			<span role="status">{study.phase}…</span>
			<button
				onclick={() => {
					onAction?.('stop');
					study.stop();
				}}
			>
				Stop
			</button>
		</div>
	{:else if inventory}
		{#if study.problem}<p role="status">{study.problem}</p>{/if}
		<div class="actions">
			<button class="run" disabled={disabled || !!study.problem} onclick={() => void run()}>
				{nonlinear ? 'Run nonlinear OPF' : 'Run linear OPF'}
			</button>
			{#if onresults && study.report}<button onclick={onresults}>View dispatch</button>{/if}
		</div>
	{:else}
		<button {disabled} onclick={() => void study.inspect()}>Read current feeder</button>
	{/if}
	{#if study.error}<p role="alert">{study.error}</p>{/if}
	{#if last}
		<details open={study.loading}>
			<summary>Solver progress: iteration {last.iteration}</summary>
			<p>
				{last.restoration ? 'Recovering feasibility. ' : ''}Objective {quantity(
					last.objective,
					'',
					{ figures: 6 }
				)}, primal {last.primal_infeasibility.toExponential(2)}, dual {last.dual_infeasibility.toExponential(
					2
				)}, μ {last.barrier.toExponential(2)}
			</p>
			{#if study.samples.length > 1}
				<TraceChart
					time={Float64Array.from(study.samples, (s) => s.elapsed_s)}
					series={[
						{
							key: 'primal',
							label: 'Primal',
							data: study.samples.map((s) => s.primal_infeasibility),
							color: '--series-1'
						},
						{
							key: 'dual',
							label: 'Dual',
							data: study.samples.map((s) => s.dual_infeasibility),
							color: '--series-2'
						}
					]}
					unit=""
					xRange={[0, Math.max(0.001, last.elapsed_s)]}
					playhead={last.elapsed_s}
					ariaLabel="Primal and dual infeasibility"
					height={130}
				/>
			{/if}
		</details>
	{/if}
</section>

<style>
	section {
		font-size: 13px;
		overflow-wrap: anywhere;
	}
	fieldset {
		border: 0;
		min-width: 0;
		padding: 0;
		margin: 0;
	}
	label {
		display: grid;
		gap: 4px;
	}
	label.check,
	.actions {
		display: flex;
		align-items: center;
		gap: 7px;
	}
	.actions {
		flex-wrap: wrap;
		margin-block: 10px;
	}
	button,
	input,
	select {
		background: transparent;
		color: var(--ink);
		font: inherit;
		border: 1px solid var(--border-strong);
		padding: 6px;
		min-width: 0;
		border-radius: var(--radius-control);
	}
	input[type='number'],
	input[type='search'] {
		width: 100%;
		box-sizing: border-box;
	}
	button,
	summary {
		cursor: pointer;
	}
	button:disabled,
	fieldset:disabled {
		opacity: 0.55;
		cursor: default;
	}
	button.run {
		background: var(--accent-fill);
		border-color: var(--accent-fill);
		color: var(--on-accent, #fff);
	}
	.channel {
		border-top: 1px solid var(--line);
		padding-block: 8px;
	}
	.locate {
		border: 0;
		padding: 3px 0;
		font-size: 12px;
		text-decoration: underline;
	}
	.bounds {
		display: grid;
		grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);
		gap: 8px;
		margin-block: 5px;
		font-size: 12px;
	}
	details {
		margin-block: 12px;
	}
	p {
		margin: 6px 0;
		color: var(--text-secondary);
		font-size: 12px;
		line-height: 1.5;
	}
</style>
