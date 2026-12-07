/** A representative day: hour `h` covers local time h:00 to h+1:00. */
export interface Day {
	/** Demand each hour as a share of the case's demand; the case holds the day's peak hour.
	 * Applies to the loads `busMw` does not set. */
	demand: number[];
	/** Solar output each hour per unit of installed solar capacity. */
	solar: number[];
	/** Demand each hour at these buses, MW, in place of the case's own: `mw[hour][i]` is the
	 * demand at `busIds[i]`. */
	busMw?: { busIds: number[]; mw: number[][] };
	/** What the water system draws each hour, MW by bus, on top of the demand. */
	waterMw?: Record<number, number>[];
}

/** Total demand and the solar available in one hour, MW. */
export interface HourTotals {
	demandMw: number;
	solarMw: number;
}

interface Generator {
	energy_source?: string;
	pg: number;
	pmax: number;
	extras?: { uae?: { capacity_mw?: number } };
}
interface Load {
	bus: number;
	p: number;
	q: number;
	in_service?: boolean;
	uid?: string;
	voltage_model?: null;
	extras?: Record<string, unknown>;
}
interface Module {
	value: { data: { loads: Load[]; generators: Generator[] } };
}

/** The installed capacity of a solar generator, MW: recorded by the UAE build script, or its
 * limit when the case does not say. */
const capacity = (g: Generator) => g.extras?.uae?.capacity_mw ?? g.pmax;

/** Set the demand at `bus` to `mw`, or add `mw` to it, on its first load in service
 * (`first`), or on a new load. */
function setDemand(
	loads: Load[],
	first: Map<number, Load>,
	bus: number,
	mw: number,
	uid: string,
	add: boolean
) {
	const load = first.get(bus);
	if (!load) {
		const created = { bus, p: mw, q: 0, voltage_model: null, in_service: true, uid, extras: {} };
		loads.push(created);
		first.set(bus, created);
		return;
	}
	const p = add ? load.p + mw : mw;
	load.q = load.p > 0 ? (load.q * p) / load.p : load.q;
	load.p = p;
}

/** The case at `hour`: every load scaled to that hour's demand or set from `busMw`, the water
 * system's draw added, and every solar generator limited to what the sun allows then.
 * Returns the module JSON. */
export function hourModule(moduleJson: string, day: Day, hour: number): string {
	const module = JSON.parse(moduleJson) as Module;
	const { loads, generators } = module.value.data;
	const set = new Set(day.busMw?.busIds ?? []);
	const scale = day.demand[hour];
	for (const load of loads) {
		if (set.has(load.bus)) continue;
		load.p *= scale;
		load.q *= scale;
	}
	// Each bus's first load in service carries the day's demand; any others there go to zero.
	const first = new Map<number, Load>();
	for (const load of loads) {
		if (load.in_service === false) continue;
		if (!first.has(load.bus)) first.set(load.bus, load);
		else if (set.has(load.bus)) load.p = load.q = 0;
	}
	if (day.busMw) {
		const mw = day.busMw.mw[hour];
		day.busMw.busIds.forEach((bus, i) => setDemand(loads, first, bus, mw[i], `day-${bus}`, false));
	}
	for (const [bus, mw] of Object.entries(day.waterMw?.[hour] ?? {}))
		setDemand(loads, first, +bus, mw, `water-${bus}`, true);
	for (const g of generators) {
		if (g.energy_source !== 'solar') continue;
		g.pmax = capacity(g) * day.solar[hour];
		g.pg = Math.min(g.pg, g.pmax);
	}
	return JSON.stringify(module);
}

/** Demand and available solar in every hour of the day, MW, reading the case once. */
export function dayTotals(moduleJson: string, day: Day): HourTotals[] {
	const { loads, generators } = (JSON.parse(moduleJson) as Module).value.data;
	const set = new Set(day.busMw?.busIds ?? []);
	const demand = loads
		.filter((l) => l.in_service !== false && !set.has(l.bus))
		.reduce((sum, l) => sum + l.p, 0);
	const solar = generators
		.filter((g) => g.energy_source === 'solar')
		.reduce((sum, g) => sum + capacity(g), 0);
	const sum = (values: Iterable<number>) => [...values].reduce((a, b) => a + b, 0);
	return day.demand.map((share, hour) => ({
		demandMw:
			demand * share +
			sum(day.busMw?.mw[hour] ?? []) +
			sum(Object.values(day.waterMw?.[hour] ?? {})),
		solarMw: solar * day.solar[hour]
	}));
}

/** Demand and available solar at `hour`, MW. */
export function hourTotals(moduleJson: string, day: Day, hour: number): HourTotals {
	return dayTotals(moduleJson, day)[hour];
}
