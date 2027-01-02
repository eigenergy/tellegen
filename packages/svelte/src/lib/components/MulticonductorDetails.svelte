<script lang="ts">
	import DistributionResults from './DistributionResults.svelte';
	import McNetworkScope from './McNetworkScope.svelte';
	import McModelQualification from './McModelQualification.svelte';
	import McSolveControls from './McSolveControls.svelte';
	import { getAppState, getController, getUiConfig } from '../context.svelte.js';
	import { quantity, rgbaCss } from '../format.js';
	import {
		attachmentColor,
		schematicAction,
		edgeColor,
		EXCLUDED_ISLAND_BUS,
		neutralTerminal,
		phaseCss,
		phaseLabel,
		wiresLabel
	} from '../multiconductor.js';
	import { getPanelLayout } from '../panels.svelte.js';
	import { uiTheme } from './ui-theme.js';
	import { ATTACHMENT_NAMES } from '../diagram/schematic-equipment.js';
	import type { DistAttachmentKind } from '@tellegen/engine';

	const app = getAppState();
	const ctrl = getController();
	const panels = getPanelLayout();
	const config = getUiConfig();
	let preparingFixed = $state(false);
	let fixedError = $state<string | null>(null);
	let resultsFor = $state<string | null>(null);
	function openResults() {
		const panel = panels.panels.find((p) => p.id === config.distributionResultsPanel);
		if (panel) {
			app.requestDistributionView();
			const network = panels.panels.find((p) => p.id === 'network');
			if (network) panels.close(network);
			panel.setOpen(true);
			panels.activate(panel);
			if (panels.compact) panels.drawer = panel.id;
		} else resultsFor = app.activeMultiId;
	}

	/** A cleared or unparsable number field is not a request for zero load;
	 * only a finite value counts as an edit. */
	function parseLoadInput(raw: string): number | null {
		if (raw.trim() === '') return null;
		const value = Number(raw);
		return Number.isFinite(value) ? value : null;
	}
	// The map fills a bus from its first attachment. The schematic
	// and drawing use their own equipment symbols and keys.
	const busColors = $derived.by(() => {
		const mc = app.activeMulti;
		if (!mc?.view || mc.coordsKind !== 'geographic' || mc.schematic || mc.time.colors) return [];
		const shown = new Set<DistAttachmentKind>();
		for (const b of mc.view.buses) {
			if (b.attachmentKinds[0]) shown.add(b.attachmentKinds[0]);
		}
		return [...shown].sort();
	});

	const theme = uiTheme();
	const terminalColor = (t: string) => phaseCss(t, theme.current);
</script>

{#if app.activeMulti}
	{@const mc = app.activeMulti}
	{@const s = mc.summary}
	<h2>{mc.label}</h2>
	{#if mc.distribution}
		<p class="footnote">
			{#if mc.distribution.source_url}<a
					href={mc.distribution.source_url}
					target="_blank"
					rel="noreferrer"
				>
					Source data
				</a>{/if}
		</p>
	{/if}
	{#if s}
		<details class="case-details">
			<summary>
				{s.n_bus.toLocaleString('en-US')} buses, {s.n_edge.toLocaleString('en-US')}
				{s.n_edge === 1 ? 'branch' : 'branches'}
			</summary>
			<dl>
				<div>
					<dt>Buses</dt>
					<dd class="mono">{s.n_bus}</dd>
				</div>
				<div>
					<dt>Lines / switches / transformers</dt>
					<dd class="mono">{s.n_line} / {s.n_switch} / {s.n_transformer}</dd>
				</div>
				<div>
					<dt>Load</dt>
					<dd class="mono">{quantity(s.load_kw, 'kW')}</dd>
				</div>
				<div>
					<dt>Generation capacity</dt>
					<dd class="mono">{quantity(s.gen_kw, 'kW')}</dd>
				</div>
				<div>
					<dt>Sources / loads / generators</dt>
					<dd class="mono">{s.n_source} / {s.n_load} / {s.n_generator}</dd>
				</div>
				{#if s.n_ibr > 0 || s.n_shunt > 0 || (s.n_capacitor ?? 0) > 0}
					<div>
						<dt>IBRs / shunts / capacitors</dt>
						<dd class="mono">{s.n_ibr} / {s.n_shunt} / {s.n_capacitor ?? 0}</dd>
					</div>
				{/if}
				<div>
					<dt>File</dt>
					<dd class="mono">{mc.fileName}</dd>
				</div>
			</dl>
		</details>

		<dl>
			<div>
				<dt>Coordinates</dt>
				<dd>
					{mc.coordsKind === 'geographic'
						? 'Geographic'
						: mc.coordsKind === 'planar'
							? 'Drawing'
							: 'Generated diagram'}
				</dd>
			</div>
		</dl>
		<McNetworkScope
			scope={mc.mcPreparedScope}
			islands={mc.mcExcludedIslands}
			preview={!mc.result}
		/>
		{#if s.mc_fixed_controls}
			<p class="footnote">
				Using written equipment settings. Automatic controls are not run; original control records
				remain in the saved case.
			</p>
		{:else if s.mc_fixed_controls_available}
			<p class="footnote">
				Create a separate case with the written taps and capacitor settings and every fuse closed.
				Automatic controls will not run.
			</p>
			<button
				class="reset"
				disabled={preparingFixed}
				onclick={async () => {
					preparingFixed = true;
					fixedError = null;
					try {
						await ctrl.useWrittenEquipmentSettings(mc);
					} catch (error) {
						fixedError = error instanceof Error ? error.message : String(error);
					} finally {
						preparingFixed = false;
					}
				}}
			>
				Use written equipment settings
			</button>
		{/if}
		{#if fixedError}<p role="alert">{fixedError}</p>{/if}
		<McSolveControls
			{mc}
			onresults={openResults}
			onsettings={() => (app.settingsOpen = true)}
			onsolve={() => {
				void ctrl
					.solveMultiCase(mc, mc.mcOptions, undefined, mc.mcRequiresEnergizedSolve)
					.then(openResults)
					.catch(() => {});
			}}
		/>
		{#if mc.result && !mc.dispatch.active && !mc.time.active}<McModelQualification
				model={mc.result.load_model}
				compact
			/>
			<p class="footnote">{mc.result.iterations} iterations</p>
			<button class="reset" onclick={openResults}>View results</button>{/if}
	{/if}

	{#if resultsFor === mc.id}<DistributionResults caseState={mc} />{/if}

	{#if mc.selectedBus}
		{@const b = mc.selectedBus}
		{#if mc.mcExcludedIslands.some((island) => island.buses.includes(b.id))}<p role="status">
				{EXCLUDED_ISLAND_BUS}
			</p>{/if}
		<hr />
		<h3>Bus <span class="mono">{b.id}</span></h3>
		{@const neutral = neutralTerminal(b.terminals, b.neutral_terminal)}
		<div class="terminals">
			{#each b.terminals as t (t)}
				{@const label = phaseLabel(t, neutral)}
				<span
					class="term"
					class:grounded={b.grounded.includes(t)}
					style={`--tc:${terminalColor(t)}`}
					title={`Terminal ${label}${label === t ? '' : ` (${t} in the file)`}${b.grounded.includes(t) ? ', grounded' : ''}`}
				>
					{label}{#if b.grounded.includes(t)}<span class="gnd" aria-hidden="true">
							&#9178;
						</span>{/if}
				</span>
			{/each}
		</div>
		{#if b.attachmentKinds.length > 0}
			<p class="attachments">
				{b.attachmentKinds.map((kind) => ATTACHMENT_NAMES[kind]).join(', ')}
			</p>
		{:else}
			<p class="footnote">No attachments</p>
		{/if}
		{@const loadBranches = mc.mcLoadBranches.filter((load) => load.bus === b.id)}
		{#if loadBranches.length > 0 && !mc.time.active}
			<div class="load-editor">
				<h4>Load power</h4>
				{#each loadBranches as load (`${load.load}:${load.branch}`)}
					<div class="load-row">
						<span class="mono">
							{load.load}{loadBranches.length > 1 ? ` (${load.branch + 1})` : ''}
						</span>
						<label>
							P kW<input
								type="number"
								step="any"
								value={load.p_w / 1000}
								onchange={(event) => {
									const kw = parseLoadInput(event.currentTarget.value);
									if (kw === null) {
										event.currentTarget.value = String(load.p_w / 1000);
										return;
									}
									ctrl.queueMultiLoadPower(mc, load.load, load.branch, kw * 1000, load.q_var);
								}}
							/>
						</label>
						<label>
							Q kvar<input
								type="number"
								step="any"
								value={load.q_var / 1000}
								onchange={(event) => {
									const kvar = parseLoadInput(event.currentTarget.value);
									if (kvar === null) {
										event.currentTarget.value = String(load.q_var / 1000);
										return;
									}
									ctrl.queueMultiLoadPower(mc, load.load, load.branch, load.p_w, kvar * 1000);
								}}
							/>
						</label>
						<button
							class="quiet"
							disabled={load.p_w === load.base_p_w && load.q_var === load.base_q_var}
							onclick={() =>
								ctrl.queueMultiLoadPower(
									mc,
									load.load,
									load.branch,
									load.base_p_w,
									load.base_q_var
								)}
						>
							Reset
						</button>
					</div>
				{/each}
			</div>
		{/if}
	{:else if mc.selectedEdge}
		{@const e = mc.selectedEdge}
		<hr />
		<h3 class="mono">
			<i class="swatch" style={`--sc:${rgbaCss([...edgeColor(e.kind, e.closed)])}`}></i>
			{e.kind}
			{e.from}&#8201;&ndash;&#8201;{e.to}
		</h3>
		<dl>
			<div>
				<dt>Conductors</dt>
				<dd class="mono">{wiresLabel(e.n_phases, e.conductors.length > e.n_phases)}</dd>
			</div>
			{#if e.kind === 'switch'}
				<div>
					<dt>State</dt>
					<dd>{e.closed ? 'Closed' : 'Open'}</dd>
				</div>
			{/if}
		</dl>
		<div class="pairs">
			{#each e.conductors as [ft, tt], i (i)}
				<span class="pair">
					<span class="term" style={`--tc:${terminalColor(ft)}`}>{phaseLabel(ft)}</span>
					<span class="pair-dash mono">&ndash;</span>
					<span class="term" style={`--tc:${terminalColor(tt)}`}>{phaseLabel(tt)}</span>
				</span>
			{/each}
		</div>
	{/if}

	{#if busColors.length}
		<div class="mc-legend" role="group" aria-label="Bus color">
			<strong>Bus color</strong>
			{#each busColors as kind (kind)}
				<span>
					<i class="swatch" style={`--sc:${rgbaCss([...attachmentColor(kind)])}`}></i>
					{ATTACHMENT_NAMES[kind]}
				</span>
			{/each}
		</div>
	{/if}

	{#if mc.graph}<button
			class="reset"
			aria-pressed={mc.schematic}
			onclick={() => (mc.schematic = !mc.schematic)}
		>
			{schematicAction(mc.schematic, mc.coordsKind === 'geographic' ? 'map' : 'drawing')}
		</button>{/if}
	<button class="reset" onclick={() => app.requestFrame(mc.id)}>Fit case</button>
	<button class="reset" onclick={() => ctrl.removeMultiCase(mc)}>Remove</button>
{/if}

<style>
	.case-details {
		margin: 10px 0;
		font-size: 12px;
	}
	.case-details summary {
		cursor: pointer;
		color: var(--text-secondary);
	}
	.case-details dl {
		margin-top: 8px;
	}
	h2 {
		margin: 0 0 8px;
		font-size: 16px;
		font-weight: 600;
	}

	h3 {
		margin: 0 0 8px;
		font-size: 12px;
		font-weight: 600;
	}

	dl {
		margin: 0;
		font-size: 13px;
	}

	dl div {
		display: flex;
		justify-content: space-between;
		padding: 3px 0;
		gap: 12px;
	}

	dt {
		color: var(--text-secondary);
	}

	dd {
		margin: 0;
		text-align: right;
		/* Wrap the label instead of splitting a value sequence like 126 / 0 / 9. */
		white-space: nowrap;
	}

	.terminals {
		display: flex;
		flex-wrap: wrap;
		gap: 5px;
	}

	.term {
		display: inline-flex;
		align-items: center;
		gap: 2px;
		min-width: 18px;
		height: 20px;
		padding: 0 6px;
		border-radius: var(--radius-control);
		border: 1px solid color-mix(in srgb, var(--tc) 70%, #20242b);
		background: color-mix(in srgb, var(--tc) 26%, transparent);
		color: var(--ink);
		font-family: var(--font-sans);
		font-size: 13px;
	}

	.term.grounded {
		border-style: dashed;
	}

	.gnd {
		font-size: 12px;
		color: var(--text-secondary);
	}

	.attachments {
		font-size: var(--fs-body);
		margin: var(--space-sm) 0;
	}
	.attachments::first-letter {
		text-transform: uppercase;
	}

	.load-editor {
		margin-top: 14px;
		padding-top: 10px;
		border-top: 1px solid var(--line);
	}

	.load-editor h4 {
		margin: 0 0 8px;
		font-size: 13px;
	}

	.load-row {
		display: grid;
		grid-template-columns: minmax(70px, 1fr) 72px 72px auto;
		gap: 6px;
		align-items: end;
		margin-bottom: 7px;
	}

	.load-row label {
		display: flex;
		flex-direction: column;
		gap: 2px;
		font-size: 12px;
		color: var(--text-secondary);
	}

	.load-row input {
		min-width: 0;
		width: 100%;
		box-sizing: border-box;
		font: 12px var(--font-sans);
	}

	.load-row button {
		font-size: 12px;
	}

	.mc-legend {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-sm) var(--space-lg);
		margin-top: var(--space-lg);
		font-size: var(--fs-body);
		color: var(--text-secondary);
	}

	.mc-legend span {
		display: inline-flex;
		align-items: center;
		gap: 5px;
	}

	.mc-legend .swatch {
		border-radius: 50%;
	}

	.pairs {
		display: flex;
		flex-wrap: wrap;
		gap: 8px;
		margin-top: 8px;
	}

	.pair {
		display: inline-flex;
		align-items: center;
		gap: 3px;
	}

	.pair-dash {
		color: var(--text-secondary);
	}

	h3 .swatch {
		margin-right: 4px;
		vertical-align: -1px;
	}

	.swatch {
		display: inline-block;
		width: 10px;
		height: 10px;
		border-radius: var(--radius-control);
		background: var(--sc);
	}

	.footnote {
		margin: 8px 0 0;
		font-size: 12px;
		color: var(--text-tertiary);
		letter-spacing: 0;
	}

	hr {
		border: 0;
		border-top: 1px solid var(--line);
		margin: 12px 0;
	}
</style>
