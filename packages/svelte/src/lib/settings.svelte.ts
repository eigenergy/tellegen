import { settingsCatalog, type ResolvedSettings } from '@tellegen/engine';
import { readModuleText } from './module-text.js';
import {
	DEFAULT_SEQUENTIAL_PALETTE,
	isSequentialPaletteId,
	type SequentialPaletteId
} from './palette.svelte.js';

export interface CaseEdits {
	deltas: Record<number, number>;
	ratings: Record<number, number>;
}

/** Selected next-run settings and accepted-result provenance have separate lives. */
export class CaseSettings {
	revision = $state(0);
	calculation = $state<string | null>(null);
	baselines = $state<Record<string, Record<string, unknown>>>({});
	options = $state<Record<string, Record<string, unknown>>>({});
	/** Rust-normalized selections, including defaults inside nested options. */
	resolved = $state<Record<string, ResolvedSettings>>({});
	accepted = $state.raw<ResolvedSettings | null>(null);
	/** The latest choice owns this case's controls while loading and validating. */
	request = $state.raw<{ calculation: string; current: () => boolean } | null>(null);
	/** Automatic edits use the accepted model, even when another calculation is staged. */
	explicitRun = $state.raw<ResolvedSettings | null>(null);
	stoppedEdit?: CaseEdits;
	/** A failed candidate can be diagnosed without replacing the accepted point. */
	failedAttempt = $state.raw<{
		sequence: number;
		settings: ResolvedSettings;
		edit?: CaseEdits;
	} | null>(null);
}

export class UserPreferences {
	theme = $state<'light' | 'dark' | null>(null);
	busSizing = $state<'power' | 'uniform'>('power');
	coloring = $state<'price' | 'angle' | 'voltage' | 'demand'>('price');
	/** Hide panels: only the map shows; it survives a reload so a presenter keeps the view. */
	zen = $state(false);
	/** Experimental features: dynamics (RMS) simulation, which is still
	 * being validated. Off by default. */
	experimental = $state(false);
	/** The sequential ramp for prices, |V|, demand and water velocity. */
	palette = $state<SequentialPaletteId>(DEFAULT_SEQUENTIAL_PALETTE);
	/** Frosted, translucent popups over the map. Off paints them opaque. */
	glass = $state(true);
	/** Explanatory motion: power flowing along lines, values settling after a
	 * solve. The operating system's reduced-motion setting turns it off too. */
	motion = $state(true);
	error = $state<string | null>(null);
	revision = $state(0);
	#storage: Storage | undefined;
	#listeners = new Set<() => void>();
	/** Call `listener` after every change. Returns the unsubscribe function. */
	subscribe(listener: () => void): () => void {
		this.#listeners.add(listener);
		return () => this.#listeners.delete(listener);
	}
	initialize(storage?: Storage) {
		this.#storage = storage;
		try {
			const text = storage?.getItem('tellegen.preferences.v1');
			if (text) {
				const saved = JSON.parse(text);
				if (saved.version !== 1) throw new Error('Unsupported preferences version');
				this.update(saved.values, false);
			}
		} catch {
			this.error = 'Display settings reset';
		}
	}
	inspect() {
		return {
			theme: this.theme,
			busSizing: this.busSizing,
			coloring: this.coloring,
			zen: this.zen,
			experimental: this.experimental,
			palette: this.palette,
			glass: this.glass,
			motion: this.motion
		};
	}
	update(patch: Record<string, unknown>, save = true) {
		for (const [key, value] of Object.entries(patch)) {
			const valid =
				key === 'theme'
					? value === null || value === 'light' || value === 'dark'
					: key === 'busSizing'
						? value === 'power' || value === 'uniform'
						: key === 'coloring'
							? ['price', 'angle', 'voltage', 'demand'].includes(value as string)
							: key === 'palette'
								? isSequentialPaletteId(value)
								: key === 'zen' || key === 'experimental' || key === 'glass' || key === 'motion'
									? typeof value === 'boolean'
									: false;
			if (!valid) throw new Error(`Invalid display preference: ${key}`);
		}
		if ('theme' in patch) this.theme = patch.theme as typeof this.theme;
		if ('busSizing' in patch) this.busSizing = patch.busSizing as typeof this.busSizing;
		if ('coloring' in patch) this.coloring = patch.coloring as typeof this.coloring;
		if ('zen' in patch) this.zen = patch.zen as boolean;
		if ('experimental' in patch) this.experimental = patch.experimental as boolean;
		if ('palette' in patch) this.palette = patch.palette as SequentialPaletteId;
		if ('glass' in patch) this.glass = patch.glass as boolean;
		if ('motion' in patch) this.motion = patch.motion as boolean;
		this.revision++;
		for (const listener of this.#listeners) listener();
		if (!save || !this.#storage) return;
		try {
			this.#storage.setItem(
				'tellegen.preferences.v1',
				JSON.stringify({ version: 1, values: this.inspect() })
			);
			this.error = null;
		} catch {
			this.error = 'Display settings not saved';
		}
	}
	reset() {
		this.update({
			theme: null,
			busSizing: 'power',
			coloring: 'price',
			zen: false,
			experimental: false,
			palette: DEFAULT_SEQUENTIAL_PALETTE,
			glass: true,
			motion: true
		});
	}
}

/** The PowerIO module extension in which a saved Study records its settings. */
export { RECORDED_SETTINGS_EXTENSION } from './module-text.js';

/** Calculation settings a saved module records, read for this engine. */
export interface RecordedCalculationSettings {
	calculation: string;
	/** Recorded options this engine knows; the record keeps only non-defaults. */
	overrides: Record<string, unknown>;
	/** This engine's defaults with the recorded overrides applied. */
	effective: Record<string, unknown>;
	/** Recorded option keys this engine does not know. They are dropped. */
	ignored: string[];
}

function isRecord(value: unknown): value is Record<string, unknown> {
	return !!value && typeof value === 'object' && !Array.isArray(value);
}

/** Read provenance only after the containing PowerIO input has been validated.
 * A record from another engine version still opens: options this engine does not
 * know are dropped and listed in `ignored`, as the Rust Study does. */
export function recordedCalculationSettings(input?: string): RecordedCalculationSettings | null {
	// Text that does not parse reads as no record: input validation remains
	// the engine's responsibility. The read is shared with the other reads of
	// the same text, so it is a copy that callers may keep.
	const recorded = readModuleText(input).recordedSettings;
	const value: unknown = recorded === undefined ? undefined : structuredClone(recorded);
	if (
		!isRecord(value) ||
		value.version !== 1 ||
		typeof value.calculation !== 'string' ||
		(value.overrides !== undefined && !isRecord(value.overrides))
	)
		return null;
	const calculation = value.calculation;
	const descriptor = settingsCatalog.calculations.find((c) => c.calculation === calculation);
	const defaults: Record<string, unknown> =
		descriptor && 'defaults' in descriptor ? { ...descriptor.defaults } : {};
	const overrides: Record<string, unknown> = {};
	const ignored: string[] = [];
	for (const [key, option] of Object.entries(value.overrides ?? {})) {
		if (Object.hasOwn(defaults, key)) overrides[key] = option;
		else ignored.push(key);
	}
	return {
		calculation,
		overrides,
		effective: { ...defaults, ...overrides },
		ignored
	};
}
