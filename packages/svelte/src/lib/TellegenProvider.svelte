<script lang="ts">
	import { onDestroy, onMount, untrack, type Snippet } from 'svelte';
	import { MediaQuery } from 'svelte/reactivity';
	import {
		resolveCartoApiKey,
		resolveTellegenUiConfig,
		resolveTheme,
		setAppState,
		setController,
		setUiConfig,
		type TellegenUiConfig,
		type TellegenUiOptions
	} from './context.svelte.js';
	import { createController } from './controller.svelte.js';
	import { powerFlowCase } from './calculation-actions.js';
	import { createAppState, type MulticonductorCase } from './state.svelte.js';
	import { PanelLayout, setPanelLayout } from './panels.svelte.js';
	import { LearnMoreState, setLearnMore } from './learn/state.svelte.js';
	import { CommandRegistry, fitTarget, setCommandRegistry } from './commands.svelte.js';
	import { hostRootTheme } from './root-theme.svelte.js';
	import { demandGradientFor, sequentialGradient } from './colors.js';
	import { sequential } from './palette.svelte.js';

	interface Props extends TellegenUiOptions {
		children?: Snippet;
	}

	let {
		onFileImport,
		onAction,
		apiBase,
		acOpfWasmUrl,
		waterWasmUrl,
		waterExamples,
		loadDefaultCases,
		docsHref,
		orgHref,
		orgLabel,
		showFooter,
		menuLinks,
		distributionResultsPanel,
		dynamicsExample,
		theme,
		cartoApiKey,
		externalMaps = true,
		emptyMapTiles = false,
		caseFiles = true,
		children
	}: Props = $props();

	// A root theme in the document belongs to the host; follow it, including
	// when the host switches it later. Otherwise, with no host or viewer
	// choice, follow the operating system (styles.css covers first paint for
	// the same case).
	const systemDark = new MediaQuery('(prefers-color-scheme: dark)', false);
	// Asked in script, not CSS: an engine that doesn't know the feature reports
	// no match here and keeps glass, where a `not (...)` media query would drop
	// the whole block and leave the setting doing nothing.
	const lessTransparency = new MediaQuery('(prefers-reduced-transparency: reduce)', false);
	// The server cannot see the root attribute, the viewer's saved choice or the
	// operating system, so until mount the element carries no data-theme unless
	// the host passed one. styles.css paints the root's or the system's dark
	// tokens meanwhile, and the server and first client render match.
	let mounted = $state(false);

	// Read once, at mount: `apiBase`, `acOpfWasmUrl` and `loadDefaultCases`
	// configure the controller this provider owns, and the links and footer are
	// fixed copy. `theme` and `cartoApiKey` stay live, so a host can switch them
	// and the root attribute and the default shell's map follow.
	let element = $state<HTMLDivElement | null>(null);
	const config: TellegenUiConfig = {
		get element() {
			return element;
		},
		...untrack(() =>
			resolveTellegenUiConfig({
				onFileImport,
				onAction,
				apiBase,
				acOpfWasmUrl,
				waterWasmUrl,
				waterExamples,
				loadDefaultCases,
				docsHref,
				orgHref,
				orgLabel,
				showFooter,
				menuLinks,
				distributionResultsPanel,
				dynamicsExample
			})
		),
		get theme() {
			if (app.preferences.theme) return app.preferences.theme;
			if (theme !== undefined) return resolveTheme(theme);
			const root = hostRootTheme.current;
			if (root) return root;
			return systemDark.current ? 'dark' : 'light';
		},
		get cartoApiKey() {
			return resolveCartoApiKey(cartoApiKey);
		},
		get caseFiles() {
			return caseFiles;
		},
		get externalMaps() {
			return externalMaps;
		},
		get emptyMapTiles() {
			return emptyMapTiles;
		}
	};
	const app = createAppState();
	const themeAttribute = $derived(
		theme !== undefined || app.preferences.theme || mounted ? config.theme : undefined
	);
	// The chosen map ramp is page-wide: every map, diagram and legend paints with it.
	$effect.pre(() => {
		sequential.id = app.preferences.palette;
	});
	// Before mount the theme is unknown, so styles.css's default ramps paint.
	const rampGradient = $derived(
		themeAttribute ? sequentialGradient(themeAttribute, app.preferences.palette) : undefined
	);
	const demandRampGradient = $derived(
		themeAttribute ? demandGradientFor(themeAttribute, app.preferences.palette) : undefined
	);
	onMount(() => {
		mounted = true;
		let storage: Storage | undefined;
		try {
			storage = globalThis.localStorage;
		} catch {
			// Browsers may deny access to the storage object itself.
		}
		app.mapPrivacy.initialize(
			storage,
			() => config.externalMaps === true,
			() => config.emptyMapTiles === true
		);
		const previousRevision = app.preferences.revision;
		app.preferences.initialize(storage);
		// Host initialization may already have changed preferences. Only a restored
		// record advances this revision and should replace the host's display mode.
		if (app.preferences.revision > previousRevision) app.displayMode = app.preferences.coloring;
		return app.mapPrivacy.listen(window);
	});
	const ctrl = createController(app, {
		apiBase: config.apiBase,
		acOpfWasmUrl: config.acOpfWasmUrl ?? undefined,
		waterWasmUrl: config.waterWasmUrl ?? undefined,
		waterExamples: config.waterExamples,
		loadDefaultCases: config.loadDefaultCases
	});
	// A host that opens its own cases never calls load(), so the shell must not
	// sit in its loading state waiting for a fetch that will not come.
	if (!config.loadDefaultCases) ctrl.casesLoaded = true;

	const layout = setPanelLayout(new PanelLayout());
	const commands = setCommandRegistry(new CommandRegistry());
	setLearnMore(new LearnMoreState());
	// A transmission case gets one command per calculation (AppHeader); a distribution
	// case has one calculation, its power flow.
	let starting = $state.raw<MulticonductorCase | null>(null);
	commands.registerSource(() => {
		const c = powerFlowCase(app);
		if (!c) return [];
		if (c.solving) {
			const abort = c.solveAbort;
			if (!abort) return [];
			return [
				{
					id: 'run-calculation',
					title: 'Cancel power flow',
					keywords: ['stop', 'solve'],
					run: () => {
						if (powerFlowCase(app) !== c || c.solveAbort !== abort || abort.signal.aborted) return;
						config.onAction?.('stop');
						ctrl.cancelSettings(c);
					}
				}
			];
		}
		if (starting === c || c.settings.request) return [];
		return [
			{
				id: 'run-calculation',
				title: c.mcSolveLabel,
				keywords: ['solve', 'power flow', 'calculation', 'compute'],
				run: async () => {
					if (powerFlowCase(app) !== c || c.solving || starting === c || c.settings.request) return;
					starting = c;
					try {
						config.onAction?.('analysis');
						await ctrl.runSettings(c);
					} catch (error) {
						if (!(error instanceof DOMException && error.name === 'AbortError'))
							app.reportError(error, { title: 'Power flow failed', stage: 'Solve' });
					} finally {
						if (starting === c) starting = null;
					}
				}
			}
		];
	});
	commands.registerSource(() => {
		const target = fitTarget(app);
		if (!target) return [];
		return [
			{
				id: 'fit-view',
				title: 'Fit network to view',
				keywords: ['zoom', 'frame', 'center'],
				run: () => {
					if (fitTarget(app) === target) void app.requestFrame(target);
				}
			}
		];
	});
	commands.register({
		id: 'theme',
		title: () => (config.theme === 'dark' ? 'Use light theme' : 'Use dark theme'),
		keywords: ['dark', 'light', 'appearance', 'color'],
		run: () => app.preferences.update({ theme: config.theme === 'dark' ? 'light' : 'dark' })
	});
	commands.register({
		id: 'zen',
		title: () => (app.zen ? 'Show panels' : 'Hide panels'),
		keywords: ['hide', 'show', 'panels', 'focus', 'present'],
		run: () => (app.zen = !app.zen)
	});
	commands.register({
		id: 'reset-layout',
		title: 'Reset panel layout',
		keywords: ['panels', 'dock', 'float', 'default'],
		run: () => layout.reset()
	});
	setUiConfig(config);
	setAppState(app);
	setController(ctrl);
	// The controller's Studies and multiconductor sessions live in the engine
	// worker; release them with the provider.
	onDestroy(() => ctrl.dispose());
</script>

<svelte:window onstorage={app.mapPrivacy.onStorage} />

<div
	class="tellegen"
	data-theme={themeAttribute}
	data-glass={app.preferences.glass && !lessTransparency.current ? '' : undefined}
	data-motion={app.preferences.motion ? '' : undefined}
	style:--tellegen-ramp={rampGradient}
	style:--tellegen-demand-ramp={demandRampGradient}
	bind:this={element}
>
	{@render children?.()}
</div>
