<script lang="ts">
	import type { Snippet } from 'svelte';
	import { validateMcPfOptions } from '@tellegen/engine';
	import { getActionHandler, getAppState, getController } from '../context.svelte.js';
	import type { MulticonductorCase } from '../state.svelte.js';
	import { MC_PF_UNAVAILABLE, MC_PF_UNAVAILABLE_TITLE } from '../multiconductor.js';

	import McOpfControls from './McOpfControls.svelte';
	import McTimeControls from './McTimeControls.svelte';
	import type { DistributionCalculation } from '../controller/mc-opf.svelte.js';

	const onAction = getActionHandler();

	let {
		mc,
		busy = false,
		onsolve,
		onsettings,
		onresults,
		actions
	}: {
		/** The distribution case to solve. */
		mc: MulticonductorCase;
		/** Something else holds the case (a save or an import), so the run waits. */
		busy?: boolean;
		/** Run the multiconductor power flow; the caller chooses what follows it. */
		onsolve: () => void;
		/** Open the power flow settings. */
		onsettings: () => void;
		/** Reveal the case's dispatch report after a run or when revisiting it. */
		onresults?: () => void;
		/** Further buttons for the same row, such as saving the result. */
		actions?: Snippet;
	} = $props();

	const app = getAppState();
	const ctrl = getController();
	const log = app.log;
	const dispatchOffered = $derived(app.preferences.experimental && ctrl.acOpfConfigured);
	const timeOffered = $derived(app.preferences.experimental && !!mc.time.source);
	function choose(value: DistributionCalculation | 'mc_time') {
		if (value === 'mc_time') {
			void mc.time.choose(() => app.preferences.experimental);
			return;
		}
		mc.time.leave();
		const url = ctrl.acOpfWasmUrl;
		if (!url) return;
		const owner = mc;
		void owner.dispatch.choose(value, {
			url,
			enabled: () => app.preferences.experimental && !!ctrl.acOpfWasmUrl,
			current: () => app.activeMulti === owner
		});
	}
	const invalid = $derived(validateMcPfOptions(mc.mcOptions));
</script>

<div class="mc-solve">
	{#if dispatchOffered || timeOffered}
		<label class="calculation">
			Calculation
			<select
				value={mc.time.active ? 'mc_time' : mc.dispatch.calculation}
				disabled={busy || mc.solving}
				onchange={(e) => choose(e.currentTarget.value as DistributionCalculation | 'mc_time')}
			>
				<option value="mc_ac_pf">Distribution AC power flow</option>
				{#if dispatchOffered}
					<option value="mc_linear_opf">Linear OPF (experimental)</option>
					<option value="mc_ac_opf">Nonlinear AC OPF (experimental)</option>
				{/if}
				{#if timeOffered}<option value="mc_time">Time simulation (experimental)</option>{/if}
			</select>
		</label>
	{/if}
	{#if mc.time.active}
		<McTimeControls {mc} {busy} {onsettings} />
	{:else if mc.dispatch.active}
		<McOpfControls {mc} {busy} {onsettings} {onresults} />
	{:else}
		{#if !mc.mcPfSupported && mc.mcPfReason}<p class="note">{mc.mcPfReason}</p>{/if}
		{#if invalid}<p class="note">{invalid}</p>{/if}
		<button class="quiet" onclick={onsettings}>Power flow settings</button>
		<div class="actions">
			{#if mc.solving}
				<span role="status">Solving…</span>{#if mc.solveAbort}<button
						class="quiet"
						onclick={() => {
							onAction?.('stop');
							mc.solveAbort?.abort();
						}}
					>
						Cancel
					</button>{/if}
			{:else}
				<button
					class="primary"
					disabled={!mc.mcPfSupported || busy || !!invalid}
					onclick={() => {
						onAction?.('analysis');
						onsolve();
					}}
				>
					{mc.mcSolveLabel}
				</button>
			{/if}
			{@render actions?.()}
		</div>
		{#if !mc.mcPfSupported}<button
				class="text"
				onclick={() =>
					log.notify({
						severity: 'warning',
						title: MC_PF_UNAVAILABLE_TITLE,
						message: mc.mcPfReason ?? MC_PF_UNAVAILABLE,
						stage: 'Solve',
						subject: mc.fileName
					})}
			>
				Why unavailable
			</button>{/if}
	{/if}
</div>

<style>
	.calculation {
		display: grid;
		gap: 5px;
		margin-bottom: 10px;
		font-weight: 550;
	}
	.calculation select {
		min-width: 0;
		padding: 6px;
		font: inherit;
		color: var(--ink);
		background: var(--panel-bg);
		border: 1px solid var(--border-strong);
		border-radius: var(--radius-control);
	}

	.mc-solve {
		margin: 10px 0 14px;
	}
	.note {
		margin: 0 0 8px;
		color: var(--text-secondary);
		font-size: 12px;
		line-height: 1.5;
	}
	.actions {
		display: flex;
		flex-wrap: wrap;
		gap: 8px;
		align-items: center;
		margin-top: 10px;
	}
	button {
		font: inherit;
		padding: 7px 11px;
		border: 1px solid var(--border-strong);
		border-radius: var(--radius-control);
		background: transparent;
		color: var(--ink);
		cursor: pointer;
	}
	button:disabled {
		opacity: 0.45;
		cursor: default;
	}
	button.primary {
		background: var(--accent-fill);
		border-color: var(--accent-fill);
		color: var(--on-accent);
	}
	button.text {
		border: 0;
		padding: 6px 0;
		color: var(--text-secondary);
		font-size: 12px;
	}
	button:focus-visible {
		outline: 2px solid var(--accent, var(--accent));
		outline-offset: 2px;
	}
</style>
