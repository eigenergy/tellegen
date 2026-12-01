/** A representative day for the UAE case, read from `examples/uae/day.json`. Hour `h`
 * covers local time h:00 to h+1:00 (Gulf Standard Time). */
export interface Day {
	/** Demand each hour as a share of the case's demand; the case holds the day's peak hour. */
	demand: number[];
	/** Solar output each hour per unit of installed solar capacity. */
	solar: number[];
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
	p: number;
	q: number;
	in_service?: boolean;
}
interface Module {
	value: { data: { loads: Load[]; generators: Generator[] } };
}

export async function loadDay(root = '/examples/uae/'): Promise<Day> {
	const response = await fetch(root + 'day.json');
	if (!response.ok) throw new Error(`Could not load day.json (HTTP ${response.status}).`);
	const { demand, solar } = await response.json();
	return { demand, solar };
}

/** The installed capacity of a solar generator, MW: recorded by the UAE build script, or its
 * limit when the case does not say. */
const capacity = (g: Generator) => g.extras?.uae?.capacity_mw ?? g.pmax;

/** The case at `hour`: every load scaled to that hour's demand, and every solar generator
 * limited to what the sun allows then. Returns the module JSON. */
export function hourModule(moduleJson: string, day: Day, hour: number): string {
	const module = JSON.parse(moduleJson) as Module;
	const { loads, generators } = module.value.data;
	const scale = day.demand[hour];
	for (const load of loads) {
		load.p *= scale;
		load.q *= scale;
	}
	for (const g of generators) {
		if (g.energy_source !== 'solar') continue;
		g.pmax = capacity(g) * day.solar[hour];
		g.pg = Math.min(g.pg, g.pmax);
	}
	return JSON.stringify(module);
}

/** Demand and available solar at `hour`, MW. */
export function hourTotals(moduleJson: string, day: Day, hour: number): HourTotals {
	const { loads, generators } = (JSON.parse(moduleJson) as Module).value.data;
	return {
		demandMw:
			loads.filter((l) => l.in_service !== false).reduce((sum, l) => sum + l.p, 0) *
			day.demand[hour],
		solarMw: generators
			.filter((g) => g.energy_source === 'solar')
			.reduce((sum, g) => sum + capacity(g) * day.solar[hour], 0)
	};
}

/** Demand and available solar in every hour of the day, MW, reading the case once. */
export function dayTotals(moduleJson: string, day: Day): HourTotals[] {
	const { loads, generators } = (JSON.parse(moduleJson) as Module).value.data;
	const demand = loads.filter((l) => l.in_service !== false).reduce((sum, l) => sum + l.p, 0);
	const solar = generators
		.filter((g) => g.energy_source === 'solar')
		.reduce((sum, g) => sum + capacity(g), 0);
	return day.demand.map((share, hour) => ({
		demandMw: demand * share,
		solarMw: solar * day.solar[hour]
	}));
}
