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
import { FILL_MIN, channelWidth, fillWidth } from './channels.js';
import type { RGBA } from './colors.js';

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
}

export interface BranchMark {
	/** Change in the size of the flow: positive loads the branch further. */
	change: number;
	/** `over` its rating after the change, or `out` of service in it. */
	state?: 'over' | 'out';
}

/** Purple loads a branch further and green relieves it, as the price-change
 * ramp does for buses. Both clear 3:1 on their basemap. */
const INK: Record<'light' | 'dark', { more: RGBA; less: RGBA; over: RGBA; out: RGBA }> = {
	light: {
		more: [118, 42, 131, 235],
		less: [27, 120, 55, 235],
		over: [215, 38, 30, 250],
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
const TINT_MIN = FILL_MIN + 2;
/** An empty channel is never narrower than this on screen, and its outline
 * is this thick. */
const OUT_MIN = 4;
const OUT_EDGE = 1.75;

/** Opacity of the tint on a line's channel for its share of the largest change. */
const tintAlpha = (share: number) => Math.round(70 + 150 * Math.sqrt(Math.min(1, Math.abs(share))));

/** The mark `marks` draws on a branch, or undefined when it draws none there. */
export function drawnMark(marks: NetworkMarks, branch: number): BranchMark | undefined {
	const mark = marks.branches.get(branch);
	const scale = Math.max(marks.scale, 1e-9);
	return mark && (mark.state || Math.abs(mark.change) / scale >= FAINT) ? mark : undefined;
}

/** The loading a mark leaves a rated line at: its solved loading plus the
 * mark's change as a share of the rating. */
export function loadingAfter(mark: BranchMark, loading: number, rating: number): number {
	return rating > 0 ? Math.max(0, loading + mark.change / rating) : loading;
}

type Ctors = {
	PathLayer: typeof PathLayer;
	ScatterplotLayer: typeof ScatterplotLayer;
};

/** deck.gl layers for `marks` over one network's geometry. None is pickable:
 * the lines and buses beneath keep their own hover and click.
 *
 * A marked line's channel is tinted, more strongly the larger its share of
 * the change. Inside the channel the change itself is drawn at the scale of
 * the fill: the part a line would gain or give up shows as an edge of ink
 * beside the fill, and a line pushed past its rating spills over its channel.
 * `loading` gives a branch's solved loading, `rating` its rating in force
 * (the stated rating unless the case edits it) and `scale` the channel scale
 * the map is drawing at (see channels.ts).
 *
 * The line layers keep every branch as data and give an unmarked one no
 * width, so a drag that changes the marks each frame updates widths and
 * colours without rebuilding any path. */
export function markLayers(
	{ PathLayer, ScatterplotLayer }: Ctors,
	marks: NetworkMarks,
	geometry: { branches: NetworkBranch[]; buses: NetworkBus[] },
	theme: 'light' | 'dark',
	{
		loading,
		rating = (b) => b.rate_mw,
		scale: widthScale = 1
	}: {
		loading: (branch: number) => number;
		rating?: (branch: NetworkBranch) => number;
		scale?: number;
	}
): { under: Layer[]; over: Layer[] } {
	const ink = INK[theme];
	const scale = Math.max(marks.scale, 1e-9);
	const out = geometry.branches.filter((b) => marks.branches.get(b.id)?.state === 'out');
	/** The mark drawn along a line: none for an unmarked line or one out of service. */
	const moved = (b: NetworkBranch) => {
		const mark = drawnMark(marks, b.id);
		return mark && mark.state !== 'out' ? mark : undefined;
	};
	const size = (b: NetworkBus) => Math.abs(marks.buses.get(b.id) ?? 0);
	const sources = geometry.buses
		.filter((b) => size(b) / scale >= FAINT)
		.sort((a, b) => size(b) - size(a))
		.slice(0, MOST_RINGS);
	const path = (b: NetworkBranch) => unwrapLongitudePath(b.path);
	const channel = (b: NetworkBranch) => (b.status === 1 ? channelWidth(rating(b)) : 0);
	const NONE: RGBA = [0, 0, 0, 0];
	const tone = (mark: BranchMark): RGBA =>
		mark.state === 'over' ? ink.over : mark.change >= 0 ? ink.more : ink.less;
	const outWidth = (b: NetworkBranch) => Math.max(channelWidth(rating(b)), OUT_MIN / widthScale);
	const shared = {
		getPath: path,
		wrapLongitude: true,
		widthUnits: 'pixels',
		widthScale,
		capRounded: true,
		jointRounded: true,
		pickable: false
	} as const;
	const under = [
		new PathLayer<NetworkBranch>({
			...shared,
			id: `marks-${marks.caseId}`,
			data: geometry.branches,
			getColor: (b) => {
				const mark = moved(b);
				if (!mark) return NONE;
				const [r, g, bl] = tone(mark);
				return [r, g, bl, tintAlpha(mark.change / scale)];
			},
			// A line without a channel keeps one width on screen at every scale.
			getWidth: (b) => {
				const mark = moved(b);
				return mark ? channel(b) || markWidth(mark.change / scale) / widthScale : 0;
			},
			widthMinPixels: TINT_MIN,
			updateTriggers: { getColor: [marks, theme], getWidth: [marks, rating, widthScale] }
		}),
		// The larger of a line's fill before and after the change. The network's
		// own fill draws the lesser over it, so what shows is the difference.
		new PathLayer<NetworkBranch>({
			...shared,
			id: `marks-edge-${marks.caseId}`,
			data: geometry.branches,
			getColor: (b) => {
				const mark = moved(b);
				return mark ? tone(mark) : NONE;
			},
			getWidth: (b) => {
				const mark = moved(b);
				const width = channel(b);
				if (!mark || !width) return 0;
				const solved = loading(b.id);
				const after = loadingAfter(mark, solved, rating(b));
				// A change too small to show at this scale draws no edge of its own.
				if (Math.abs(after - solved) * width * widthScale < 0.25) return 0;
				return fillWidth(width, Math.max(solved, after));
			},
			updateTriggers: {
				getColor: [marks, theme],
				getWidth: [marks, loading, rating, widthScale]
			}
		}),
		// A branch out of service is an empty channel: an outline with the ground
		// showing through, so it reads as open without relying on a colour. It
		// sits under the network's own layers, which draw no fill on it, so the
		// buses at its ends stay on top.
		new PathLayer<NetworkBranch>({
			...shared,
			id: `marks-out-${marks.caseId}`,
			data: out,
			getColor: ink.out,
			getWidth: (b) => outWidth(b) + (2 * OUT_EDGE) / widthScale,
			updateTriggers: { getColor: [theme], getWidth: [rating, widthScale] }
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

/** Solved output and response per MW of the generators at each bus. */
function generationByBus(
	response: DemandResponse,
	solution: Pick<Solution, 'dispatch'>
): Map<number, { mw: number; slope: number }> {
	const byBus = new Map<number, { mw: number; slope: number }>();
	const busOf = new Map<number, number>();
	for (const g of solution.dispatch) {
		if (g.bus === undefined) continue;
		busOf.set(g.gen, g.bus);
		const at = byBus.get(g.bus) ?? { mw: 0, slope: 0 };
		at.mw += g.mw;
		byBus.set(g.bus, at);
	}
	for (const { gen, value } of response.dispatch) {
		const bus = busOf.get(gen);
		if (bus !== undefined) byBus.get(bus)!.slope += value;
	}
	return byBus;
}

export interface ResponseReading {
	bus: number;
	/** The demand step every change is stated for, in MW: the live drag, or 1
	 * MW while nothing is being dragged. */
	step: number;
	/** True when `step` is the unit step, so changes read per MW. */
	perMw: boolean;
	/** Buses whose generators supply the step, largest first. */
	supply: { bus: number; change: number }[];
}

/** The size of a flow after a step, less its size before. */
const sizeChange = (mw: number, slope: number, step: number) =>
	Math.abs(mw + slope * step) - Math.abs(mw);

/** Read a demand response against the solution it was taken at: the `top`
 * buses whose generation supplies the step. A `step` of zero reads the
 * response per MW. */
export function readResponse(
	response: DemandResponse,
	solution: Pick<Solution, 'dispatch'>,
	step = 0,
	top = 4
): ResponseReading {
	const perMw = Math.abs(step) < 1e-9;
	const x = perMw ? 1 : step;
	const floor = 0.01 * Math.abs(x);
	const supply = [...generationByBus(response, solution)]
		.map(([bus, { slope }]) => ({ bus, change: slope * x }))
		.filter((s) => Math.abs(s.change) >= floor)
		.sort((a, b) => Math.abs(b.change) - Math.abs(a.change));
	return { bus: response.bus, step: x, perMw, supply: supply.slice(0, top) };
}

/** The marks for a demand response: every line's change in flow, the buses
 * that supply it, and the lines the step would take past a rating. With no
 * step the marks are for one megawatt, and their unit says so. */
export function responseMarks(
	caseId: string,
	response: DemandResponse,
	solution: Pick<Solution, 'flows' | 'dispatch'>,
	step = 0
): NetworkMarks {
	const x = Math.abs(step) < 1e-9 ? 1 : step;
	const solved = new Map(solution.flows.map((f) => [f.branch, f]));
	const branches = new Map<number, BranchMark>();
	for (const { branch, value } of response.flows) {
		const flow = solved.get(branch);
		if (!flow) continue;
		const rating = statedRating(flow);
		branches.set(branch, {
			change: sizeChange(flow.mw, value, x),
			state: rating && Math.abs(flow.mw + value * x) > rating * (1 + 1e-6) ? 'over' : undefined
		});
	}
	const buses = new Map<number, number>();
	for (const [bus, { slope }] of generationByBus(response, solution)) buses.set(bus, slope * x);
	// A step into congestion can move flows by many times its own size. Scale
	// to the largest change then, so widths still rank the lines.
	let scale = Math.abs(x);
	for (const mark of branches.values()) scale = Math.max(scale, Math.abs(mark.change));
	for (const change of buses.values()) scale = Math.max(scale, Math.abs(change));
	const unit = x === step ? 'MW' : 'MW per MW';
	return { caseId, basis: 'estimate', scale, unit, branches, buses };
}

/** The marks for an outage event from a re-solve: the branches taken out,
 * the change in the size of every other flow, and the branches the event
 * leaves over a rating. The largest change draws at full width. */
export function outageMarks(
	caseId: string,
	event: {
		out: Iterable<number>;
		over?: Iterable<number>;
		flows: Iterable<{ branch: number; before: number; after: number }>;
		unit?: string;
	}
): NetworkMarks {
	const out = new Set(event.out);
	const over = new Set(event.over);
	const branches = new Map<number, BranchMark>();
	let scale = 0;
	for (const { branch, before, after } of event.flows) {
		if (out.has(branch) || !Number.isFinite(before) || !Number.isFinite(after)) continue;
		const change = Math.abs(after) - Math.abs(before);
		scale = Math.max(scale, Math.abs(change));
		branches.set(branch, {
			change,
			state: over.has(branch) ? 'over' : undefined
		});
	}
	for (const branch of over)
		if (!branches.has(branch)) branches.set(branch, { change: 0, state: 'over' });
	for (const branch of out) branches.set(branch, { change: 0, state: 'out' });
	return {
		caseId,
		basis: 'solved',
		scale,
		unit: event.unit ?? 'MW',
		branches,
		buses: new Map()
	};
}
