import { getContext, onMount, setContext, untrack } from 'svelte';
import { CaseFileActions } from './case-file.svelte.js';
import { normalizeCartoApiKey } from './basemap.js';
import type { AppState } from './state.svelte.js';
import type { Controller } from './controller.svelte.js';
import type { WaterExample } from './controller/water-actions.svelte.js';

const APP = Symbol('tellegen.app');
const CTRL = Symbol('tellegen.controller');
const CONFIG = Symbol('tellegen.config');

export interface TellegenUiConfig {
	/** Optional callbacks for user actions. No file or case data is passed. */
	onFileImport?: () => ((step: 'open' | 'error' | 'result') => void) | undefined;
	onAction?: (action: 'stop' | 'retry' | 'export' | 'analysis') => void;
	/** Backend base path; `null` for a host with no backend at all. */
	apiBase: string | null;
	/** URL of the separately built, development-only AC OPF WASI asset. */
	acOpfWasmUrl: string | null;
	/** The experimental water engine asset; null when this host has none. */
	waterWasmUrl?: string | null;
	/** Water networks the host bundles, offered in the case menu. */
	waterExamples?: readonly WaterExample[];
	loadDefaultCases: boolean;
	docsHref: string;
	orgHref: string;
	orgLabel: string;
	showFooter: boolean;
	menuLinks?: readonly { label: string; href: string }[];
	/** Optional host panel for distribution results; otherwise shown in Network. */
	distributionResultsPanel?: string | null;
	/** Show the bundled dynamics example in the command menu. */
	dynamicsExample?: boolean;
	/** The provider's element; styles and measurements stay inside this host. */
	element?: HTMLElement | null;
	/** `'dark'` sets `data-theme="dark"` on the provider element while the
	 * provider is mounted, which switches the `styles.css` tokens. The
	 * provider keeps it in step with its prop. */
	theme: 'light' | 'dark';
	/** CARTO basemap key for the default shell's map, trimmed; empty for
	 * none. See `TellegenMap`'s `cartoApiKey`. The provider keeps it in step
	 * with its prop. */
	cartoApiKey: string;
	/** Set false to disable all external maps, including public examples. */
	externalMaps?: boolean;
	/** Show map tiles before any case opens, for a host whose empty map is in use, such as
	 * a world map to choose a region on. Off by default: the empty map is plain until a case
	 * or study opens. `externalMaps={false}` and the visitor's **Map tiles** choice still
	 * turn tiles off. */
	emptyMapTiles?: boolean;
	/** Show the built-in case file pickers, file actions and drop targets.
	 * Controller methods and agent permissions are independent. Defaults to true. */
	caseFiles?: boolean;
}

export type TellegenUiOptions = Partial<TellegenUiConfig>;

export const DEFAULT_TELLEGEN_UI_CONFIG: TellegenUiConfig = {
	apiBase: null,
	acOpfWasmUrl: null,
	waterWasmUrl: null,
	waterExamples: [],
	loadDefaultCases: false,
	docsHref: 'https://eigenergy.github.io/tellegen/',
	orgHref: '',
	orgLabel: '',
	showFooter: false,
	menuLinks: [],
	distributionResultsPanel: null,
	dynamicsExample: false,
	theme: 'light',
	cartoApiKey: '',
	externalMaps: true,
	emptyMapTiles: false,
	caseFiles: true
};

/** Optional host observers must never interrupt an action or an import. */
export function guardObserver<A extends unknown[], R>(callback?: (...args: A) => R) {
	if (!callback) return;
	return (...args: A) => {
		try {
			const value = callback(...args);
			if (value instanceof Promise) void value.catch(() => {});
			return value;
		} catch {
			return undefined;
		}
	};
}

export function resolveTellegenUiConfig(options: TellegenUiOptions = {}): TellegenUiConfig {
	return {
		onAction: guardObserver(options.onAction),
		onFileImport: options.onFileImport,
		apiBase: options.apiBase === undefined ? DEFAULT_TELLEGEN_UI_CONFIG.apiBase : options.apiBase,
		loadDefaultCases: options.loadDefaultCases ?? DEFAULT_TELLEGEN_UI_CONFIG.loadDefaultCases,
		acOpfWasmUrl: options.acOpfWasmUrl ?? DEFAULT_TELLEGEN_UI_CONFIG.acOpfWasmUrl,
		waterWasmUrl: options.waterWasmUrl ?? DEFAULT_TELLEGEN_UI_CONFIG.waterWasmUrl,
		waterExamples: options.waterExamples ?? DEFAULT_TELLEGEN_UI_CONFIG.waterExamples,
		docsHref: options.docsHref ?? DEFAULT_TELLEGEN_UI_CONFIG.docsHref,
		orgHref: options.orgHref ?? DEFAULT_TELLEGEN_UI_CONFIG.orgHref,
		orgLabel: options.orgLabel ?? DEFAULT_TELLEGEN_UI_CONFIG.orgLabel,
		showFooter: options.showFooter ?? DEFAULT_TELLEGEN_UI_CONFIG.showFooter,
		menuLinks: options.menuLinks ?? [],
		distributionResultsPanel: options.distributionResultsPanel ?? null,
		dynamicsExample: options.dynamicsExample ?? false,
		theme: resolveTheme(options.theme),
		cartoApiKey: resolveCartoApiKey(options.cartoApiKey),
		externalMaps: options.externalMaps ?? true,
		emptyMapTiles: options.emptyMapTiles ?? false,
		caseFiles: options.caseFiles ?? true
	};
}

export const resolveTheme = (theme: TellegenUiOptions['theme']): TellegenUiConfig['theme'] =>
	theme ?? DEFAULT_TELLEGEN_UI_CONFIG.theme;

export const resolveCartoApiKey = (key: TellegenUiOptions['cartoApiKey']): string =>
	normalizeCartoApiKey(key) ?? DEFAULT_TELLEGEN_UI_CONFIG.cartoApiKey;

export const setAppState = (a: AppState): AppState => setContext(APP, a);
interface ControllerContext {
	controller: Controller;
	views: { maps: number; results: number };
	files?: CaseFileActions;
}

export const setController = (controller: Controller): Controller => {
	const views = $state({ maps: 0, results: 0 });
	setContext<ControllerContext>(CTRL, { controller, views });

	// The map and results can mount independently. Read once per solve, even when both are open.
	const visible = $derived(views.maps > 0 || views.results > 0);
	$effect(() => {
		const c = visible ? controller.app.activeMulti : null;
		void c?.result?.solve_count;
		void c?.mcFullResult;
		return untrack(() => controller.followOverview(c));
	});
	return controller;
};

export function useDistributionView(kind: 'maps' | 'results') {
	const { views } = controllerContext();
	onMount(() => {
		views[kind]++;
		return () => {
			views[kind]--;
		};
	});
	return views;
}

export const setUiConfig = (config: TellegenUiConfig): TellegenUiConfig =>
	setContext(CONFIG, config);

export const getAppState = (): AppState => {
	const app = getContext<AppState | undefined>(APP);
	if (!app) throw new Error('getAppState() called outside a tellegen provider');
	return app;
};
export const getMapPrivacy = () => getAppState().mapPrivacy;

const controllerContext = (): ControllerContext => {
	const context = getContext<ControllerContext | undefined>(CTRL);
	if (!context) throw new Error('getController() called outside a tellegen provider');
	return context;
};

export const getController = (): Controller => controllerContext().controller;

/** The same case actions serve both layouts, including in a custom shell. */
export const getCaseFileActions = (): CaseFileActions => {
	const context = controllerContext();
	return (context.files ??= new CaseFileActions(
		context.controller,
		getContext<TellegenUiConfig | undefined>(CONFIG) ?? DEFAULT_TELLEGEN_UI_CONFIG
	));
};

/** Reusable controls may also be rendered outside a provider. */
export const getActionHandler = () => getContext<TellegenUiConfig | undefined>(CONFIG)?.onAction;

export const getUiConfig = (): TellegenUiConfig => {
	const config = getContext<TellegenUiConfig | undefined>(CONFIG);
	if (!config) throw new Error('getUiConfig() called outside a tellegen provider');
	return config;
};
