<script lang="ts">
	import { getAppState, getController } from '../context.svelte.js';
	import { getPanelLayout } from '../panels.svelte.js';
	import PanelFrame from './PanelFrame.svelte';
	import CalculationSettings from './CalculationSettings.svelte';
	const app = getAppState();
	const maps = app.mapPrivacy;
	const mapNotice = $props.id();
	const ctrl = getController();
	const layout = getPanelLayout();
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
		<section class="map-privacy" aria-label="Map privacy">
			<h3>External maps</h3>
			<p id={mapNotice}>
				{#if maps.locked}
					External maps are disabled on this site.
				{:else}
					Map providers can see the area you view and your IP address. The network and diagrams work
					without external maps.
				{/if}
			</p>
			{#if !maps.locked}
				{#key maps.offer}
					{@const offer = maps.offer}
					{#if offer && (maps.view.kind === 'case' || maps.view.kind === 'study')}
						<p class="map-file">Current {maps.view.kind} · {maps.view.label}</p>
						<button
							type="button"
							class="secondary"
							aria-describedby={mapNotice}
							onclick={() => maps.setAllowed(offer, !maps.allowed)}
						>
							{maps.allowed ? 'Turn off' : 'Allow'} external maps for this {maps.view.kind}
						</button>
						<p>Switching cases or opening another file ends this permission.</p>
					{:else if !maps.disabled && maps.view.kind === 'mixed'}
						<p>
							External maps stay off while files share the map. Select one file and close the others
							to allow maps for it.
						</p>
					{/if}
				{/key}
				<label class="row">
					Disable external maps for all cases
					<input
						type="checkbox"
						class="switch"
						aria-describedby={mapNotice}
						checked={maps.disabled}
						onchange={(event) => maps.setDisabled(event.currentTarget.checked)}
					/>
				</label>
				{#if maps.saveFailed}<p role="status">This choice applies to this tab only.</p>{/if}
			{/if}
		</section>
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
	.settings-content {
		padding: 12px 16px 16px;
		font-size: var(--fs-body);
	}
	.map-privacy {
		margin-bottom: 16px;
	}
	.map-privacy p {
		margin: 4px 0 8px;
		color: var(--text-secondary);
		line-height: 1.4;
	}
	.map-privacy .map-file {
		overflow-wrap: anywhere;
		color: var(--ink);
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
		border: 1px solid var(--line);
		border-radius: var(--radius-control);
		background-color: var(--surface-control);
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
		color: var(--text-danger);
	}
	.footer {
		display: flex;
		justify-content: flex-end;
		margin-top: 16px;
	}
	.secondary {
		min-height: 28px;
		padding: 4px 10px;
		border: 1px solid var(--line);
		border-radius: var(--radius-control);
		background: var(--surface-control);
		color: var(--ink);
		font: inherit;
		cursor: pointer;
	}
	.secondary:hover {
		border-color: var(--border-strong);
	}
	select:focus-visible,
	input:focus-visible,
	.secondary:focus-visible {
		outline: 2px solid var(--focus-ring);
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
