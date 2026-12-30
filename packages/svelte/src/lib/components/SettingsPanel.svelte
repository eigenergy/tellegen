<script lang="ts">
	import { getAppState, getController, getUiConfig } from '../context.svelte.js';
	import { getPanelLayout } from '../panels.svelte.js';
	import PanelFrame from './PanelFrame.svelte';
	import CalculationSettings from './CalculationSettings.svelte';
	import { SEQUENTIAL_PALETTES, sequentialGradient } from '../colors.js';
	import { SEQUENTIAL_PALETTE_IDS } from '../palette.svelte.js';
	const app = getAppState();
	const ctrl = getController();
	const layout = getPanelLayout();
	const ui = getUiConfig();
	const support = $derived(ctrl.dynamics.support);
	const unavailable = $derived(
		support !== null && !support.rms && !ctrl.water.configured && !ctrl.acOpfConfigured
	);
	let calculation = $state<ReturnType<typeof CalculationSettings>>();
	$effect(() => {
		if (app.settingsOpen) void ctrl.dynamics.probe();
	});

	/** Escape closes Settings when it has focus, or when nothing else does. A menu,
	 * dialog or select that handles Escape first marks the event, and wins. */
	function escape(event: KeyboardEvent) {
		if (event.key !== 'Escape' || event.defaultPrevented || !app.settingsOpen) return;
		const panel = layout.panels.find((candidate) => candidate.id === 'settings');
		if (!panel || !layout.shown(panel)) return;
		const active = document.activeElement;
		const inside = !!active?.closest('[data-panel="settings"]');
		if (!inside && active && active !== document.body) return;
		event.preventDefault();
		layout.close(panel);
		const opener = layout.opener(panel);
		if (opener?.isConnected) opener.focus();
	}
</script>

<svelte:window onkeydown={escape} />

<PanelFrame
	id="settings"
	title="Settings"
	side="right"
	order={35}
	width={380}
	bind:open={app.settingsOpen}
>
	<div class="settings-content" role="region" aria-label="Common settings">
		<CalculationSettings bind:this={calculation} />

		<h3>General</h3>
		<div class="row">
			<label for="setting-theme">Theme</label>
			<select
				id="setting-theme"
				value={app.preferences.theme ?? 'host'}
				onchange={(e) =>
					app.preferences.update({
						theme: e.currentTarget.value === 'host' ? null : e.currentTarget.value
					})}
			>
				<option value="host">System</option><option value="light">Light</option><option
					value="dark"
				>
					Dark
				</option>
			</select>
		</div>
		<div class="row">
			<label for="setting-bus-sizing">Bus sizing</label>
			<select
				id="setting-bus-sizing"
				value={app.busSizing}
				onchange={(e) => app.preferences.update({ busSizing: e.currentTarget.value })}
			>
				<option value="power">By power</option><option value="uniform">Uniform</option>
			</select>
		</div>
		<div class="row">
			<label for="setting-palette">Map colours</label>
			<span class="palette">
				<i
					class="swatch"
					aria-hidden="true"
					style:background={sequentialGradient(ui.theme ?? 'light', app.preferences.palette)}
				></i>
				<select
					id="setting-palette"
					value={app.preferences.palette}
					title="The ramp for prices, voltage, demand and water velocity"
					onchange={(e) => app.preferences.update({ palette: e.currentTarget.value })}
				>
					{#each SEQUENTIAL_PALETTE_IDS as id (id)}
						<option value={id}>{SEQUENTIAL_PALETTES[id].label}</option>
					{/each}
				</select>
			</span>
		</div>
		<div class="row">
			<label for="setting-glass">Translucent popups</label>
			<input
				id="setting-glass"
				type="checkbox"
				class="switch"
				checked={app.preferences.glass}
				title="Frosted glass behind popups, menus and tooltips over the map"
				onchange={(e) => app.preferences.update({ glass: e.currentTarget.checked })}
			/>
		</div>
		<div class="row">
			<label for="setting-motion">Motion</label>
			<input
				id="setting-motion"
				type="checkbox"
				class="switch"
				checked={app.preferences.motion}
				title="Power flowing along lines and values settling after a solve"
				onchange={(e) => app.preferences.update({ motion: e.currentTarget.checked })}
			/>
		</div>
		<div class="row">
			<label for="setting-experimental">Experimental features</label>
			<input
				id="setting-experimental"
				type="checkbox"
				class="switch"
				checked={app.preferences.experimental}
				disabled={unavailable}
				title={unavailable
					? 'Not in this build'
					: 'Dynamics, water networks and distribution optimization'}
				onchange={(e) => {
					if (!e.currentTarget.checked) {
						for (const mc of app.multiCases) mc.dispatch.stop();
					}
					app.preferences.update({ experimental: e.currentTarget.checked });
				}}
			/>
		</div>
		{#if app.preferences.error}<p class="error" role="alert">{app.preferences.error}</p>{/if}

		<div class="footer">
			<button
				class="secondary"
				onclick={() => {
					app.preferences.reset();
					if (ctrl.displayOptions.some((x) => x.mode === 'price')) app.displayMode = 'price';
					calculation?.restoreDefaults();
				}}
			>
				Restore defaults
			</button>
		</div>
	</div>
</PanelFrame>

<style>
	.palette {
		display: inline-flex;
		align-items: center;
		gap: var(--space-sm);
	}
	.swatch {
		width: 44px;
		height: 10px;
		border-radius: var(--radius-full);
		box-shadow: inset 0 0 0 1px rgb(var(--ink-rgb) / 0.12);
	}
	.settings-content {
		padding: 12px 16px 16px;
		font-size: var(--fs-body);
	}
	/* The calculation's groups above keep their own gap below, so General starts flush
	   when the calculation has no options. */
	h3 {
		margin: 0 0 2px;
		font-size: var(--fs-label);
		font-weight: 600;
		color: var(--text-secondary);
	}
	/* One setting per row: the name on the left, its control on the right. */
	.row {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: 12px;
		min-height: 34px;
		border-bottom: 1px solid var(--line);
	}
	select {
		flex: none;
		width: var(--settings-control-width, 150px);
		box-sizing: border-box;
		min-height: 28px;
		border: 1px solid var(--border-strong);
		border-radius: var(--radius-control);
		background-color: var(--raised);
		color: var(--ink);
		font: inherit;
	}
	input.switch {
		width: 16px;
		height: 16px;
		margin: 0;
		accent-color: var(--accent-fill);
	}
	.error {
		margin: 4px 0;
		color: var(--alarm);
	}
	.footer {
		display: flex;
		justify-content: flex-end;
		margin-top: 16px;
	}
	.secondary {
		min-height: 28px;
		padding: 4px 10px;
		border: 1px solid var(--border-strong);
		border-radius: var(--radius-control);
		background: var(--raised);
		color: var(--ink);
		font: inherit;
		cursor: pointer;
	}
	.secondary:hover {
		border-color: var(--text-tertiary);
	}
	select:focus-visible,
	input:focus-visible,
	.secondary:focus-visible {
		outline: 2px solid var(--accent);
		outline-offset: 2px;
	}
	@media (pointer: coarse) {
		.settings-content {
			font-size: 16px;
		}
		.row {
			min-height: 44px;
		}
		.secondary,
		select {
			min-height: 36px;
			font-size: 16px;
		}
	}
</style>
