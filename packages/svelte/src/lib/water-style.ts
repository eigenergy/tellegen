/** How water networks are drawn (experimental): link and node colours, and
 * the shown instant of a run as pressures and flows. The map and the water
 * diagram share these, so both read alike. */

import type { WaterLink, WaterNode } from '@tellegen/engine';
import { ramp, type RGBA } from './colors.js';
import { quantity } from './format.js';
import type { WaterCase } from './water.svelte.js';

/** HTML-escape text from a dropped file before it goes into a tooltip. */
const esc = (s: string) => s.replace(/[&<>"']/g, (ch) => `&#${ch.charCodeAt(0)};`);

/** A link's tooltip (deck.gl renders it as HTML): what it is, and its flow
 * (and pump power) at `c`'s shown instant when there is one. */
export function waterLinkTooltip(c: WaterCase | null, l: WaterLink): string {
	const detail =
		l.kind === 'pipe'
			? `${quantity(l.length ?? 0, 'm')} long, ${quantity((l.diameter ?? 0) * 1000, 'mm')} across`
			: l.kind === 'pump'
				? l.curve
					? `Curve ${esc(l.curve)}`
					: l.power
						? `Power ${Number(l.power)}`
						: 'Pump'
				: `${esc(l.valve ?? 'valve')}${l.setting ? ` at ${esc(l.setting)}` : ''}`;
	const shown = c ? waterShown(c) : null;
	const power = c?.step?.pump_power?.find(([id]) => id === l.id)?.[1];
	const speed = c?.step?.speeds?.find(([id]) => id === l.id)?.[1];
	const pump =
		power === undefined
			? ''
			: `<br>Power ${quantity(power / 1000, 'kW')}${speed === undefined ? '' : `, speed ${speed.toFixed(2)}`}`;
	const now = shown
		? `<br>Flow ${quantity(shown.flow(l.id) * 1000, 'L/s')}${pump}`
		: l.closed
			? '<br>Closed'
			: '';
	return `<div class="tt"><b>${esc(l.kind)} ${esc(l.id)}</b><br>${esc(l.from)}&#8201;&ndash;&#8201;${esc(l.to)}<br>${detail}${now}</div>`;
}

/** A node's tooltip: its head and pressure (or level) at the shown instant,
 * else its demand and elevation or fixed head. */
export function waterNodeTooltip(c: WaterCase | null, n: WaterNode): string {
	const head = (c ? waterShown(c) : null)?.head(n.id) ?? null;
	const title = `<b>${esc(n.kind)} ${esc(n.id)}</b>`;
	if (head !== null)
		return `<div class="tt">${title}<br>Head ${quantity(head, 'm')}<br>${n.kind === 'tank' ? 'Level' : 'Pressure'} ${quantity(head - n.elevation, 'm')}</div>`;
	const detail =
		n.kind === 'junction'
			? `Demand ${quantity(n.demand * 1000, 'L/s')}<br>Elevation ${quantity(n.elevation, 'm')}`
			: `Head ${quantity(n.fixed_head ?? n.elevation, 'm')}`;
	return `<div class="tt">${title}<br>${detail}</div>`;
}

/** The pressure ramp as a CSS gradient, for legends. */
export function pressureGradient(): string {
	const n = PRESSURE_STOPS.length - 1;
	return `linear-gradient(90deg, ${PRESSURE_STOPS.map(([r, g, b], i) => `rgb(${r} ${g} ${b}) ${(100 * i) / n}%`).join(', ')})`;
}

// Water links: pipes in a water blue, pumps and valves in distinct accents;
// a closed link fades.
export function waterLinkColor(kind: string, closed: boolean): RGBA {
	const base: RGBA =
		kind === 'pump'
			? [214, 110, 30, 235]
			: kind === 'valve'
				? [128, 72, 170, 235]
				: [42, 120, 180, 210];
	return closed ? [base[0], base[1], base[2], 70] : base;
}
// Junction pressure: red at or below zero; otherwise light to dark blue
// over the run's positive range, so the variation within a network reads.
export const NO_PRESSURE: RGBA = [215, 38, 30, 245];
export const PRESSURE_STOPS: RGBA[] = [
	[214, 234, 246, 235],
	[120, 175, 220, 240],
	[24, 70, 150, 245]
];

/** A number per run's steps array, so two runs with as many steps (a
 * stopped simulation and a schedule, say) give different style keys. */
const runIds = new WeakMap<object, number>();
let nextRunId = 0;
function runId(steps: object): number {
	let id = runIds.get(steps);
	if (id === undefined) {
		id = nextRunId++;
		runIds.set(steps, id);
	}
	return id;
}

/** Lookups into a water case's shown instant, or null without one. */
export function waterShown(c: WaterCase) {
	const step = c.step;
	const index = c.runIndex;
	const scale = c.runScale;
	if (!step || !index || !scale) return null;
	const flow = (id: string) => {
		const i = index.links.get(id);
		return i === undefined ? 0 : (step.flows[i] ?? 0);
	};
	const head = (id: string) => {
		const i = index.nodes.get(id);
		return i === undefined ? null : (step.heads[i] ?? null);
	};
	return {
		// The run, its length (the scale grows with it), and the instant.
		key: `${c.run ? runId(c.run.steps) : -1}:${c.run?.steps.length}:${c.stepIndex}`,
		flow,
		head,
		flowShare: (id: string) => (scale.maxFlow > 0 ? Math.abs(flow(id)) / scale.maxFlow : 0),
		pressure: (id: string, elevation: number) => {
			const h = head(id);
			return h === null ? null : h - elevation;
		},
		pressureColor: (id: string, elevation: number): RGBA => {
			const h = head(id);
			if (h === null) return WATER_NODE_FILL.junction!;
			const p = h - elevation;
			if (p <= 0) return NO_PRESSURE;
			const lo = Math.max(scale.minPressure, 0);
			const span = scale.maxPressure - lo;
			return ramp(PRESSURE_STOPS, span > 0 ? Math.min(1, Math.max(0, (p - lo) / span)) : 1);
		}
	};
}

export const WATER_NODE_FILL: Record<string, RGBA> = {
	junction: [190, 220, 240, 230],
	reservoir: [24, 70, 140, 240],
	tank: [30, 150, 150, 240]
};

/** Pressure zone colours: Okabe and Ito's colour-blind-safe set (without
 * its yellow, too pale on paper) and two more, cycled by zone index. */
export const ZONE_PALETTE: RGBA[] = [
	[0, 114, 178, 235],
	[230, 159, 0, 235],
	[0, 158, 115, 235],
	[204, 121, 167, 235],
	[86, 180, 233, 235],
	[213, 94, 0, 235],
	[148, 103, 189, 235],
	[140, 86, 75, 235]
];

export const zoneColor = (index: number): RGBA => ZONE_PALETTE[index % ZONE_PALETTE.length]!;
