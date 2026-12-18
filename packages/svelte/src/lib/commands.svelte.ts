import { getContext, setContext } from 'svelte';
import type { PanelLayout, PanelRegistration } from './panels.svelte.js';
import type { AppState } from './state.svelte.js';

/** One entry in the command palette. `title` may be a function so a command
 * can describe its next effect ("Hide panels" / "Show panels"). */
export interface Command {
	id: string;
	title: string | (() => string);
	/** Secondary line shown under the title; a function when it depends on state. */
	hint?: string | (() => string);
	/** Extra terms the query matches against, in addition to the title. */
	keywords?: string[];
	/** Section the palette lists the command under; defaults to "Actions". */
	group?: CommandGroup;
	/** A single key that runs the command from anywhere on the page, such as
	 * `D`, shown beside it in the palette. Ignored while a text field has focus,
	 * a modifier is held, or the palette is open. */
	shortcut?: string;
	/** Also list the command in the header's menus: `'file'` in the File menu,
	 * `'help'` or `true` in the Help menu. A phone's single Menu lists them all. */
	menu?: boolean | 'file' | 'help';
	run: () => void;
}

export type CommandGroup = 'Actions' | 'Cases' | 'Panels';
const GROUP_ORDER: CommandGroup[] = ['Actions', 'Cases', 'Panels'];
export const commandGroup = (command: Command): CommandGroup => command.group ?? 'Actions';

const KEY = Symbol('tellegen.commands');

/** Whether typing into `target` should keep its keys: text fields, selects
 * and anything content-editable. */
function editable(target: EventTarget | null): boolean {
	if (typeof HTMLElement === 'undefined' || !(target instanceof HTMLElement)) return false;
	if (target.isContentEditable) return true;
	if (target instanceof HTMLTextAreaElement || target instanceof HTMLSelectElement) return true;
	if (!(target instanceof HTMLInputElement)) return false;
	return !['button', 'checkbox', 'radio', 'range', 'reset', 'submit', 'color', 'file'].includes(
		target.type
	);
}

export const commandTitle = (command: Command): string =>
	typeof command.title === 'function' ? command.title() : command.title;
export const commandHint = (command: Command): string | undefined =>
	typeof command.hint === 'function' ? command.hint() : command.hint;

/** Fit the foreground drawing or map. A saved study can cover a different live case. */
export function fitTarget(app: AppState): string | null {
	const saved = app.studyView;
	if (saved) return saved.network.buses.length ? saved.caseId : null;
	const water = app.activeWater;
	if (water) return water.diagram || water.placed ? water.id : null;
	const multi = app.activeMulti;
	if (multi) return (multi.schematic && multi.graph) || multi.placed ? multi.id : null;
	const hosted = app.active;
	if (hosted) return hosted.network?.buses.length ? hosted.id : null;
	const local = app.activeLocal;
	if (!local) return null;
	if (local.schematic || local.network?.coordinate_space === 'diagram')
		return local.network?.buses.length ? local.id : null;
	return local.view?.buses.length || local.substations?.points.length ? local.id : null;
}

/** A panel hidden by presentation mode should come to the front on Open. */
export function togglePanel(app: AppState, layout: PanelLayout, panel: PanelRegistration) {
	if (app.zen) {
		app.zen = false;
		layout.show(panel.id);
	} else layout.toggle(panel);
}

/** Commands register from any component under the provider; the palette
 * lists whatever is registered when it opens. */
export class CommandRegistry {
	commands = $state.raw<Command[]>([]);
	open = $state(false);
	query = $state('');

	/** Command lists computed on demand, such as one command per open case.
	 * The palette reads them inside its own `$derived`, so they track live
	 * state without any component syncing them through an effect. */
	sources = $state.raw<(() => Command[])[]>([]);

	register(command: Command) {
		this.commands = [...this.commands.filter((c) => c.id !== command.id), command];
		return () => {
			// Compare by identity: a stale unregister must not remove a replacement.
			this.commands = this.commands.filter((c) => c !== command);
		};
	}
	/** Register a function that lists commands; returns its unregister function. */
	registerSource(source: () => Command[]) {
		this.sources = [...this.sources, source];
		return () => {
			this.sources = this.sources.filter((s) => s !== source);
		};
	}
	/** Static commands followed by every source's current commands. */
	all(): Command[] {
		return [...this.commands, ...this.sources.flatMap((source) => source())];
	}
	/** Every query token must start a word of the title or a keyword, so "two"
	 * finds "Case Two" but not "network". Results
	 * keep registration order within each group, and groups keep a fixed order. */
	matches(): Command[] {
		const tokens = this.query
			.toLowerCase()
			.split(/[^\p{L}\p{N}]+/u)
			.filter(Boolean);
		const found =
			tokens.length === 0
				? this.all()
				: this.all().filter((command) => {
						const words = [commandTitle(command), ...(command.keywords ?? [])]
							.join(' ')
							.toLowerCase()
							.split(/[^\p{L}\p{N}]+/u);
						return tokens.every((token) => words.some((word) => word.startsWith(token)));
					});
		return GROUP_ORDER.flatMap((group) => found.filter((c) => commandGroup(c) === group));
	}
	show() {
		this.query = '';
		this.open = true;
	}
	hide() {
		this.open = false;
		this.query = '';
	}
	toggle() {
		if (this.open) this.hide();
		else this.show();
	}
	/** The command bound to `event`'s key, when the event is a plain key
	 * press outside a text field and the palette is closed. */
	forKey(event: KeyboardEvent): Command | undefined {
		if (this.open || event.defaultPrevented || event.repeat) return undefined;
		if (event.metaKey || event.ctrlKey || event.altKey) return undefined;
		if (editable(event.target)) return undefined;
		const key = event.key.toLowerCase();
		return this.all().find((command) => command.shortcut?.toLowerCase() === key);
	}
	run(command: Command) {
		this.hide();
		command.run();
	}
}

export const setCommandRegistry = (registry: CommandRegistry): CommandRegistry =>
	setContext(KEY, registry);
export const getCommandRegistry = (): CommandRegistry => {
	const registry = getContext<CommandRegistry | undefined>(KEY);
	if (!registry) throw new Error('The command palette requires a TellegenProvider');
	return registry;
};
