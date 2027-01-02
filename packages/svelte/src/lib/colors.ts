import { extent, SMALL_FLOOR } from './format.js';
import type { BusSizing, DisplayMode } from './state.svelte.js';
import {
	DEFAULT_SEQUENTIAL_PALETTE,
	sequential,
	type SequentialPaletteId
} from './palette.svelte.js';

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

/** The sequential map ramps a viewer can choose between in Settings. Each has
 * a light-map form, whose lightness falls as the value rises, and a dark-map
 * form run the other way, so on either basemap the highest values, the ones
 * that matter most, are the marks with the most contrast. Every ramp has
 * monotonic lightness in CAM02-UCS, so the ordering survives every kind of
 * colour vision deficiency, and none passes through the selection cobalt or
 * the caution amber and alarm red that line loading uses.
 *
 * Verdigris, the default, is cmocean's tempo: weathered copper, sage and
 * deep teal to ink, the colours of a substation in the rain. Magma is the
 * ramp Tellegen shipped before; viridis and cividis are the matplotlib
 * standards (cividis is built for deuteranopia); graphite is for print. */
export const SEQUENTIAL_PALETTES: Record<
	SequentialPaletteId,
	{ label: string; light: RGBA[]; dark: RGBA[] }
> = {
	verdigris: {
		label: 'Verdigris',
		light: [
			[213, 219, 201, 235],
			[145, 186, 152, 238],
			[63, 156, 129, 240],
			[18, 118, 118, 244],
			[28, 77, 97, 246],
			[23, 36, 71, 250]
		],
		dark: [
			[18, 130, 123, 235],
			[58, 154, 129, 238],
			[113, 174, 139, 240],
			[161, 193, 161, 244],
			[206, 215, 195, 246],
			[245, 239, 234, 250]
		]
	},
	magma: {
		label: 'Magma',
		light: [
			[252, 236, 178, 235],
			[253, 168, 115, 238],
			[227, 80, 98, 242],
			[146, 41, 129, 246],
			[52, 16, 98, 250]
		],
		dark: [
			[168, 50, 125, 246],
			[215, 69, 107, 244],
			[243, 105, 92, 240],
			[254, 159, 109, 238],
			[252, 236, 178, 235]
		]
	},
	viridis: {
		label: 'Viridis',
		light: [
			[241, 229, 29, 235],
			[112, 207, 87, 238],
			[33, 165, 133, 240],
			[42, 118, 142, 244],
			[65, 66, 135, 246],
			[68, 1, 84, 250]
		],
		dark: [
			[71, 42, 122, 235],
			[53, 94, 141, 238],
			[35, 137, 142, 240],
			[46, 179, 124, 244],
			[137, 213, 72, 246],
			[253, 231, 37, 250]
		]
	},
	cividis: {
		label: 'Cividis',
		light: [
			[254, 232, 56, 235],
			[200, 184, 102, 238],
			[148, 142, 119, 240],
			[102, 105, 112, 244],
			[53, 69, 108, 246],
			[0, 34, 78, 250]
		],
		dark: [
			[47, 66, 109, 235],
			[90, 95, 110, 238],
			[126, 125, 120, 240],
			[167, 157, 115, 244],
			[211, 192, 95, 246],
			[254, 232, 56, 250]
		]
	},
	graphite: {
		label: 'Graphite',
		light: [
			[223, 223, 223, 235],
			[190, 190, 190, 238],
			[144, 144, 144, 240],
			[103, 103, 103, 244],
			[57, 57, 57, 246],
			[8, 8, 8, 250]
		],
		dark: [
			[81, 81, 81, 235],
			[121, 121, 121, 238],
			[163, 163, 163, 240],
			[204, 204, 204, 244],
			[233, 233, 233, 246],
			[253, 253, 253, 250]
		]
	}
};

export type RampTheme = 'light' | 'dark';

/** The stops of the viewer's chosen sequential ramp for `theme`. */
export function sequentialStops(
	theme: RampTheme = 'light',
	id: SequentialPaletteId = sequential.id
): RGBA[] {
	return (SEQUENTIAL_PALETTES[id] ?? SEQUENTIAL_PALETTES[DEFAULT_SEQUENTIAL_PALETTE])[theme];
}

/** The chosen sequential ramp as a CSS gradient. */
export function sequentialGradient(
	theme: RampTheme = 'light',
	id: SequentialPaletteId = sequential.id
): string {
	return cssGradient(sequentialStops(theme, id));
}

/** Nodal value colour (price, |V|, water velocity) at `t` in [0, 1]. */
export const priceColor = (t: number, theme: RampTheme = 'light'): RGBA =>
	ramp(sequentialStops(theme), t);
/** The price ramp for CSS backgrounds. The provider sets `--tellegen-ramp` to the
 * viewer's ramp for the current theme, so a legend drawn with this follows both;
 * outside a provider it is the default light ramp. */
export const priceGradient = `var(--tellegen-ramp, ${sequentialGradient('light', DEFAULT_SEQUENTIAL_PALETTE)})`;
/** As `priceGradient`, falling back to the default dark ramp. */
export const priceGradientDark = `var(--tellegen-ramp, ${sequentialGradient('dark', DEFAULT_SEQUENTIAL_PALETTE)})`;

/** Diverging voltage angle ramp (ColorBrewer PRGn), the same pair of hues as
 * the sensitivity ramp: emerald below the middle of the case's angles,
 * amethyst above, a cool neutral between. Tellegen keeps one diverging scale,
 * so emerald always means "below" and amethyst "above". Colour-blind safe, and
 * apart from the interface cobalt and the line-limit amber and red. */
const ANGLE_STOPS: RGBA[] = [
	[27, 120, 55, 240],
	[127, 191, 123, 235],
	[222, 226, 231, 220],
	[194, 165, 207, 235],
	[118, 42, 131, 240]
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
		? demandGradientFor(theme)
		: mode === 'angle'
			? angleGradient
			: sequentialGradient(theme);
}

/** A bus with no demand: an almost empty disc, so only its outline shows. Every
 * ramp step is near opaque, so an empty mark stays apart from all of them, the
 * pale and grey steps of every palette included. A trace of fill keeps it
 * pickable. */
export const DEMAND_NONE: Record<RampTheme, RGBA> = {
	light: [124, 132, 143, 28],
	dark: [160, 168, 178, 28]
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
	const stops = sequentialStops(theme);
	let step = 0;
	while (step < edges.length && value >= edges[step]) step++;
	return stops[edges.length === 0 ? 2 : Math.round((step * (stops.length - 1)) / edges.length)];
}

/** Demand colour for a fraction `t` of the demand domain, on the chosen
 * sequential ramp with a square-root scale: bus demand is heavy tailed (a few
 * large cities, many small towns), and a linear scale would paint everything
 * but the largest buses one hue. */
export const demandColor = (t: number, theme: RampTheme = 'light'): RGBA =>
	ramp(sequentialStops(theme), Math.sqrt(Math.max(0, t)));

/** The demand ramp as a CSS gradient whose stops sit where the square-root
 * scale puts them, so a legend bar reads linearly from its low to high label. */
export function demandGradientFor(
	theme: RampTheme = 'light',
	id: SequentialPaletteId = sequential.id
): string {
	const stops = sequentialStops(theme, id);
	return `linear-gradient(90deg, ${stops
		.map(
			(s, i) => `rgb(${s[0]} ${s[1]} ${s[2]}) ${((i / (stops.length - 1)) ** 2 * 100).toFixed(2)}%`
		)
		.join(', ')})`;
}
/** The default light demand gradient. */
export const demandGradient = demandGradientFor('light', DEFAULT_SEQUENTIAL_PALETTE);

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
	const stops = mode === 'angle' ? ANGLE_STOPS : sequentialStops(theme);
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

/** Diverging sensitivity ramp (ColorBrewer PRGn): emerald (nodal value falls per
 * MW of demand) through a cool neutral to amethyst (price rises). The pair stays
 * legible under CVD, and matches the `--neg` and `--pos` interface tokens. */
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

const OUTSIDE_STOPS: RGBA[] = [
	[232, 190, 110, 240],
	[203, 110, 30, 245],
	[150, 20, 30, 250]
];
/** How long a bus is outside its limits, against the longest of all. */
export const outsideColor = (t: number): RGBA => (t > 0 ? ramp(OUTSIDE_STOPS, t) : busNeutral);
export const outsideGradient = cssGradient(OUTSIDE_STOPS);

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
export const LOADING_AMBER: RGBA = [176, 120, 0, 240];
export const LOADING_RED: RGBA = [179, 38, 30, 250];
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
