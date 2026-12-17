<script lang="ts">
	import { tick, untrack, type Component, type Snippet } from 'svelte';
	import { getAppState, getController, getUiConfig } from '../context.svelte.js';
	import type { LocalCase } from '../state.svelte.js';
	import PanelFrame from './PanelFrame.svelte';
	import SavedNetworkDetails from './SavedNetworkDetails.svelte';
	import ModelDetails from './ModelDetails.svelte';
	import { getPanelLayout } from '../panels.svelte.js';
	import BusPicker from './BusPicker.svelte';
	import DemandSlider from './DemandSlider.svelte';
	import DisplayControls from './DisplayControls.svelte';
	import FormulationSelector from './FormulationSelector.svelte';
	import LearnMoreButton from './learn/LearnMoreButton.svelte';
	import LocalCaseDetails from './LocalCaseDetails.svelte';
	import NetworkStats from './NetworkStats.svelte';
	import PowerFlowDetails from './PowerFlowDetails.svelte';
	import DynamicsElementActions from './dynamics/DynamicsElementActions.svelte';
	import DynamicsLegend from './dynamics/DynamicsLegend.svelte';
	import RatingSlider from './RatingSlider.svelte';
	import ResponseTrace from './ResponseTrace.svelte';
	import SensitivityReadout from './SensitivityReadout.svelte';
	import SizeLegend from './SizeLegend.svelte';
	import SolveCard from './SolveCard.svelte';
	import TopMovers from './TopMovers.svelte';

	let {
		caseNote,
		flowDirections = false,
		initiallyOpen = true,
		followSelection = true
	}: {
		/** Optional host content rendered under a local case's stats. */
		caseNote?: Snippet<[LocalCase]>;
		flowDirections?: boolean;
		/** Open when it first mounts. */
		initiallyOpen?: boolean;
		/** Open and bring the panel forward when a bus or branch is selected. Off, a
		 * selection updates the panel without opening it. */
		followSelection?: boolean;
	} = $props();

	const app = getAppState();
	const ctrl = getController();
	const config = getUiConfig();

	/** Dynamics colours the map (at rest or playing back): its key replaces the steady-state one.
	 * The single-line diagram draws no dynamics layers. */
	const dynamicsKey = $derived(ctrl.dynamics.mapLayers.length > 0 && !ctrl.singleLineShown);
	const dynamicsSelection = $derived(
		app.mode === 'dynamics' &&
			!!app.activeLocal &&
			(app.selectedBus !== null || app.selectedBranch !== null)
	);

	const layout = getPanelLayout();
	let open = $state(untrack(() => initiallyOpen));
	let bodyEl = $state.raw<HTMLElement>();
	let attempt = $state(0);

	// A compact sheet remounts its controls when a diagram closes. Return the
	// loaded component synchronously so focus can return to the opener on tick.
	function detailsFor(load: () => Promise<{ default: Component }>) {
		let component: Component | undefined;
		return () => component ?? load().then((module) => (component = module.default));
	}
	const distributionDetails = detailsFor(() => import('./MulticonductorDetails.svelte'));
	const waterDetails = detailsFor(() => import('./WaterDetails.svelte'));

	/** The selection's readout and sliders are on the map, beside the element
	 * (`SelectionCard`), so this panel leaves them out and does not open for one. */
	const onMap = $derived(layout.selectionOnMap);
	/** A selection whose readout has resolved (or is resolving). */
	const busReadout = $derived(
		!onMap && app.selectedBus !== null && (ctrl.selectedSensitivity || app.sensitivityLoading)
	);
	const branchReadout = $derived(
		!onMap &&
			app.selectedBranch !== null &&
			(ctrl.selectedBranchData || ctrl.selectedSensitivity || app.sensitivityLoading)
	);
	/** Show the selection directly below the result when network statistics are available. */
	const selectionLeads = $derived(
		!!ctrl.networkStats &&
			!onMap &&
			(busReadout ||
				branchReadout ||
				(ctrl.activeFormulation === 'acpf' &&
					(app.selectedBus !== null || app.selectedBranch !== null)))
	);

	/** The diagram has its own colour tabs and key: the map's colour switch would only
	 * repeat them, so it steps aside while the diagram is shown. */
	const mapKeyOnly = $derived(
		!!ctrl.singleLineShown && !dynamicsSelection && !busReadout && !branchReadout
	);
	/** The key is drawn over the map (`MapKey`), so this panel leaves it out. */
	const keyOnMap = $derived(layout.keyOnMap && ctrl.drawnOnMap);
	const blockEmpty = $derived(mapKeyOnly && ctrl.activeFormulation !== 'acpf');

	/** The case list failed to load: a case file still opens. */
	function openFile() {
		const input = document.createElement('input');
		input.type = 'file';
		input.multiple = true;
		input.onchange = () => {
			if (input.files) void ctrl.ingestFiles(input.files, config.onFileImport);
		};
		input.click();
	}

	function showSelection() {
		const scroller = bodyEl?.closest('.panel-content');
		if (!scroller) return;
		const lead = layout.compact ? bodyEl?.querySelector<HTMLElement>('.selection-lead') : null;
		const top = lead
			? lead.getBoundingClientRect().top - scroller.getBoundingClientRect().top + scroller.scrollTop
			: 0;
		scroller.scrollTo({ top: Math.max(0, top - 8) });
	}

	/** Bring this panel forward for the selection whose readout it holds. */
	function reveal() {
		const panel = layout.panels.find((candidate) => candidate.id === 'network');
		if (panel && layout.picking(app.selectedBus !== null ? 'bus' : 'branch', panel)) return;
		open = true;
		// A selection's readout is in this panel: bring it to the front of its
		// dock, also when an agent made the selection, so the reader sees what
		// the agent pointed at. The Agent tab keeps its record of the call.
		if (panel) layout.activate(panel);
		if (layout.compact) layout.drawer = 'network';
		// The readout sits near the top: scroll the panel back so it is in view. The
		// phone sheet is short, so it scrolls to the readout itself.
		void tick().then(() => requestAnimationFrame(showSelection));
	}

	$effect(() => {
		const selection = app.selectedBus ?? app.selectedBranch;
		if (selection !== null && followSelection)
			untrack(() => {
				// The card on the map shows this selection: the panel stays as it is.
				if (!layout.selectionOnMap) reveal();
			});
	});

	// A selection made while the card showed it moves into this panel when the
	// view stops using the card: a diagram, a dynamics study or a narrow window.
	// A saved analysis and a network that is still loading show no readout.
	let cardHadIt = false;
	$effect(() => {
		const onMap = layout.selectionOnMap;
		const readout = !!ctrl.networkStats && !app.studyView;
		untrack(() => {
			const selection = app.selectedBus ?? app.selectedBranch;
			if (cardHadIt && !onMap && readout && selection !== null && followSelection) reveal();
			cardHadIt = onMap;
		});
	});
</script>

{#snippet details(label: string, load: () => Component | Promise<Component>)}
	{#key attempt}
		{#await load()}
			<p class="dim" role="status">Loading {label} details…</p>
		{:then Details}
			<Details />
		{:catch}
			<p class="load-failed" role="alert">Could not load {label} details</p>
			<button class="reset" onclick={() => attempt++}>Retry</button>
		{/await}
	{/key}
{/snippet}

<PanelFrame id="network" title="Network" side="left" order={10} width={320} bind:open>
	<div class="panel-body" id="control-panel-body" bind:this={bodyEl}>
		{#snippet selectionBlock()}
			{#if dynamicsSelection}
				<DynamicsElementActions />
				{#if dynamicsKey && !keyOnMap}
					<div class="dyn-key"><DynamicsLegend theme={config.theme} /></div>
				{/if}
			{:else if dynamicsKey}
				{#if !keyOnMap}<DynamicsLegend theme={config.theme} />{/if}
			{:else if ctrl.activeFormulation === 'acpf'}
				{#if !onMap}<PowerFlowDetails />{/if}
				{#if !mapKeyOnly && !keyOnMap}<DisplayControls {flowDirections} />{/if}
			{:else if busReadout}
				<SensitivityReadout />

				<DemandSlider />

				<ResponseTrace />

				{#if ctrl.showMoverSlot}
					<TopMovers />
				{/if}
			{:else if branchReadout}
				<SensitivityReadout />

				{#if ctrl.selectedSensitivity || app.sensitivityLoading}<RatingSlider />{/if}

				{#if ctrl.showMoverSlot}
					<TopMovers />
				{/if}
			{:else if !mapKeyOnly && !keyOnMap}
				<DisplayControls {flowDirections} />
			{/if}
		{/snippet}

		{#if app.studyView}
			<SavedNetworkDetails />
		{:else}
			{#if app.parsingFile}
				<p class="dim blink">Parsing&hellip;</p>
			{/if}

			{#snippet lead()}
				<!-- Keep the calculation behind the numbers and any previous-result warning together. -->
				<SolveCard embedded />
				{#if selectionLeads}
					<div class="selection-lead">{@render selectionBlock()}</div>
				{/if}
			{/snippet}

			{#if app.activeLocal}
				{#if app.activeLocal.diagram && app.activeLocal.view?.buses.length && !layout.toolbar}
					<div class="view-mode" aria-label="Coordinate display">
						<button
							aria-pressed={app.activeLocal.displayMode === 'geographic'}
							onclick={() => ctrl.setCaseDisplayMode(app.activeLocal!, 'geographic')}
						>
							Map
						</button>
						<button
							aria-pressed={app.activeLocal.displayMode === 'diagram'}
							onclick={() => ctrl.setCaseDisplayMode(app.activeLocal!, 'diagram')}
						>
							Diagram
						</button>
					</div>
				{/if}
				<LocalCaseDetails note={caseNote} {lead} />
			{/if}
			{#each app.hostedDistributionCases.filter((c) => c.distribution?.related_case_id === app.activeCaseId) as related (related.id)}
				<button
					class="reset mono"
					disabled={!!related.unavailable_reason || ctrl.loadingHostedDistribution === related.id}
					title={related.unavailable_reason ?? related.name}
					onclick={() => ctrl.activateHostedDistribution(related.id)}
				>
					{ctrl.loadingHostedDistribution === related.id ? 'Loading…' : 'Open distribution'}
				</button>
			{/each}
			{#if app.activeMulti}
				{@render details('distribution', distributionDetails)}
			{/if}
			{#if app.activeWater}
				{@render details('water', waterDetails)}
			{/if}
			{#if !ctrl.networkStats}
				{#if !app.activeLocal && !app.activeMulti && !app.activeWater}
					{#if ctrl.loadingHostedDistribution}
						<p class="dim blink">Loading&hellip;</p>
					{:else if ctrl.casesLoaded && app.cases.length === 0}
						<p class="dim">
							{app.hostedDistributionCases.length
								? 'No case'
								: config.loadDefaultCases
									? 'No cases'
									: 'Drop a case file'}
						</p>
						{#if config.loadDefaultCases}
							<button class="reset" onclick={ctrl.restoreDefaultCases}>
								Restore default cases
							</button>
						{/if}
					{:else if ctrl.casesFailed}
						<p class="load-failed" role="alert">Could not load the case list</p>
						{#if ctrl.casesError}
							<details class="load-details">
								<summary>Details</summary>
								<pre>{ctrl.casesError}</pre>
							</details>
						{/if}
						<div class="load-actions">
							<button
								class="reset"
								onclick={() => {
									config.onAction?.('retry');
									void ctrl.load();
								}}
							>
								Retry
							</button>
							<button class="reset" onclick={openFile}>Open case file</button>
						</div>
					{:else}
						<p class="dim blink">Loading&hellip;</p>
					{/if}
				{/if}
			{:else}
				{#if !app.activeLocal}
					<NetworkStats {lead} />
				{/if}

				{#if ctrl.activeSolvable?.network && !app.activeMulti && !layout.toolbar}
					{@const c = ctrl.activeSolvable}
					<button
						class="reset diagram-toggle"
						aria-pressed={c.schematic}
						onclick={() => {
							c.schematic = !c.schematic;
							// On a phone, the sheet would cover the diagram it opens.
							if (c.schematic && layout.compact) layout.drawer = null;
						}}
					>
						{c.schematic ? 'Show map' : 'Show diagram'}
					</button>
				{/if}

				<!-- On a phone the sheet is short: the key to the map's colours comes right after the
				     result and its File and Show diagram row, not below the fold. -->
				{#if app.compactLayout && !selectionLeads && !blockEmpty}
					<div class="compact-key">{@render selectionBlock()}</div>
				{/if}

				{#if ctrl.activeSolvable && !layout.toolbar}
					<div class="solve-controls">
						<div class="calculation" data-tour="calculation"><FormulationSelector /></div>
						<div class="learn"><LearnMoreButton /></div>
					</div>
				{/if}

				<ModelDetails details={ctrl.activeSolvable?.network?.model_details} />
				{#if !layout.toolbar}<BusPicker inline />{/if}

				<!-- Each section brings its own rule, and an empty one shows nothing, rule included. -->
				{#if !selectionLeads && !app.compactLayout && !blockEmpty}
					<div class="section">{@render selectionBlock()}</div>
				{/if}

				<!-- The diagram does not size buses by power, so the map's size key would mislead. -->
				{#if app.busSizing === 'power' && !ctrl.singleLineShown && !keyOnMap}
					<div class="section"><SizeLegend /></div>
				{/if}
			{/if}
		{/if}
	</div>
</PanelFrame>

<style>
	/* The key under a selection's dynamics actions, set off by the panel's own rule. */
	.dyn-key {
		margin-top: var(--space-lg);
		padding-top: var(--space-lg);
		border-top: 1px solid var(--line);
	}

	.panel-body {
		padding: 16px 18px;
	}

	/* The selection readout, set off from the result sentence above it. */
	.selection-lead {
		margin: 12px 0;
		padding: 12px 0;
		border-block: 1px solid var(--line);
	}

	/* The display key under the case stats on a phone: a gap, not touching. */
	.solve-controls {
		display: flex;
		align-items: start;
		flex-wrap: wrap;
		gap: var(--space-sm);
		margin-top: var(--space-md);
	}
	.calculation {
		flex: 1 1 205px;
		min-width: 0;
	}
	.compact-key {
		margin-top: 12px;
	}
	.learn {
		align-self: center;
	}
	.learn:not(:has(> *)) {
		display: none;
	}
	.compact-key:not(:has(> *)) {
		display: none;
	}

	.section {
		margin-top: 12px;
		padding-top: 12px;
		border-top: 1px solid var(--line);
	}
	.section:not(:has(> *)) {
		display: none;
	}

	.load-failed {
		margin: 0 0 8px;
		font-weight: 600;
		color: var(--text-danger);
	}
	.load-actions {
		display: flex;
		gap: 8px;
	}
	.load-details {
		margin: 0 0 8px;
		font-size: var(--fs-label);
	}
	.load-details summary {
		cursor: pointer;
		color: var(--text-secondary);
	}
	.load-details pre {
		margin: 4px 0 0;
		font: var(--fs-control) / var(--lh-snug) var(--font-mono);
		color: var(--text-secondary);
		white-space: pre-wrap;
		overflow-wrap: anywhere;
	}

	.view-mode {
		display: flex;
		gap: 4px;
		margin-bottom: 12px;
	}
	.view-mode button {
		border: 1px solid var(--line);
		border-radius: var(--radius-control);
		padding: 5px 10px;
		font: 12px/1.4 var(--font-display);
		color: var(--ink);
		background: var(--paper);
		cursor: pointer;
	}
	.view-mode button[aria-pressed='true'] {
		border-color: var(--accent);
		background: var(--accent-soft);
	}
	.view-mode button:focus-visible {
		outline: 2px solid var(--focus-ring);
		outline-offset: 2px;
	}
</style>
