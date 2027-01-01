/** The map's colour keys as data, so a host can draw a legend that matches
 * `TellegenMap`: the line loading steps and the active bus colour scale. */

import {
	demandSteps,
	demandStepColor,
	LOADING_AMBER,
	LOADING_AT_LIMIT,
	LOADING_ATTENTION,
	LOADING_BASE,
	LOADING_RED,
	scalarDomain,
	scalarGradient,
	scalarStops,
	type ColorStop,
	type RGBA,
	type RampTheme
} from './colors.js';
import { limitWords } from './diagram/verdict.js';
import type { DisplayOption } from './display.js';
import { displayFmt, extent } from './format.js';
import type { DisplayMode } from './state.svelte.js';

/** One step of the line loading key. */
export interface LineLoadingStep {
	key: 'normal' | 'near-limit' | 'at-limit';
	label: string;
	color: RGBA;
	/** Loading, as a fraction of the rating, from which a line takes this colour. */
	from: number;
}

/** Both at-rating lines and overloads use the same red stroke in every calculation. */
export function lineLoadingKey(formulation?: string | null): LineLoadingStep[] {
	return [
		{
			key: 'normal',
			label: `Below ${Math.round(LOADING_ATTENTION * 100)}%`,
			color: LOADING_BASE,
			from: 0
		},
		{ key: 'near-limit', label: 'Near limit', color: LOADING_AMBER, from: LOADING_ATTENTION },
		{
			key: 'at-limit',
			label: limitWords(formulation).key,
			color: LOADING_RED,
			from: LOADING_AT_LIMIT
		}
	];
}

/** One end of a bus colour scale. `clamped` is true when some buses lie
 * beyond it and take the end colour, so a legend writes ≤ or ≥. */
export interface ScaleEnd {
	value: number;
	clamped: boolean;
}

/** The domain the map colours buses over for `values` in `mode`, with its
 * clamped ends, or `null` without a finite value. `uniform` is the value when
 * every input is finite and its displayed value agrees. */
export function displayRange(
	mode: DisplayMode,
	values: readonly number[]
): { lo: ScaleEnd; hi: ScaleEnd; uniform: number | null } | null {
	const finite = values.filter(Number.isFinite);
	if (finite.length === 0) return null;
	const domain = scalarDomain(mode, finite);
	const { min, max } = extent(finite);
	// A deliberately padded colour scale is independent of the measured
	// range. Even a sub-cent spread can straddle a display rounding boundary.
	const tolerance = mode === 'demand' ? 1 : 1e-5;
	const same =
		finite.length === values.length &&
		(mode === 'price' || max - min < tolerance) &&
		displayFmt(mode, min) === displayFmt(mode, max);
	const clamped = (a: number, b: number) =>
		mode === 'price'
			? a < b && displayFmt(mode, a) !== displayFmt(mode, b)
			: a < b - tolerance / 20;
	return {
		lo: { value: domain.lo, clamped: clamped(min, domain.lo) },
		hi: { value: domain.hi, clamped: clamped(domain.hi, max) },
		uniform: same ? finite[0] : null
	};
}

/** The nonpositive swatch followed by positive demand in MW. Each edge is
 * the lower bound of the next swatch, so a boundary takes the darker step
 * in the light theme. */
export function demandKey(values: readonly number[], theme: RampTheme) {
	const edges = demandSteps(values);
	const colors = [0, edges.length ? edges[0] / 2 : 1, ...edges].map((v) =>
		demandStepColor(v, edges, theme)
	);
	return { edges, colors };
}

/** The bus colour scale the map draws for one display variable. */
export interface BusColorScale extends NonNullable<ReturnType<typeof displayRange>> {
	mode: DisplayMode;
	label: string;
	unit: string;
	/** Demand uses swatches. Its edges are exact breakpoints in MW. */
	demand?: ReturnType<typeof demandKey>;
	/** Stops along the bar, low end first. A shared offset marks a hard edge. */
	stops: ColorStop[];
	/** The same ramp as a CSS `linear-gradient`. */
	gradient: string;
}

/** The scale behind the bus colours for a display variable and its values,
 * such as the controller's `activeDisplay`, in the map's theme. `null` when
 * no value is finite. */
export function busColorScale(
	display: Pick<DisplayOption, 'mode' | 'label' | 'unit'> & {
		values: readonly { value: number }[];
	},
	theme: RampTheme = 'light'
): BusColorScale | null {
	const range = displayRange(
		display.mode,
		display.values.map((entry) => entry.value)
	);
	if (!range) return null;
	const demand =
		display.mode === 'demand'
			? demandKey(
					display.values.map((v) => v.value),
					theme
				)
			: undefined;
	const stops = demand
		? demand.colors.flatMap((color, i, all) => [
				{ offset: i / all.length, color },
				{ offset: (i + 1) / all.length, color }
			])
		: scalarStops(display.mode, theme);
	const gradient = demand
		? 'linear-gradient(90deg, ' +
			stops
				.map(
					({ offset, color: [r, g, b, a = 255] }) =>
						// Keep the alpha: the no-demand step is a faint, translucent grey.
						'rgb(' +
						r +
						' ' +
						g +
						' ' +
						b +
						(a < 255 ? ' / ' + +(a / 255).toFixed(3) : '') +
						') ' +
						offset * 100 +
						'%'
				)
				.join(', ') +
			')'
		: scalarGradient(display.mode, theme);
	return {
		...range,
		mode: display.mode,
		label: display.label,
		unit: display.unit,
		...(demand ? { demand } : {}),
		stops,
		gradient
	};
}
