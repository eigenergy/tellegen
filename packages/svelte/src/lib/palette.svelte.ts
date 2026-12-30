/** The viewer's choice of sequential map ramp, shared by every map, diagram
 * and legend in the page. The provider sets it from the saved preferences;
 * the colour functions in `colors.ts` read it, so a `$derived` that paints
 * with them follows a change. Deck layers must also name `sequential.id` in
 * their `updateTriggers`, because deck calls the colour accessors outside any
 * reactive scope. */
export type SequentialPaletteId = 'verdigris' | 'magma' | 'viridis' | 'cividis' | 'graphite';

export const SEQUENTIAL_PALETTE_IDS: readonly SequentialPaletteId[] = [
	'verdigris',
	'magma',
	'viridis',
	'cividis',
	'graphite'
];

export const DEFAULT_SEQUENTIAL_PALETTE: SequentialPaletteId = 'verdigris';

export const sequential = $state<{ id: SequentialPaletteId }>({
	id: DEFAULT_SEQUENTIAL_PALETTE
});

export function isSequentialPaletteId(value: unknown): value is SequentialPaletteId {
	return SEQUENTIAL_PALETTE_IDS.includes(value as SequentialPaletteId);
}
