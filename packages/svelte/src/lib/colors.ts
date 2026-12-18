import { extent, SMALL_FLOOR } from './format.js';
import type { BusSizing, DisplayMode } from './state.svelte.js';

export type RGBA = [number, number, number, number];

export interface SensitivityDomain {
	min: number;
	max: number;
	mean: number;
	absMax: number;
	scale: number;
	flat: boolean;
}

function lerp(a: number, b: number, t: number): number {
	return a + (b - a) * t;
}

function lerpColor(a: RGBA, b: RGBA, t: number): RGBA {
	return [
		Math.round(lerp(a[0], b[0], t)),
		Math.round(lerp(a[1], b[1], t)),
		Math.round(lerp(a[2], b[2], t)),
		Math.round(lerp(a[3], b[3], t))
	];
}

/** Piecewise-linear colour at `t` in [0, 1] along evenly spaced `stops`. */
export function ramp(stops: RGBA[], t: number): RGBA {
	const x = Math.min(1, Math.max(0, t)) * (stops.length - 1);
	const i = Math.min(stops.length - 2, Math.floor(x));
	return lerpColor(stops[i], stops[i + 1], x - i);
}

function cssGradient(stops: RGBA[]): string {
	const parts = stops.map((s) => `rgb(${s[0]} ${s[1]} ${s[2]})`);
	return `linear-gradient(90deg, ${parts.join(', ')})`;
}

/** Sequential nodal value ramp: a segment of magma, pale cream through
 * orange and magenta to deep violet. Lightness falls monotonically, so the
 * ordering survives every kind of colour vision deficiency, and no stop is
 * the interface's cobalt or the line-limit red and amber. */
const PRICE_STOPS: RGBA[] = [
	[252, 236, 178, 235],
	[253, 168, 115, 238],
	[227, 80, 98, 242],
	[146, 41, 129, 246],
	[52, 16, 98, 250]
];

/** The same magma segment for a dark basemap, run the other way and cut short
 * of its near-black end: high prices, the ones that matter most, stay the
 * brightest marks on the map. Every stop has at least 3:1 contrast against the
 * dark basemap (#0e0e0e); the lowest, magenta, has 3.1:1. */
const PRICE_STOPS_DARK: RGBA[] = [
	[168, 50, 125, 246],
	[215, 69, 107, 244],
	[243, 105, 92, 240],
	[254, 159, 109, 238],
	[252, 236, 178, 235]
];

export type RampTheme = 'light' | 'dark';

export const priceColor = (t: number, theme: RampTheme = 'light'): RGBA =>
	ramp(theme === 'dark' ? PRICE_STOPS_DARK : PRICE_STOPS, t);
export const priceGradient = cssGradient(PRICE_STOPS);
export const priceGradientDark = cssGradient(PRICE_STOPS_DARK);

/** Diverging voltage angle ramp (ColorBrewer BrBG): brown below the middle of
 * the case's angles, teal above, a near-white neutral between. Colour-blind
 * safe, and its hues are apart from the price ramp and the interface colours. */
const ANGLE_STOPS: RGBA[] = [
	[140, 81, 10, 240],
	[216, 179, 101, 235],
	[236, 236, 230, 220],
	[90, 180, 172, 235],
	[1, 102, 94, 240]
];

export const angleColor = (t: number): RGBA => ramp(ANGLE_STOPS, t);
export const angleGradient = cssGradient(ANGLE_STOPS);

/** The colour for a nodal value in `mode` at `t` in [0, 1] of its domain. */
export function scalarColor(mode: DisplayMode, t: number, theme: RampTheme = 'light'): RGBA {
	return mode === 'demand'
		? demandColor(t, theme)
		: mode === 'angle'
			? angleColor(t)
			: priceColor(t, theme);
}

/** The legend gradient for `mode`, matching `scalarColor`. */
export function scalarGradient(mode: DisplayMode, theme: RampTheme = 'light'): string {
	return mode === 'demand'
		? demandGradient
		: mode === 'angle'
			? angleGradient
			: theme === 'dark'
				? priceGradientDark
				: priceGradient;
}

/** Sequential demand ramp: one green hue from pale to deep, more demand darker.
 * Lightness falls monotonically over a wide range, so each step survives every
 * kind of colour vision deficiency, and the hue stays apart from the price
 * ramp, the selection cobalt, the line-limit amber and red, and the blues and
 * yellows a host may use for its own marks. The palest step relies on the bus
 * outline against the light basemap. */
const DEMAND_STOPS: RGBA[] = [
	[165, 235, 183, 245],
	[70, 196, 115, 245],
	[19, 149, 78, 248],
	[0, 103, 49, 250],
	[2, 59, 27, 250]
];

/** The same green for a dark basemap, run the other way: more demand is
 * brighter. The dimmest step has 2.2:1 contrast against the dark basemap. */
const DEMAND_STOPS_DARK: RGBA[] = [
	[23, 85, 46, 245],
	[30, 131, 71, 245],
	[50, 179, 100, 248],
	[75, 222, 129, 250],
	[188, 255, 206, 250]
];

/** A bus with no demand: a neutral grey, apart from every green step. */
export const DEMAND_NONE: Record<RampTheme, RGBA> = {
	light: [178, 184, 192, 220],
	dark: [92, 100, 110, 230]
};

/** The nearest of 1, 2 and 5 times a power of ten, so a legend reads in round numbers. */
export function roundNumber(x: number): number {
	if (!(x > 0)) return 0;
	const power = 10 ** Math.floor(Math.log10(x));
	const best = [1, 2, 5, 10].reduce((a, b) =>
		Math.abs(Math.log(x / (b * power))) < Math.abs(Math.log(x / (a * power))) ? b : a
	);
	return best * power;
}

/** The edges between demand steps: the quintiles of the buses that have demand,
 * rounded to round numbers, so each step holds about a fifth of them however
 * skewed the demand is. Fewer edges when rounding merges some. */
export function demandSteps(values: readonly number[]): number[] {
	const positive = values.filter((v) => v > 0 && Number.isFinite(v)).sort((a, b) => a - b);
	if (positive.length === 0) return [];
	const max = positive[positive.length - 1];
	const edges: number[] = [];
	for (const q of [0.2, 0.4, 0.6, 0.8]) {
		const edge = roundNumber(positive[Math.floor(q * (positive.length - 1))]);
		if (edge > 0 && edge < max && edge > (edges.at(-1) ?? 0)) edges.push(edge);
	}
	return edges;
}

/** The colour of a bus with `value` of demand on the steps `edges`: grey for none,
 * then one green per step, spread over the whole ramp when there are fewer than five. */
export function demandStepColor(
	value: number,
	edges: readonly number[],
	theme: RampTheme = 'light'
): RGBA {
	if (!(value > 0)) return DEMAND_NONE[theme];
	const stops = theme === 'dark' ? DEMAND_STOPS_DARK : DEMAND_STOPS;
	let step = 0;
	while (step < edges.length && value >= edges[step]) step++;
	return stops[edges.length === 0 ? 2 : Math.round((step * (stops.length - 1)) / edges.length)];
}

/** Demand colour for a fraction `t` of the demand domain, on a square-root
 * scale: bus demand is heavy tailed (a few large cities, many small towns),
 * and a linear scale would paint everything but the largest buses one hue. */
export const demandColor = (t: number, theme: RampTheme = 'light'): RGBA =>
	ramp(theme === 'dark' ? DEMAND_STOPS_DARK : DEMAND_STOPS, Math.sqrt(Math.max(0, t)));
/** The demand ramp as a CSS gradient whose stops sit where the square-root
 * scale puts them, so a legend bar reads linearly from its low to high label. */
export const demandGradient = `linear-gradient(90deg, ${DEMAND_STOPS.map(
	(s, i) =>
		`rgb(${s[0]} ${s[1]} ${s[2]}) ${((i / (DEMAND_STOPS.length - 1)) ** 2 * 100).toFixed(2)}%`
).join(', ')})`;

/** One colour stop of a legend bar: its colour and its place along the bar,
 * from 0 at the low end to 1 at the high end. */
export interface ColorStop {
	offset: number;
	color: RGBA;
}

/** The stops of the bus colour ramp for `mode`, placed where `scalarColor`
 * puts them, so a legend drawn from them matches the map. The demand stops
 * sit on its square-root scale, as in `demandGradient`. */
export function scalarStops(mode: DisplayMode, theme: RampTheme = 'light'): ColorStop[] {
	const stops =
		mode === 'demand'
			? theme === 'dark'
				? DEMAND_STOPS_DARK
				: DEMAND_STOPS
			: mode === 'angle'
				? ANGLE_STOPS
				: theme === 'dark'
					? PRICE_STOPS_DARK
					: PRICE_STOPS;
	const last = stops.length - 1;
	return stops.map((color, i) => ({
		offset: mode === 'demand' ? (i / last) ** 2 : i / last,
		color
	}));
}

/** Trimmed nodal value color domain: 5th to 95th percentile, with a one-unit
 * minimum span. Nodal values are heavy tailed when one binding line pins a
 * handful of buses far from the pack) so min-max scaling compresses the pack
 * into a single hue, and a congestion-free case is one price plus solver
 * noise that an exact scale would stretch into fake structure. Values beyond
 * the domain clamp to the ramp ends. */
export function priceDomain(values: number[]): { lo: number; hi: number } {
	const sorted = values.filter(Number.isFinite).sort((a, b) => a - b);
	if (!sorted.length) return { lo: 0, hi: 1 };
	const q = (p: number) => sorted[Math.min(sorted.length - 1, Math.floor(p * sorted.length))];
	const lo = q(0.05);
	const hi = q(0.95);
	const mid = (lo + hi) / 2;
	const span = Math.max(hi - lo, 1);
	return { lo: mid - span / 2, hi: mid + span / 2 };
}

/** Demand colour domain: zero to the 98th percentile, at least 1 MW. Zero
 * anchors the scale so a bus without load reads as none; the percentile keeps
 * one metropolis from washing out every other bus, and the few above it clamp
 * to the top of the ramp. */
export function demandDomain(values: number[]): { lo: number; hi: number } {
	if (values.length === 0) return { lo: 0, hi: 1 };
	const sorted = [...values].sort((a, b) => a - b);
	const hi = sorted[Math.min(sorted.length - 1, Math.floor(0.98 * sorted.length))];
	return { lo: 0, hi: Math.max(hi, 1) };
}

/** Center a scalar display variable (bus voltage angle, |V|) on a symmetric domain
 * with a per-mode minimum span; nodal values keep their own robust quantile domain. Shared by
 * the control panel readout and the map color scale. */
export function scalarDomain(mode: DisplayMode, values: number[]): { lo: number; hi: number } {
	if (mode === 'price') return priceDomain(values);
	if (mode === 'demand') return demandDomain(values);
	if (values.length === 0) return { lo: 0, hi: 1 };
	const { min: rawLo, max: rawHi } = extent(values);
	const minSpan = mode === 'voltage' ? 0.02 : 0.04;
	const span = Math.max(rawHi - rawLo, minSpan);
	const mid = (rawLo + rawHi) / 2;
	return { lo: mid - span / 2, hi: mid + span / 2 };
}

/** Diverging sensitivity ramp: green (nodal value falls per MW of demand) through
 * a paper-toned neutral to purple (price rises). The green/purple pair stays
 * legible under CVD and shares no hue with the warm nodal value ramp, so the two
 * modes cannot be confused. */
const SENS_STOPS: RGBA[] = [
	[27, 120, 55, 240],
	[127, 191, 123, 230],
	[214, 219, 224, 160],
	[194, 165, 207, 230],
	[118, 42, 131, 240]
];

/** t in [-1, 1] */
export const sensColor = (t: number): RGBA => ramp(SENS_STOPS, (t + 1) / 2);
export const sensGradient = cssGradient(SENS_STOPS);
export const sensNeutral: RGBA = SENS_STOPS[2];
export const busNeutral: RGBA = [172, 179, 188, 200];

/** Overlay colours that depend on the basemap's lightness: bus outlines,
 * hover highlights, the selected outline, the "not yet solved" grey, and
 * the `.pwd` substation marker. The selection blue is the same in both. */
export interface MapPalette {
	outline: RGBA;
	/** The multiconductor view's bus outline, a shade stronger. */
	outlineStrong: RGBA;
	highlight: RGBA;
	highlightSoft: RGBA;
	selected: RGBA;
	grey: RGBA;
	/** Every bus when the price is the same everywhere: one calm slate, so no
	 * ramp colour stands in for a value that does not vary. */
	uniform?: RGBA;
	greyLine: RGBA;
	substation: RGBA;
	substationLine: RGBA;
	/** Fill of a neutral (non-phase) terminal in the multiconductor detail. */
	neutral: RGBA;
}

export const MAP_PALETTE: Record<'light' | 'dark', MapPalette> = {
	light: {
		outline: [24, 32, 43, 110],
		outlineStrong: [24, 32, 43, 120],
		highlight: [24, 32, 43, 90],
		highlightSoft: [24, 32, 43, 70],
		selected: [39, 71, 184, 255],
		grey: [110, 117, 126, 200],
		uniform: [86, 98, 116, 235],
		greyLine: [124, 132, 143, 150],
		substation: [70, 92, 124, 190],
		substationLine: [38, 52, 78, 220],
		neutral: [120, 114, 102, 255]
	},
	dark: {
		outline: [232, 238, 244, 120],
		outlineStrong: [232, 238, 244, 130],
		highlight: [232, 238, 244, 90],
		highlightSoft: [232, 238, 244, 70],
		selected: [143, 166, 255, 255],
		grey: [150, 160, 170, 200],
		uniform: [176, 188, 204, 235],
		greyLine: [150, 160, 170, 150],
		substation: [120, 150, 200, 190],
		substationLine: [180, 205, 235, 220],
		neutral: [150, 160, 170, 255]
	}
};

const FLAT_SENSITIVITY_TINT = 0.55;

export function sensFlatColor(domain: Pick<SensitivityDomain, 'mean'>): RGBA {
	// Noise around zero is no change: the neutral colour, as the readout's 0 says.
	if (Math.abs(domain.mean) < SMALL_FLOOR) return sensNeutral;
	return sensColor(domain.mean > 0 ? FLAT_SENSITIVITY_TINT : -FLAT_SENSITIVITY_TINT);
}

/** The fixed normalization for a slider drag: predicted nodal value change divides by
 * scale × maxAbsStep, so color intensity is linear in the step and saturates at
 * full deflection for the column's robust-max buses. A per-frame domain over
 * column × step would cancel the step exactly (sensitivityDomain is degree-1
 * homogeneous), freezing the intensity. Null for flat columns, whose scale is
 * meaningless. */
export function previewScaleFor(
	domain: Pick<SensitivityDomain, 'scale' | 'flat'>,
	maxAbsStep: number
): number | null {
	if (domain.flat) return null;
	return Math.max(SMALL_FLOOR, domain.scale * maxAbsStep);
}

/** Zero anchored sensitivity domain with a flat column guard. */
export function sensitivityDomain(values: number[]): SensitivityDomain {
	if (values.length === 0) {
		return { min: 0, max: 0, mean: 0, absMax: 0, scale: 1, flat: true };
	}
	const sorted = [...values].sort((a, b) => a - b);
	const q = (p: number) => sorted[Math.min(sorted.length - 1, Math.floor(p * sorted.length))];
	const min = sorted[0];
	const max = sorted[sorted.length - 1];
	const mean = values.reduce((acc, v) => acc + v, 0) / values.length;
	// The largest absolute value sits at one sorted extreme; computing it from the
	// endpoints avoids spreading one argument per bus into Math.max (a RangeError on
	// very large cases).
	const absMax = Math.max(Math.abs(min), Math.abs(max));
	const robust = Math.max(Math.abs(q(0.01)), Math.abs(q(0.99)));
	// Below a hundredth of a cent per MWh the spread is solver noise, not a pattern to colour.
	const flat = absMax < SMALL_FLOOR || max - min <= Math.max(SMALL_FLOOR, 0.01 * absMax);
	// A response can be confined to less than 1% of buses. In that case
	// both quantiles can be numerical residue and would saturate the map.
	const scale = robust < SMALL_FLOOR ? Math.max(absMax, SMALL_FLOOR) : robust;
	return {
		min,
		max,
		mean,
		absMax,
		scale,
		flat
	};
}

/** Loading, as a fraction of rating, from which a branch is near its limit: amber from here,
 * red only at the rating itself (`LOADING_AT_LIMIT`), on the map and the diagram alike. */
export const LOADING_ATTENTION = 0.9;
/** Loading from which a branch is drawn red: at its rating, less display rounding noise
 * (the diagram's `LOADING_TOLERANCE`). */
export const LOADING_AT_LIMIT = 1 - 1e-5;

export const LOADING_BASE: RGBA = [124, 132, 143, 200];
export const LOADING_AMBER: RGBA = [227, 160, 8, 240];
export const LOADING_RED: RGBA = [215, 38, 30, 250];
const LOADING_STOPS: [RGBA, number][] = [
	[LOADING_BASE, 0],
	[LOADING_BASE, LOADING_ATTENTION],
	[LOADING_AMBER, LOADING_ATTENTION],
	[LOADING_AMBER, 1],
	[LOADING_RED, 1]
];
/** Same thresholds and RGB values as branchColor, including the step to red at 100%. */
export const branchLoadingGradient = `linear-gradient(90deg, ${LOADING_STOPS.map(
	([c, stop]) => `rgb(${c.slice(0, 3).join(' ')}) ${stop * 100}%`
).join(', ')})`;

/** Branch color by loading fraction, in the diagram's three steps: grey below
 * `LOADING_ATTENTION`, amber near the rating, red at it. */
export function branchColor(loading: number, inService: boolean): RGBA {
	if (!inService) return [190, 196, 204, 110];
	if (loading < LOADING_ATTENTION) return LOADING_BASE;
	if (loading < LOADING_AT_LIMIT) return LOADING_AMBER;
	return LOADING_RED;
}

export function branchWidth(loading: number): number {
	return 1.6 + 3.4 * Math.min(1, loading);
}

/** Bus radius in px; area tracks max(load, gen) so big plants and big loads
 * both read at a glance. Shared by the map layers and the size legend. */
export function busRadius(maxMw: number): number {
	return 3.2 + 0.45 * Math.sqrt(Math.max(maxMw, 1));
}

/** Radius in px of every bus marker under `uniform` sizing, and the most a
 * uniform marker grows to on the map. */
export const UNIFORM_BUS_RADIUS = 4.5;
/** The least a uniform marker shrinks to on the map, in px. */
export const UNIFORM_BUS_MIN_RADIUS = 2;
/** The ground radius of a uniform marker on the map, in metres. */
export const UNIFORM_BUS_GROUND_RADIUS = 9000;

/** Bus radius in px under a sizing choice: `power` scales with max(load, gen)
 * through `busRadius`, `uniform` draws every bus alike. */
export function busRadiusFor(sizing: BusSizing, maxMw: number): number {
	return sizing === 'uniform' ? UNIFORM_BUS_RADIUS : busRadius(maxMw);
}

/** Radius settings for the map's bus markers under a sizing choice. `power`
 * sizes in pixels through `busRadius`. `uniform` gives every bus one ground
 * radius, drawn between `UNIFORM_BUS_MIN_RADIUS` and `UNIFORM_BUS_RADIUS`
 * pixels, so a whole country reads as a mesh of dots with its lines showing
 * and a closer view as distinct buses. */
export function busMarkerRadius(sizing: BusSizing): {
	radius: (maxMw: number) => number;
	radiusUnits: 'meters' | 'pixels';
	radiusMinPixels: number;
	radiusMaxPixels: number;
} {
	return sizing === 'uniform'
		? {
				radius: () => UNIFORM_BUS_GROUND_RADIUS,
				radiusUnits: 'meters',
				radiusMinPixels: UNIFORM_BUS_MIN_RADIUS,
				radiusMaxPixels: UNIFORM_BUS_RADIUS
			}
		: {
				radius: busRadius,
				radiusUnits: 'pixels',
				radiusMinPixels: 0,
				radiusMaxPixels: Number.MAX_SAFE_INTEGER
			};
}

/** Bus |V| during dynamics playback, on a fixed absolute domain so a colour
 * means the same voltage in every frame: low voltage darkens from amber
 * through rust to maroon (the nodal value ramp's hues), the 0.95–1.05 pu
 * band is the paper neutral, high voltage deepens from lavender to purple
 * (the sensitivity ramp's). Lightness falls monotonically away from the band
 * on each side, so the order survives colour vision deficiency. */
export const DYN_V_STOPS: { v: number; light: RGBA; dark: RGBA }[] = [
	{ v: 0.5, light: [84, 18, 7, 250], dark: [84, 18, 7, 250] },
	{ v: 0.8, light: [160, 56, 21, 245], dark: [160, 56, 21, 245] },
	{ v: 0.9, light: [212, 116, 34, 240], dark: [212, 116, 34, 240] },
	{ v: 0.95, light: [236, 200, 120, 230], dark: [236, 200, 120, 235] },
	{ v: 0.97, light: [223, 219, 208, 200], dark: [223, 219, 208, 235] },
	{ v: 1.03, light: [223, 219, 208, 200], dark: [223, 219, 208, 235] },
	{ v: 1.05, light: [214, 196, 222, 220], dark: [214, 196, 222, 235] },
	{ v: 1.1, light: [194, 165, 207, 230], dark: [194, 165, 207, 240] },
	{ v: 1.2, light: [118, 42, 131, 245], dark: [150, 80, 165, 250] }
];

/** The playback colour of a bus at `v` pu, written into `out` at `offset`
 * (no allocation per frame). */
export function dynVoltageColorInto(
	v: number,
	theme: 'light' | 'dark',
	out: Uint8Array | number[],
	offset = 0
): void {
	const s = DYN_V_STOPS;
	let c: RGBA;
	if (!Number.isFinite(v) || v <= s[0].v) c = s[0][theme];
	else if (v >= s[s.length - 1].v) c = s[s.length - 1][theme];
	else {
		let i = 0;
		while (v > s[i + 1].v) i++;
		const f = (v - s[i].v) / (s[i + 1].v - s[i].v);
		c = lerpColor(s[i][theme], s[i + 1][theme], f);
	}
	out[offset] = c[0];
	out[offset + 1] = c[1];
	out[offset + 2] = c[2];
	out[offset + 3] = c[3];
}

export function dynVoltageColor(v: number, theme: 'light' | 'dark' = 'light'): RGBA {
	const out = [0, 0, 0, 0];
	dynVoltageColorInto(v, theme, out);
	return out as RGBA;
}

/** The |V| legend bar from 0.5 to 1.2 pu, stops at their voltages. */
export function dynVoltageGradient(theme: 'light' | 'dark' = 'light'): string {
	const lo = DYN_V_STOPS[0].v;
	const hi = DYN_V_STOPS[DYN_V_STOPS.length - 1].v;
	return `linear-gradient(90deg, ${DYN_V_STOPS.map((s) => {
		const c = s[theme];
		return `rgb(${c[0]} ${c[1]} ${c[2]}) ${(((s.v - lo) / (hi - lo)) * 100).toFixed(1)}%`;
	}).join(', ')})`;
}

/** Speed halos: under-speed teal, over-speed magenta. */
export const DYN_SPEED: Record<
	'light' | 'dark',
	{ under: RGBA; over: RGBA; held: RGBA; rest: RGBA }
> = {
	light: {
		under: [14, 116, 144, 235],
		over: [176, 38, 132, 235],
		held: [110, 115, 120, 200],
		rest: [110, 115, 120, 110]
	},
	dark: {
		under: [141, 231, 247, 235],
		over: [240, 140, 210, 235],
		held: [150, 160, 170, 200],
		rest: [150, 160, 170, 110]
	}
};

/** Relative luminance (WCAG) of an sRGB colour. */
export function luminance(c: RGBA | number[]): number {
	const lin = (x: number) => {
		const s = x / 255;
		return s <= 0.03928 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
	};
	return 0.2126 * lin(c[0]) + 0.7152 * lin(c[1]) + 0.0722 * lin(c[2]);
}
