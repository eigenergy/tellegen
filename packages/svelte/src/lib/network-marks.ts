import type { Layer } from '@deck.gl/core';
import type { PathLayer, ScatterplotLayer } from '@deck.gl/layers';
import type {
	DemandResponse,
	NetworkBranch,
	NetworkBus,
	Solution,
	SolutionFlow
} from '@tellegen/engine';
import { unwrapLongitudePath } from './antimeridian.js';
import { FILL_MIN, channelWidth } from './channels.js';
import type { RGBA } from './colors.js';
import { assessLoading, isRated, LOADING_TOLERANCE } from './diagram/transmission-results.js';

/**
 * Change ink: what an analysis says would differ from the solved state, drawn
 * on the network itself. The solved state keeps its own grey, amber and red;
 * a mark adds one more reading on top of it, and never replaces it.
 *
 * Any panel can draw one. Build a `NetworkMarks` from a result and assign it
 * to `AppState.networkMarks`; clear it when the result leaves the screen. The
 * map draws every source the same way, so a new analysis reads like the ones
 * already here.
 */
export interface NetworkMarks {
	/** The case the marks belong to. */
	caseId: string;
	/** `estimate`: a linearization about the solved point. `solved`: a re-solve. */
	basis: 'estimate' | 'solved';
	/** The change, in `unit`, that draws at full width. */
	scale: number;
	unit: string;
	branches: Map<number, BranchMark>;
	/** Change in power injected at a bus, in `unit`: positive supplies more. */
	buses: Map<number, number>;
	/** The name of the operating point the marks belong to when that is not the
	 * live solution, such as "Contingency 3". Its flows come from a study of
	 * its own, so the map, the hover and the selection then show each branch's
	 * `reading` and nothing of the live solution, and a branch without a
	 * reading shows no flow at all. */
	point?: string;
	/** Rating set used for post-contingency loading. */
	ratingSet?: string;
	/** Base-case rating set, when the study distinguishes it. */
	baseRatingSet?: string;
	/** Post-contingency bus readings, when the study solves for them. */
	voltages?: ReadonlyMap<number, { vm: number; va_deg: number }>;
}

export interface BranchMark {
	/** Change in the size of the flow: positive loads the branch further. */
	change: number;
	/** `over` its rating after the change, or `out` of service in it. */
	state?: 'over' | 'out';
	/** The branch at the marks' own operating point (see `NetworkMarks.point`). */
	reading?: BranchReading;
}

/** A branch at an operating point other than the live solution. */
export interface BranchReading {
	/** Its flow there, in the solution's conventions: `mw` and `pt` positive
	 * from each bus into the branch, `loading` a fraction of
	 * `loading_info.rating`. */
	flow: SolutionFlow;
	/** Its base-case loading on the base rating, which can differ from the
	 * post-contingency rating. Null when the study reports none. */
	before: number | null;
	/** Its size before the change, in the marks' unit: the larger apparent
	 * power of its two ends, or its active power. Null when unknown. */
	beforeSize: number | null;
}

/** Purple loads a branch further and green relieves it, as the price-change
 * ramp does for buses. Both clear 3:1 on their basemap. */
const INK: Record<'light' | 'dark', { more: RGBA; less: RGBA; over: RGBA; out: RGBA }> = {
	light: {
		more: [118, 42, 131, 235],
		less: [27, 120, 55, 235],
		over: [179, 38, 30, 250],
		out: [24, 32, 43, 235]
	},
	dark: {
		more: [203, 150, 222, 240],
		less: [112, 196, 122, 240],
		over: [255, 105, 97, 250],
		out: [232, 238, 244, 235]
	}
};
/** CSS forms of the same ink, for a key beside a reading. */
export const markInk = (theme: 'light' | 'dark', tone: 'more' | 'less' | 'over' | 'out') =>
	`rgb(${INK[theme][tone].slice(0, 3).join(' ')})`;
/** The ink itself, for the map. */
export const markColor = (theme: 'light' | 'dark', tone: 'more' | 'less' | 'over' | 'out'): RGBA =>
	INK[theme][tone];

/** The basemap's own ground, for the core of an empty channel. */
const GROUND: Record<'light' | 'dark', RGBA> = {
	light: [244, 245, 246, 255],
	dark: [16, 17, 20, 255]
};

/** A mark below this share of the scale is not drawn. */
const FAINT = 0.02;
/** Rings drawn at most: the largest responses. A redispatch across a congested
 * network moves hundreds of generators, and a ring at each would bury it. */
const MOST_RINGS = 12;

/** Width in pixels of a change on a line without a channel: area-true enough
 * to rank lines at a glance, and never so thin that a real change disappears. */
export const markWidth = (share: number) => 2 + 7 * Math.sqrt(Math.min(1, Math.abs(share)));
/** The tint is never narrower than this on screen, so it shows either side of
 * the thinnest fill when channels are drawn small. */
export const TINT_MIN = FILL_MIN + 2;
/** An empty channel is never narrower than this on screen, and its outline
 * is this thick. */
const OUT_MIN = 4;
const OUT_EDGE = 1.75;

/** Opacity of the tint on a line's channel for its share of the largest change. */
export const tintAlpha = (share: number) =>
	Math.round(70 + 150 * Math.sqrt(Math.min(1, Math.abs(share))));

/** True when a mark's change is large enough, for the change that draws at
 * full width, to show in change ink. A branch over its rating always is. */
export const inked = (mark: BranchMark, scale: number) =>
	mark.state === 'over' || Math.abs(mark.change) / Math.max(scale, 1e-9) >= FAINT;

/** Diagrams use a single pen per circuit and dashes for open circuits.
 * The legend, the results table and the drawing use this same pen. */
export function diagramStroke(
	theme: 'light' | 'dark',
	mark: BranchMark | undefined,
	scale: number
): { color: RGBA; width: number; out: boolean } {
	if (mark?.state === 'out') return { color: markColor(theme, 'out'), width: 2.5, out: true };
	if (mark && inked(mark, scale)) {
		const over = mark.state === 'over';
		return {
			color: markColor(theme, over ? 'over' : mark.change > 0 ? 'more' : 'less'),
			width: over ? 4 : 3,
			out: false
		};
	}
	return {
		color: [138, 137, 131, mark?.reading ? 210 : 125],
		width: 1.6,
		out: false
	};
}

/** The mark `marks` draws on a branch, or undefined when it draws none there.
 * A branch with a reading of its own always draws from it, however small its
 * change. */
export function drawnMark(marks: NetworkMarks, branch: number): BranchMark | undefined {
	const mark = marks.branches.get(branch);
	return mark && (mark.state || mark.reading || inked(mark, marks.scale)) ? mark : undefined;
}

/** A marked line's loading before and after the mark's change, and the rating
 * both are fractions of. An estimate moves the live `loading` by its change
 * as a share of the live `rating`. A reading states all three itself, and
 * nothing of the live solution enters. */
export function markedLoading(
	mark: BranchMark,
	loading: number,
	rating: number
): { before: number; after: number; rating: number } {
	const reading = mark.reading;
	if (reading) {
		const rated = isRated(assessLoading(reading.flow, true));
		const after = rated ? reading.flow.loading : 0;
		const limit = rated ? reading.flow.loading_info!.rating! : 0;
		return {
			// Draw the change in physical power on one scale, even when
			// the base and emergency ratings differ.
			before: limit && reading.beforeSize != null ? reading.beforeSize / limit : after,
			after,
			rating: limit
		};
	}
	return {
		before: loading,
		after: rating > 0 ? Math.max(0, loading + mark.change / rating) : loading,
		rating
	};
}

/** The operating point `marks` draws in place of the live solution, as a flow
 * for each branch it has a reading for. Null when the marks are a change to
 * the live solution. */
export function pointFlows(marks: NetworkMarks | null): Map<number, SolutionFlow> | null {
	if (!marks?.point) return null;
	const flows = new Map<number, SolutionFlow>();
	for (const [branch, mark] of marks.branches)
		if (mark.reading && mark.state !== 'out') flows.set(branch, mark.reading.flow);
	return flows;
}

type Ctors = {
	PathLayer: typeof PathLayer;
	ScatterplotLayer: typeof ScatterplotLayer;
};

/** deck.gl layers for the parts of `marks` that are not drawn along a line's
 * own stroke (see line-stroke.ts for those). None is pickable: the lines and
 * buses beneath keep their own hover and click.
 *
 * `under` holds each branch out of service as an empty channel and belongs
 * under the network's layers; it stays empty when selected, and its outline
 * takes the selection colour. `over` holds a ring around each bus whose
 * injection changes. `rating` gives a branch's rating in force (the stated
 * rating unless the case edits it) and `scale` the channel scale the map is
 * drawing at (see channels.ts). */
export function markLayers(
	{ PathLayer, ScatterplotLayer }: Ctors,
	marks: NetworkMarks,
	geometry: { branches: NetworkBranch[]; buses: NetworkBus[] },
	theme: 'light' | 'dark',
	{
		rating = (b) => b.rate_mw,
		scale: widthScale = 1,
		selected = null,
		selectedColor
	}: {
		rating?: (branch: NetworkBranch) => number;
		scale?: number;
		/** The selected branch: its empty channel is outlined in `selectedColor`. */
		selected?: number | null;
		selectedColor?: RGBA;
	} = {}
): { under: Layer[]; over: Layer[] } {
	const ink = INK[theme];
	const scale = Math.max(marks.scale, 1e-9);
	const out = geometry.branches.filter((b) => marks.branches.get(b.id)?.state === 'out');
	const size = (b: NetworkBus) => Math.abs(marks.buses.get(b.id) ?? 0);
	const sources = geometry.buses
		.filter((b) => size(b) / scale >= FAINT)
		.sort((a, b) => size(b) - size(a))
		.slice(0, MOST_RINGS);
	const outWidth = (b: NetworkBranch) => Math.max(channelWidth(rating(b)), OUT_MIN / widthScale);
	const shared = {
		getPath: (b: NetworkBranch) => unwrapLongitudePath(b.path),
		wrapLongitude: true,
		widthUnits: 'pixels',
		widthScale,
		capRounded: true,
		jointRounded: true,
		pickable: false
	} as const;
	// A branch out of service is an empty channel: an outline with the ground
	// showing through, so it reads as open without relying on a colour. It
	// sits under the network's own layers, which draw nothing on it, so the
	// buses at its ends stay on top.
	const under = [
		new PathLayer<NetworkBranch>({
			...shared,
			id: `marks-out-${marks.caseId}`,
			data: out,
			getColor: (b) => (b.id === selected && selectedColor ? selectedColor : ink.out),
			getWidth: (b) => outWidth(b) + (2 * OUT_EDGE) / widthScale,
			updateTriggers: {
				getColor: [theme, selected],
				getWidth: [rating, widthScale]
			}
		}),
		new PathLayer<NetworkBranch>({
			...shared,
			id: `marks-out-core-${marks.caseId}`,
			data: out,
			getColor: GROUND[theme],
			getWidth: outWidth,
			updateTriggers: { getColor: [theme], getWidth: [rating, widthScale] }
		})
	];
	const over = [
		// A ring around each bus whose injection changes: the generators that
		// supply a step, or back down for it.
		new ScatterplotLayer<NetworkBus>({
			id: `marks-buses-${marks.caseId}`,
			data: sources,
			getPosition: (b) => [b.lon, b.lat],
			getRadius: (b) => 9 + 9 * Math.sqrt(Math.min(1, Math.abs(marks.buses.get(b.id)!) / scale)),
			radiusUnits: 'pixels',
			filled: false,
			stroked: true,
			getLineColor: (b) => (marks.buses.get(b.id)! >= 0 ? ink.more : ink.less),
			getLineWidth: 2.5,
			lineWidthUnits: 'pixels',
			pickable: false,
			updateTriggers: { getRadius: [marks], getLineColor: [marks, theme] }
		})
	];
	return { under, over };
}

/** The stated rating a flow is measured against, in MW; null when the branch
 * has none (a synthesized rating is not a limit). */
export function statedRating(flow: Pick<SolutionFlow, 'loading_info'>): number | null {
	const info = flow.loading_info;
	return info &&
		info.rating_source === 'stated' &&
		info.basis === 'mw' &&
		info.rating !== undefined &&
		Number.isFinite(info.rating) &&
		info.rating > 0
		? info.rating
		: null;
}

/** Fraction of the distance to the next constraint in the requested
 * direction. No certified interval means there is no usable estimate. */
export function demandStepFraction(response: DemandResponse, step: number): number {
	const { minimumStepMw: low, maximumStepMw: high } = response;
	if (
		!response.dispatch.length ||
		low == null ||
		high == null ||
		!Number.isFinite(low) ||
		!Number.isFinite(high) ||
		low >= 0 ||
		high <= 0 ||
		!Number.isFinite(step)
	)
		return Infinity;
	return step / (step < 0 ? low : high);
}

/** Co-located units share one bus marker. Keep every contribution when
 * ranking even if individual movements would round to zero on screen. */
function suppliers(response: DemandResponse, solution: Pick<Solution, 'dispatch'>) {
	const busOf = new Map(solution.dispatch.map((g) => [g.gen, g.bus]));
	const byBus = new Map<number, number>();
	for (const { gen, value } of response.dispatch) {
		const bus = busOf.get(gen);
		if (bus === undefined || !Number.isFinite(bus) || !Number.isFinite(value)) return null;
		byBus.set(bus, (byBus.get(bus) ?? 0) + value);
	}
	return [...byBus]
		.filter(([, slope]) => Math.abs(slope) > 1e-9)
		.sort((a, b) => Math.abs(b[1]) - Math.abs(a[1]) || a[0] - b[0]);
}

export interface ResponseReading {
	bus: number;
	/** The demand step in MW, or one for the derivative. */
	step: number;
	perMw: boolean;
	/** Buses whose generators respond to the step, largest magnitude first. */
	supply: { bus: number; change: number }[];
	/** Contributions beyond the visible rows, including reductions. */
	remaining: number;
	remainingChange: number;
}

function readSupply(
	bus: number,
	ranked: [number, number][],
	step: number,
	top: number
): ResponseReading {
	const perMw = step === 0;
	const x = perMw ? 1 : step;
	const supply = ranked.slice(0, top).map(([bus, slope]) => ({ bus, change: slope * x }));
	let rest = 0;
	for (let i = supply.length; i < ranked.length; i++) rest += ranked[i][1];
	return {
		bus,
		step: x,
		perMw,
		supply,
		remaining: ranked.length - supply.length,
		remainingChange: rest * x
	};
}

/** Read the largest generation changes in MW, or per MW at zero. Pass
 * the solution for the same committed point. The caller checks the bus's
 * resulting demand. An unavailable or out-of-range estimate returns null. */
export function readResponse(
	response: DemandResponse,
	solution: Pick<Solution, 'dispatch'>,
	step = 0,
	top = 4
): ResponseReading | null {
	if (demandStepFraction(response, step) >= 1 || !Number.isInteger(top) || top < 0) return null;
	const ranked = suppliers(response, solution);
	return ranked ? readSupply(response.bus, ranked, step, top) : null;
}

/** Join the response to its solved operating point once per selection, outside
 * the slider's input loop. The step scales a fixed column. */
export function prepareResponse(
	response: DemandResponse,
	solution: Pick<Solution, 'flows' | 'dispatch'>
) {
	const ranked = suppliers(response, solution);
	if (!ranked) return null;
	const solved = new Map(solution.flows.map((f) => [f.branch, f]));
	const lines: {
		branch: number;
		slope: number;
		mw: number;
		rating: number | null;
	}[] = [];
	for (const { branch, value } of response.flows) {
		const flow = solved.get(branch);
		if (!flow || !Number.isFinite(value) || !Number.isFinite(flow.mw)) return null;
		lines.push({
			branch,
			slope: value,
			mw: flow.mw,
			rating: statedRating(flow)
		});
	}
	const remaining = ranked.slice(4).reduce((sum, [, slope]) => sum + slope, 0);
	const four = ranked.slice(0, 4);
	return {
		reading(step: number) {
			const reading = readSupply(response.bus, four, step, 4);
			reading.remaining = ranked.length - four.length;
			reading.remainingChange = remaining * reading.step;
			return reading;
		},
		marks(caseId: string, step: number): NetworkMarks {
			const perMw = step === 0;
			const x = perMw ? 1 : step;
			const branches = new Map<number, BranchMark>();
			const buses = new Map<number, number>();
			let scale = Math.abs(x);
			for (const { branch, slope, mw, rating } of lines) {
				const after = Math.abs(mw + slope * x);
				// At rest show the local rate of change of |P|. Applying a
				// whole MW could cross zero or a nearby constraint.
				const change = perMw
					? mw === 0
						? Math.abs(slope)
						: Math.sign(mw) * slope
					: after - Math.abs(mw);
				branches.set(branch, {
					change,
					state: !perMw && rating && after > rating * (1 + LOADING_TOLERANCE) ? 'over' : undefined
				});
				scale = Math.max(scale, Math.abs(change));
			}
			for (const [bus, slope] of ranked) {
				const change = slope * x;
				buses.set(bus, change);
				scale = Math.max(scale, Math.abs(change));
			}
			return {
				caseId,
				basis: 'estimate',
				scale,
				unit: perMw ? 'MW per MW' : 'MW',
				branches,
				buses
			};
		}
	};
}

/** Draw one step at the same committed point as the response. As for
 * readResponse, check the resulting demand before calling. Unsupported
 * steps return null. The controller reuses the join across a drag. */
export function responseMarks(
	caseId: string,
	response: DemandResponse,
	solution: Pick<Solution, 'flows' | 'dispatch'>,
	step = 0
): NetworkMarks | null {
	if (demandStepFraction(response, step) >= 1) return null;
	return prepareResponse(response, solution)?.marks(caseId, step) ?? null;
}

/** Apparent power at the monitored end (only the physical terminal for
 * a three-winding leg), or the larger end if both count. DC uses |P|. */
export function flowSize(
	flow: Pick<SolutionFlow, 'mw' | 'qf' | 'pt' | 'qt' | 'loading_info'>
): number {
	const from = Math.hypot(flow.mw, flow.qf ?? 0);
	const to = flow.pt === undefined ? from : Math.hypot(flow.pt, flow.qt ?? 0);
	if (!Number.isFinite(from) || !Number.isFinite(to)) return NaN;
	const end = flow.loading_info?.limiting_end;
	return end === 'from' ? from : end === 'to' ? to : Math.max(from, to);
}

/** True when a flow is over the rating it is measured against. A stated
 * rating of zero is a limit any flow exceeds. */
export function overRating(flow: SolutionFlow): boolean {
	const info = flow.loading_info;
	return (
		assessLoading(flow, true) === 'violation' ||
		(info?.rating === 0 && info.rating_source === 'stated' && flowSize(flow) > 1e-6)
	);
}

/** One branch of a contingency: its post-contingency flow, with the study's
 * own `loading` and `loading_info.rating` (the rating set it screened
 * against), and its loading and size in the study's base case. */
export interface ContingencyReading extends BranchReading {
	branch: number;
}

/** The marks for one contingency of a study: the branches it takes out and,
 * for every branch the study reads, the post-contingency flow, its change
 * from the base case and whether it is over the rating screened against. The
 * study solves its own base case, so the marks are an operating point of
 * their own (`point`). The largest change draws at full width.
 *
 * A branch is `over` when its loading exceeds its rating. A study's reporting
 * threshold decides which rows its report lists, never this. */
export function contingencyMarks(
	caseId: string,
	contingency: {
		/** What to call the operating point: "Contingency 3". */
		label: string;
		ratingSet?: string;
		baseRatingSet?: string;
		voltages?: NetworkMarks['voltages'];
		out: Iterable<number>;
		readings: Iterable<ContingencyReading>;
		unit?: string;
	}
): NetworkMarks {
	const out = new Set(contingency.out);
	const branches = new Map<number, BranchMark>();
	let scale = 0;
	for (const { branch, flow, before, beforeSize } of contingency.readings) {
		if (
			out.has(branch) ||
			flow.branch !== branch ||
			!Number.isFinite(flow.mw) ||
			!Number.isFinite(flowSize(flow)) ||
			!Number.isFinite(flow.loading) ||
			flow.loading < 0 ||
			(beforeSize !== null && (!Number.isFinite(beforeSize) || beforeSize < 0)) ||
			(before !== null && (!Number.isFinite(before) || before < 0))
		)
			continue;
		const change = beforeSize === null ? 0 : flowSize(flow) - beforeSize;
		if (!Number.isFinite(change)) continue;
		scale = Math.max(scale, Math.abs(change));
		branches.set(branch, {
			change,
			state: overRating(flow) ? 'over' : undefined,
			reading: { flow, before, beforeSize }
		});
	}
	for (const branch of out) branches.set(branch, { change: 0, state: 'out' });
	return {
		caseId,
		basis: 'solved',
		scale,
		unit: contingency.unit ?? 'MW',
		branches,
		buses: new Map(),
		point: contingency.label,
		ratingSet: contingency.ratingSet,
		baseRatingSet: contingency.baseRatingSet,
		voltages: contingency.voltages
	};
}
