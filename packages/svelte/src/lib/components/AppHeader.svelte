<script lang="ts">
	import { onDestroy, tick, type Snippet } from 'svelte';
	import { getAppState, getController, getUiConfig } from '../context.svelte.js';
	import { splitName } from '../format.js';
	import { FORMULATIONS } from '@tellegen/engine';
	import { commandTitle, getCommandRegistry, type Command } from '../commands.svelte.js';
	import { getPanelLayout } from '../panels.svelte.js';
	import BusPicker from './BusPicker.svelte';
	import CaseFileMenu from './CaseFileMenu.svelte';
	import FormulationSelector from './FormulationSelector.svelte';
	import LearnMoreButton from './learn/LearnMoreButton.svelte';

	let {
		start,
		onhome,
		headerStatus
	}: { start?: Snippet<[() => void, () => void]>; onhome?: () => void; headerStatus?: Snippet } =
		$props();
	const app = getAppState();
	const ctrl = getController();
	const config = getUiConfig();
	const layout = getPanelLayout();
	// The network's own controls are in this bar when it has room for them; the
	// Network panel shows them otherwise (see `PanelLayout.toolbar`).
	$effect(() => {
		layout.headerTools = true;
		return () => (layout.headerTools = false);
	});
	const networkTools = $derived(layout.toolbar && !app.studyView && !start);
	/** With the network's controls in the bar, a window narrower than this has
	 * no room for the Commands label and Docs beside them: Commands keeps its
	 * shortcut key and Docs moves into the Menu. */
	const TOOLS_MIN_WIDTH = 1400;
	const tight = $derived(networkTools && layout.viewportWidth < TOOLS_MIN_WIDTH);
	/** Panels with a tab that dock on the right: on a wide screen their toggle is in the top bar. */
	const sidePanels = $derived(
		layout.compact ? [] : layout.ordered().filter((p) => p.tab && layout.position(p) === 'right')
	);

	let fileInput = $state.raw<HTMLInputElement | undefined>(undefined);
	// Keep the picker on the user's click. Import checks the engine's
	// collection capability before reading the selected files.
	const folders = $derived(!!fileInput && 'webkitdirectory' in fileInput);
	function openFolder() {
		const input = document.createElement('input');
		input.type = 'file';
		input.webkitdirectory = true;
		input.multiple = true;
		input.onchange = () => {
			if (input.files?.length) void ctrl.ingestFolder(input.files, config.onFileImport);
		};
		input.click();
	}
	/** A distribution case's subtitle, like a transmission case's region: the region of the
	 * transmission case it hangs off, or "Distribution". A feeder id in its own name is not
	 * a region, so it is never shown. */
	function distributionRegion(id: string, name: string): string {
		const hosted = app.hostedDistributionCases.find((x) => x.id === id);
		const related = app.cases.find((x) => x.id === hosted?.distribution?.related_case_id);
		return (related ? splitName(related.name)[1] : '') || distributionDetail(name);
	}
	/** A hosted distribution case named like the other cases: "Texas7k distribution (Texas)". */
	function distributionTitle(c: (typeof app.hostedDistributionCases)[number]): string {
		const name = splitName(c.name)[0];
		const region = distributionRegion(c.id, name);
		return region ? `${name} (${region})` : name;
	}
	// Every case is also a palette command, so a case can be opened by name.
	const commands = getCommandRegistry();
	const isMac = typeof navigator !== 'undefined' && /Mac|iPhone|iPad/.test(navigator.platform);
	onDestroy(
		commands.registerSource((): Command[] => [
			// Dynamics is experimental: no commands until Settings turns it on.
			...(app.dynamicsEnabled
				? ([
						{
							id: 'dynamics:open',
							title: () => (app.mode === 'dynamics' ? 'Close Dynamics' : 'Open Dynamics'),
							keywords: ['dynamics', 'rms', 'transient', 'stability', 'mode'],
							run: () => (app.mode = app.mode === 'dynamics' ? 'steady' : 'dynamics')
						},
						...(config.dynamicsExample
							? [
									{
										id: 'dynamics:demo',
										title: 'Open WECC 240 dynamics demo',
										keywords: ['dynamics', 'wecc', 'demo', 'example', 'rms'],
										group: 'Cases' as const,
										run: () =>
											void ctrl.dynamics
												.openDemo()
												.catch((e) => app.reportError(e, { title: 'Could not open the demo' }))
									}
								]
							: [])
					] satisfies Command[])
				: []),
			...(app.dynamicsEnabled && ctrl.dynamics.active?.status === 'ready'
				? [
						{
							id: 'dynamics:run',
							title: 'Run dynamics simulation',
							keywords: ['dynamics', 'run', 'simulate'],
							run: () => {
								config.onAction?.('analysis');
								void ctrl.dynamics.run();
							}
						},
						{
							id: 'dynamics:play',
							title: () => (ctrl.dynamics.player.playing ? 'Pause playback' : 'Play dynamics'),
							keywords: ['dynamics', 'play', 'pause'],
							run: () => ctrl.dynamics.player.toggle()
						}
					]
				: []),
			// One command per calculation the open case can run, so typing "dc" or "ac" finds it.
			...(() => {
				const c = ctrl.activeSolvable;
				if (!c || c.solving || app.studyView) return [];
				return FORMULATIONS.filter((f) => ctrl.calculationOffered(c, f.id)).map((f): Command => ({
					id: `calculation:${f.id}`,
					title: `Run ${f.label}`,
					keywords: ['calculation', 'solve', 'run', f.id],
					run: () => {
						config.onAction?.('analysis');
						void ctrl.chooseCalculation(c, f.id);
					}
				}));
			})(),
			{
				id: 'open-file',
				title: 'Open case file…',
				keywords: ['import', 'upload', 'load'],
				group: 'Cases',
				run: () => fileInput?.click()
			},
			// The open case is not offered: switching to it would do nothing.
			...app.cases
				.filter((c) => !c.unavailableReason && (app.studyView || c.id !== app.activeCaseId))
				.map((c): Command => ({
					id: `case:${c.id}`,
					title: `Switch to ${c.name}`,
					group: 'Cases',
					keywords: ['case', 'network', 'open'],
					run: () => void ctrl.activateCase(c.id)
				})),
			...app.hostedDistributionCases
				.filter((c) => !c.unavailable_reason)
				.filter((c) => !app.multiCases.some((m) => m.hosted && m.id === c.id))
				.map((c): Command => ({
					id: `case:${c.id}`,
					title: `Switch to ${distributionTitle(c)}`,
					group: 'Cases',
					keywords: ['case', 'network', 'open', 'distribution', 'multiconductor', c.name],
					run: () => void ctrl.activateHostedDistribution(c.id)
				})),
			...app.localCases
				.filter((c) => app.studyView || c !== app.activeLocal)
				.map((c): Command => ({
					id: `case:${c.id}`,
					title: `Switch to ${c.label}`,
					group: 'Cases',
					keywords: ['case', 'network', 'open', 'local'],
					run: () => void ctrl.activateLocal(c)
				})),
			...app.multiCases
				.filter((c) => c !== app.activeMulti)
				.map((c): Command => ({
					id: `case:${c.id}`,
					title: `Switch to ${splitName(c.label)[0]}${(() => {
						const region = distributionRegion(c.id, splitName(c.label)[0]);
						return region ? ` (${region})` : '';
					})()}`,
					group: 'Cases',
					keywords: ['case', 'network', 'open', 'distribution', 'multiconductor'],
					run: () => void ctrl.activateMulti(c)
				}))
		])
	);
	/** Position the map controls and panels below the header. */
	function trackHeaderHeight(el: HTMLElement) {
		const observer = new ResizeObserver(() => {
			app.headerInset = Math.round(el.getBoundingClientRect().height);
		});
		observer.observe(el);
		app.headerInset = Math.round(el.getBoundingClientRect().height);
		return () => observer.disconnect();
	}

	/** "Distribution", unless the case's name already says so. */
	const distributionDetail = (name: string) => (/distribution/i.test(name) ? '' : 'Distribution');
	/** The open case, named as the case list names it. */
	const current = $derived.by((): { name: string; detail: string; perturbed: boolean } | null => {
		if (app.studyView)
			return { name: ctrl.savedNetworkName[0], detail: 'Saved study', perturbed: false };
		const water = app.activeWater;
		if (water) return { name: water.label, detail: 'Water', perturbed: false };
		const multi = app.activeMulti;
		if (multi) {
			const name = splitName(multi.label)[0];
			return { name, detail: distributionRegion(multi.id, name), perturbed: false };
		}
		const backend = app.active;
		if (backend) {
			const [name, region] = splitName(backend.name);
			return { name, detail: region, perturbed: backend.perturbed };
		}
		const local = app.activeLocal;
		if (local) return { name: local.label, detail: 'Local', perturbed: local.perturbed };
		return null;
	});
	// Bundled water networks not open yet; an open one is its case's chip.
	const waterExamplesPending = $derived(
		app.waterEnabled
			? ctrl.waterExamples.filter((example) => !ctrl.water.openedExample(example))
			: []
	);
	const hostedPending = $derived(
		app.hostedDistributionCases.filter(
			(s) => !app.multiCases.some((c) => c.hosted && c.id === s.id)
		)
	);
	const restorable = $derived(
		config.loadDefaultCases && ctrl.casesLoaded && ctrl.hiddenDefaults.size > 0
	);

	// Two menus share one pattern: a button that opens a list below it; Escape or
	// a click outside closes it and focus returns to the button.
	let caseMenuOpen = $state(false);
	let appMenuOpen = $state(false);
	let caseButton = $state.raw<HTMLButtonElement | undefined>(undefined);
	let caseList = $state.raw<HTMLElement | undefined>(undefined);
	let appButton = $state.raw<HTMLButtonElement | undefined>(undefined);
	let appList = $state.raw<HTMLElement | undefined>(undefined);

	async function toggleCaseMenu() {
		caseMenuOpen = !caseMenuOpen;
		appMenuOpen = false;
		if (caseMenuOpen) {
			await tick();
			caseList
				?.querySelector<HTMLElement>('.case-chip.active .case-activate, .case-activate')
				?.focus();
		}
	}
	async function toggleAppMenu() {
		appMenuOpen = !appMenuOpen;
		caseMenuOpen = false;
		if (appMenuOpen) {
			await tick();
			appList?.querySelector<HTMLElement>('[role="menuitem"]')?.focus();
		}
	}
	function closeMenus(returnFocus = false) {
		const button = caseMenuOpen ? caseButton : appMenuOpen ? appButton : undefined;
		caseMenuOpen = false;
		appMenuOpen = false;
		if (returnFocus) button?.focus();
	}
	/** Arrow keys move through the app menu's items, as in any menu. */
	function menuKeys(event: KeyboardEvent) {
		const items = [...(appList?.querySelectorAll<HTMLElement>('[role="menuitem"]') ?? [])].filter(
			(item) => item.offsetParent !== null
		);
		const index = items.indexOf(document.activeElement as HTMLElement);
		const next =
			event.key === 'ArrowDown'
				? items[(index + 1) % items.length]
				: event.key === 'ArrowUp'
					? items[(index - 1 + items.length) % items.length]
					: event.key === 'Home'
						? items[0]
						: event.key === 'End'
							? items[items.length - 1]
							: null;
		if (next) {
			event.preventDefault();
			next.focus();
		}
	}
	function pick(run: () => unknown) {
		closeMenus(appMenuOpen);
		run();
	}
	/** Open Settings, or bring it to the front when it is open behind another
	 * panel: on a phone this menu is the only way to reach it. */
	function openSettings() {
		closeMenus();
		if (app.zen) app.zen = false;
		if (!layout.show('settings')) app.settingsOpen = true;
	}
</script>

<svelte:window
	onkeydown={(event) => {
		if (event.key === 'Escape' && (caseMenuOpen || appMenuOpen)) {
			event.preventDefault();
			closeMenus(true);
		}
	}}
	onpointerdown={(event) => {
		const target = event.target as Node;
		if (caseMenuOpen && !caseList?.contains(target) && !caseButton?.contains(target))
			caseMenuOpen = false;
		if (appMenuOpen && !appList?.contains(target) && !appButton?.contains(target))
			appMenuOpen = false;
	}}
/>

<header
	class={{ 'over-map': !start, tight }}
	{@attach trackHeaderHeight}
	style:--header-height="{app.headerInset}px"
>
	{#snippet brand()}
		<svg viewBox="0 0 24 24" width="22" height="22" aria-hidden="true">
			<path
				class="brand-stroke"
				d="M12 4V9M5 9H19M4 19V16L12 9L20 16V19"
				stroke-width="2"
				stroke-linejoin="round"
				stroke-linecap="round"
				fill="none"
			/>
			<g class="brand-node">
				<circle cx="4" cy="19" r="3" />
				<circle cx="12" cy="4" r="3" />
				<circle cx="20" cy="19" r="3" />
			</g>
		</svg>
		<span class="wordmark">tellegen</span>
	{/snippet}
	<h1>
		{#if onhome}
			<button
				class="brand"
				aria-label="Tellegen home"
				onclick={() => {
					caseMenuOpen = appMenuOpen = false;
					onhome?.();
				}}
			>
				{@render brand()}
			</button>
		{:else}
			<span class="brand">{@render brand()}</span>
		{/if}
	</h1>

	<div class="case-menu">
		<button
			class="case-button"
			data-tour="case-menu"
			bind:this={caseButton}
			disabled={!caseButton}
			aria-expanded={caseMenuOpen}
			aria-controls="tellegen-case-list"
			aria-haspopup="true"
			title="Choose or open a case"
			onclick={toggleCaseMenu}
		>
			{#if current}
				<span class="case-name">{current.name}</span>
				{#if current.detail}<span class="case-detail">{current.detail}</span>{/if}
				{#if current.perturbed}<span class="edited" title="Edited">Edited</span>{/if}
			{:else}
				<span class="case-name">
					{start || ctrl.casesLoaded || ctrl.casesFailed ? 'Open a case' : 'Loading…'}
				</span>
				{@const opened =
					app.cases.length +
					app.localCases.length +
					app.multiCases.length +
					(app.waterEnabled ? app.waterCases.length : 0)}
				{#if start && opened}<span class="case-detail">{opened} in this tab</span>{/if}
			{/if}
			<svg class="chevron" width="12" height="12" viewBox="0 0 12 12" aria-hidden="true">
				<path d="m3 4.5 3 3 3-3" fill="none" stroke="currentColor" stroke-width="1.5" />
			</svg>
		</button>
		<div
			class="popover case-list"
			id="tellegen-case-list"
			bind:this={caseList}
			hidden={!caseMenuOpen}
		>
			<nav aria-label="Cases">
				<ul>
					{#each app.cases as c (c.id)}
						{@const [cname, cregion] = splitName(c.name)}
						<li class={['case-chip', { active: !app.studyView && app.activeCaseId === c.id }]}>
							<button
								class="case-activate"
								disabled={!!c.unavailableReason}
								title={c.unavailableReason ?? undefined}
								aria-current={!app.studyView && app.activeCaseId === c.id ? 'true' : undefined}
								onclick={() => pick(() => ctrl.activateCase(c.id))}
							>
								<span class="cname">{cname}</span>
								<span class="cregion">{c.unavailableReason ? 'Unavailable' : cregion}</span>
								{#if c.perturbed}<span class="edited">Edited</span>{/if}
							</button>
						</li>
					{/each}
					{#each hostedPending as c (c.id)}
						<li class="case-chip">
							<button
								class="case-activate"
								disabled={!!c.unavailable_reason}
								title={c.unavailable_reason ?? undefined}
								onclick={() => pick(() => ctrl.activateHostedDistribution(c.id))}
							>
								<span class="cname">{splitName(c.name)[0]}</span>
								<span class="cregion">
									{c.unavailable_reason
										? 'Unavailable'
										: ctrl.loadingHostedDistribution === c.id
											? 'Loading…'
											: distributionRegion(c.id, splitName(c.name)[0])}
								</span>
							</button>
						</li>
					{/each}
					{#each app.localCases as c (c.id)}
						<li
							class={[
								'case-chip',
								'local',
								{ active: !app.studyView && app.activeLocalId === c.id }
							]}
						>
							<button
								class="case-activate"
								title={c.label}
								aria-current={!app.studyView && app.activeLocalId === c.id ? 'true' : undefined}
								onclick={() => pick(() => ctrl.activateLocal(c))}
							>
								<span class="cname">{c.label}</span>
								<span class="cregion">Local</span>
								{#if c.perturbed}<span class="edited">Edited</span>{/if}
							</button>
							<button
								class="case-remove"
								aria-label="Remove {c.label}"
								title="Remove {c.label}"
								onclick={(e) => ctrl.removeLocalCase(c, e)}
							>
								<svg width="12" height="12" viewBox="0 0 12 12" aria-hidden="true">
									<path d="m3 3 6 6m0-6-6 6" stroke="currentColor" stroke-width="1.4" />
								</svg>
							</button>
						</li>
					{/each}
					{#each app.multiCases as c (c.id)}
						<li
							class={['case-chip', { local: !c.hosted, active: app.activeMultiId === c.id }]}
							data-testid="distribution-case-chip"
						>
							<button
								class="case-activate"
								aria-current={app.activeMultiId === c.id ? 'true' : undefined}
								onclick={() => pick(() => ctrl.activateMulti(c))}
							>
								<span class="cname">{splitName(c.label)[0]}</span>
								<span class="cregion">{distributionRegion(c.id, splitName(c.label)[0])}</span>
							</button>
							{#if !c.hosted}
								<button
									class="case-remove"
									aria-label="Remove {c.label}"
									title="Remove {c.label}"
									onclick={(e) => ctrl.removeMultiCase(c, e)}
								>
									<svg width="12" height="12" viewBox="0 0 12 12" aria-hidden="true">
										<path d="m3 3 6 6m0-6-6 6" stroke="currentColor" stroke-width="1.4" />
									</svg>
								</button>
							{/if}
						</li>
					{/each}
					{#each waterExamplesPending as example (example.id)}
						<li class="case-chip" data-testid="water-example-chip">
							<button
								class="case-activate"
								disabled={ctrl.water.loadingExample !== null}
								onclick={() => pick(() => ctrl.water.openExample(example))}
							>
								<span class="cname">{example.label}</span>
								<span class="cregion">
									{ctrl.water.loadingExample === example.id ? 'Loading…' : example.region}
								</span>
							</button>
						</li>
					{/each}
					{#each app.waterEnabled ? app.waterCases : [] as c (c.id)}
						<li
							class={['case-chip', 'local', { active: app.activeWaterId === c.id }]}
							data-testid="water-case-chip"
						>
							<button
								class="case-activate"
								aria-current={app.activeWaterId === c.id ? 'true' : undefined}
								onclick={() => pick(() => ctrl.water.activate(c))}
							>
								<span class="cname">{splitName(c.label)[0]}</span>
								<span class="cregion">Water</span>
							</button>
							<button
								class="case-remove"
								aria-label="Remove {c.label}"
								title="Remove {c.label}"
								onclick={(e) => ctrl.water.remove(c, e)}
							>
								<svg width="12" height="12" viewBox="0 0 12 12" aria-hidden="true">
									<path d="m3 3 6 6m0-6-6 6" stroke="currentColor" stroke-width="1.4" />
								</svg>
							</button>
						</li>
					{/each}
				</ul>
			</nav>
			<div class="case-actions">
				<button class="action" onclick={() => pick(() => fileInput?.click())}>
					<span>Open case file…</span>
				</button>
				{#if folders}
					<button class="action" onclick={() => pick(openFolder)}>
						<span>Open folder…</span>
					</button>
				{/if}
				{#if restorable}
					<button class="action" onclick={() => pick(ctrl.restoreDefaultCases)}>
						<span>Restore default cases</span>
					</button>
				{/if}
			</div>
		</div>
	</div>

	{#if networkTools}
		<div class="workbar" role="group" aria-label="Network">
			{#if app.activeLocal}<CaseFileMenu bar />{/if}
			{#if ctrl.networkStats && ctrl.activeSolvable}
				<div class="calculation" data-tour="calculation"><FormulationSelector bar /></div>
				<LearnMoreButton compact />
				{#if ctrl.singleLineCase}
					{@const c = ctrl.singleLineCase}
					<button
						class="tool diagram-toggle"
						aria-pressed={c.schematic}
						onclick={() => (c.schematic = !c.schematic)}
					>
						{c.schematic ? 'Show map' : 'Show diagram'}
					</button>
				{/if}
			{/if}
		</div>
	{/if}

	{@render headerStatus?.()}
	<div class="tools">
		{#if networkTools && ctrl.networkStats}<BusPicker bar />{/if}
		{#if app.zen}
			<button
				class="tool"
				aria-label="Show panels"
				title="Show panels (Esc)"
				onclick={() => (app.zen = false)}
			>
				<span class="panels-label">Show panels</span><span class="panels-short">Panels</span>
			</button>
		{/if}
		<!-- A panel that docks on the right (Dynamics) opens here, apart from the left tabs. -->
		{#each sidePanels as panel (panel.id)}
			<button
				class="tool wide-only"
				aria-pressed={layout.shown(panel)}
				onclick={() => {
					if (app.zen) app.zen = false;
					layout.toggle(panel);
				}}
			>
				{panel.title}
			</button>
		{/each}
		<button
			class="tool wide-only"
			data-tour="commands"
			onclick={() => commands.show()}
			aria-keyshortcuts={isMac ? 'Meta+K' : 'Control+K'}
			title="Search commands, cases and panels"
		>
			<span class={{ 'sr-only': tight }}>Commands</span>
			<kbd>{isMac ? '⌘K' : 'Ctrl K'}</kbd>
		</button>
		<a class="tool wide-only roomy" href={config.docsHref} target="_blank" rel="noreferrer">Docs</a>
		<div class="app-menu">
			<button
				class="tool"
				bind:this={appButton}
				disabled={!appButton}
				data-tour="app-menu"
				aria-expanded={appMenuOpen}
				aria-haspopup="menu"
				aria-controls="tellegen-app-menu"
				onclick={toggleAppMenu}
			>
				Menu<svg class="chevron" width="12" height="12" viewBox="0 0 12 12" aria-hidden="true">
					<path d="m3 4.5 3 3 3-3" fill="none" stroke="currentColor" stroke-width="1.5" />
				</svg>
			</button>
			<div
				class="popover app-list"
				id="tellegen-app-menu"
				role="menu"
				aria-label="Menu"
				tabindex="-1"
				bind:this={appList}
				hidden={!appMenuOpen}
				onkeydown={menuKeys}
			>
				<button role="menuitem" class="narrow-only" onclick={() => pick(() => commands.show())}>
					Commands
				</button>
				<button role="menuitem" onclick={openSettings}>Settings</button>
				<button role="menuitem" onclick={() => pick(() => layout.reset())}>Reset layout</button>
				{#each commands.commands.filter((c) => c.menu) as command (command.id)}
					<button role="menuitem" onclick={() => pick(() => command.run())}>
						{commandTitle(command)}
					</button>
				{/each}
				<hr />
				<a
					role="menuitem"
					class="narrow-only tight-too"
					href={config.docsHref}
					target="_blank"
					rel="noreferrer"
					onclick={() => closeMenus()}
				>
					Docs
				</a>
				{#each config.menuLinks ?? [] as link (link.href)}
					<a role="menuitem" href={link.href} onclick={() => closeMenus()}>{link.label}</a>
				{/each}
				<!-- The Credits page names the lab; a host without it lists the lab here. -->
				{#if config.orgLabel && !config.showFooter}
					<a
						role="menuitem"
						href={config.orgHref}
						target="_blank"
						rel="noreferrer"
						onclick={() => closeMenus()}
					>
						{config.orgLabel}
					</a>
				{/if}
			</div>
		</div>
	</div>
	<input
		type="file"
		accept={`.zip,${app.waterEnabled ? '.inp,' : ''}.m,.raw,.rawx,.aux,.epc,.pwb,.dss,.pwd,.csv,.json,.geojson,.xml,.xiidm,.uct,.ucte,.cdf,.glm,.sinx,.dyr`}
		multiple
		hidden
		bind:this={fileInput}
		onchange={(e) => {
			const input = e.currentTarget;
			// Pass the FileList through unchanged: the controller checks its declared
			// count before materializing any entries.
			if (input.files) ctrl.ingestFiles(input.files, config.onFileImport);
			input.value = '';
		}}
	/>
</header>

{@render start?.(() => fileInput?.click(), openFolder)}

<style>
	/* One quiet bar: the wordmark, the case menu, and the tools. It is opaque,
	   so the map starts below it. */
	header {
		position: absolute;
		top: 0;
		left: 0;
		right: 0;
		z-index: var(--z-header);
		display: flex;
		align-items: center;
		gap: 12px;
		height: 48px;
		padding: 0 12px 0 16px;
		background: var(--panel);
		border-bottom: 1px solid var(--line);
		font-family: var(--font-sans);
	}

	/* Only the map needs a gradient. An opaque layer above its canvas can
	   make Chromium skip the bottom 48 px in flipped rows. */
	header.over-map {
		background: linear-gradient(var(--panel), var(--panel));
	}

	.brand {
		flex: none;
		display: flex;
		align-items: center;
		gap: 8px;
	}

	button.brand {
		min-height: 40px;
		border: 0;
		padding: 0;
		background: none;
	}
	button.brand:hover {
		color: var(--accent);
	}
	button.brand:focus-visible {
		outline: 2px solid var(--accent);
		outline-offset: 2px;
	}
	.brand-stroke {
		stroke: var(--ink);
	}

	.brand-node {
		fill: var(--accent);
	}

	h1 {
		flex: none;
		margin: 0;
		font-size: 16px;
		font-weight: 650;
		letter-spacing: -0.02em;
	}

	button {
		font: inherit;
		color: inherit;
		cursor: pointer;
	}

	.case-menu,
	.app-menu {
		position: relative;
		min-width: 0;
	}

	.case-menu {
		flex: 0 1 auto;
		margin-left: 8px;
	}

	.case-button {
		display: flex;
		align-items: baseline;
		gap: 8px;
		max-width: 100%;
		height: 32px;
		padding: 0 10px;
		border: 1px solid var(--line);
		border-radius: var(--radius-control);
		background: var(--raised);
		text-align: left;
	}

	.case-button:hover,
	.tool:hover {
		border-color: var(--border-strong);
		background: var(--surface-hover);
	}

	.case-button:hover {
		background: var(--raised);
		box-shadow: inset 0 0 0 1px var(--border-strong);
	}

	.case-button[aria-expanded='true'] {
		border-color: var(--accent);
	}

	.case-name {
		align-self: center;
		min-width: 0;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
		font-size: var(--fs-body);
		font-weight: 600;
	}

	.case-detail {
		align-self: center;
		flex: none;
		color: var(--text-secondary);
		font-size: var(--fs-body);
		white-space: nowrap;
	}

	.chevron {
		align-self: center;
		flex: none;
		color: var(--text-secondary);
	}

	.popover {
		position: absolute;
		top: calc(100% + 6px);
		z-index: var(--z-menu);
		background: var(--surface-menu);
		border: 1px solid var(--line);
		border-radius: var(--radius-panel);
		box-shadow: var(--elev-menu);
		animation: drop var(--dur-fast) var(--ease-out);
	}

	.popover[hidden] {
		display: none;
	}

	.case-list {
		left: 0;
		width: 320px;
		max-width: calc(100vw - 24px);
		max-height: min(70vh, 560px);
		overflow: auto;
		padding: 4px;
	}

	.case-list ul {
		list-style: none;
		margin: 0;
		padding: 0;
	}

	/* Dense list: the condensed face fits long case names on one line. */
	.case-chip {
		position: relative;
		display: flex;
		align-items: stretch;
		border-radius: var(--radius-control);
		font-family: var(--font-condensed);
	}

	.case-chip:hover {
		background: var(--surface-hover);
	}

	.case-chip.active {
		background: var(--accent-soft);
	}

	.case-activate {
		flex: 1;
		min-width: 0;
		display: flex;
		align-items: baseline;
		gap: 8px;
		padding: 7px 8px 7px 10px;
		border: 0;
		background: none;
		text-align: left;
	}

	.case-activate:disabled {
		color: var(--text-secondary);
		cursor: not-allowed;
	}

	.cname {
		min-width: 0;
		overflow: hidden;
		text-overflow: ellipsis;
		white-space: nowrap;
		font-size: var(--fs-body);
		font-weight: 600;
	}

	.cregion {
		flex: none;
		color: var(--text-secondary);
		font-size: var(--fs-label);
		white-space: nowrap;
	}

	.case-remove {
		flex: none;
		display: grid;
		place-items: center;
		width: 32px;
		border: 0;
		border-radius: var(--radius-control);
		background: none;
		color: var(--text-tertiary);
	}

	.case-remove:hover,
	.case-remove:focus-visible {
		color: var(--text-danger);
		background: var(--surface-hover);
	}

	/* With a mouse, Remove shows on the row under the pointer or with keyboard focus, not on
	   every row, and not on a row that only holds focus because the menu opened on it. */
	@media (hover: hover) {
		.case-remove {
			opacity: 0;
		}
		.case-chip:hover .case-remove,
		.case-chip:has(:focus-visible) .case-remove {
			opacity: 1;
		}
	}

	.case-actions {
		display: grid;
		gap: 2px;
		margin-top: 4px;
		padding-top: 4px;
		border-top: 1px solid var(--line);
	}

	.action {
		display: flex;
		align-items: center;
		padding: 7px 10px;
		border: 0;
		border-radius: var(--radius-control);
		background: none;
		text-align: left;
		font-size: var(--fs-body);
		font-weight: 500;
	}

	.action:hover {
		background: var(--surface-hover);
	}

	/* An edited case: a small accent dot and the word. It is plain inline text, so it
	   lines up with the names beside it however the row aligns them. */
	.edited {
		flex: none;
		color: var(--text-accent);
		font-size: var(--fs-label);
		font-weight: 500;
		white-space: nowrap;
	}
	.case-button .edited {
		align-self: center;
	}
	.edited::before {
		content: '';
		display: inline-block;
		width: 6px;
		height: 6px;
		margin-right: 4px;
		border-radius: 50%;
		background: currentColor;
		vertical-align: 0.08em;
	}

	/* The active network's controls: File, calculation and the diagram switch. */
	.workbar {
		flex: none;
		display: flex;
		align-items: center;
		gap: 8px;
		white-space: nowrap;
		padding-left: 12px;
		border-left: 1px solid var(--line);
	}
	/* Nothing to show for this case: no cell and no rule. */
	.workbar:not(:has(> *)) {
		display: none;
	}
	.workbar .diagram-toggle {
		border-color: var(--line);
		background: var(--raised);
	}

	.tools {
		flex: none;
		display: flex;
		align-items: center;
		gap: 4px;
		margin-left: auto;
	}

	.tool {
		display: inline-flex;
		align-items: center;
		gap: 6px;
		height: 32px;
		padding: 0 10px;
		border: 1px solid transparent;
		border-radius: var(--radius-control);
		background: none;
		color: var(--ink);
		font-size: var(--fs-body);
		text-decoration: none;
		white-space: nowrap;
	}

	.tool[aria-expanded='true'] {
		border-color: var(--accent);
	}

	.tool[aria-pressed='true'] {
		border-color: var(--line);
		background: var(--accent-soft);
		color: var(--text-accent);
	}

	kbd {
		font: inherit;
		font-size: var(--fs-label);
		color: var(--text-secondary);
		padding: 0 4px;
		border: 1px solid var(--line);
		border-radius: var(--radius-control);
	}

	.app-list {
		right: 0;
		min-width: 200px;
		padding: 4px;
		display: grid;
	}

	.app-list [role='menuitem'] {
		display: block;
		padding: 7px 10px;
		border: 0;
		border-radius: var(--radius-control);
		background: none;
		color: var(--ink);
		font: inherit;
		font-size: var(--fs-body);
		text-align: left;
		text-decoration: none;
	}

	.app-list [role='menuitem']:hover,
	.app-list [role='menuitem']:focus-visible {
		background: var(--surface-hover);
	}

	.app-list [role='menuitem']:focus-visible {
		outline-offset: -2px;
	}

	.app-list hr {
		width: 100%;
		margin: 4px 0;
		border: 0;
		border-top: 1px solid var(--line);
	}

	.narrow-only {
		display: none !important;
	}

	.tight .roomy {
		display: none;
	}

	.tight .tight-too {
		display: block !important;
	}

	.panels-short {
		display: none;
	}

	@media (max-width: 760px) {
		header {
			gap: 8px;
			padding: 0 8px 0 12px;
		}

		.case-menu {
			flex: 1 1 auto;
			margin-left: 0;
		}

		.case-button .case-detail {
			display: none;
		}

		/* The menu button starts well right of the screen edge; the list spans
		   the screen instead, inside the page gutters. */
		.case-list {
			position: fixed;
			top: calc(var(--header-height) + 6px);
			left: 16px;
			right: 16px;
			width: auto;
			max-width: none;
		}

		.wide-only {
			display: none;
		}

		.narrow-only {
			display: block !important;
		}
	}

	@media (max-width: 480px) {
		header {
			gap: 4px;
			padding: 0 4px;
		}
		.brand {
			width: 40px;
			justify-content: center;
		}
		.wordmark {
			position: absolute;
			width: 1px;
			height: 1px;
			overflow: hidden;
			clip-path: inset(50%);
		}
		.case-button,
		.tool {
			gap: 4px;
			padding-inline: 6px;
		}
		.case-button .edited::before,
		.panels-label,
		.app-menu .tool .chevron {
			display: none;
		}
		.panels-short {
			display: inline;
		}
	}

	@media (hover: none), (pointer: coarse) {
		.case-activate,
		.action,
		.app-list [role='menuitem'] {
			min-height: 44px;
		}

		.case-remove {
			width: 44px;
		}

		/* Taller rows: the name sits in the middle, level with the remove button. */
		.case-activate {
			align-items: center;
		}

		.case-button,
		.tool {
			height: 40px;
		}
	}
</style>
