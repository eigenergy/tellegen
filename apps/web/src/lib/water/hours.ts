/** One hour solved: the dispatch cost, $/h, and the price at each bus, $/MWh. */
export interface HourSolution {
	cost: number;
	prices: ReadonlyMap<number, number>;
}

/** Solved hours kept for reuse; enough for every choice at several loads and sites. */
const CACHE_LIMIT = 4000;

/** A stable key for a set of demand changes, MW by bus. */
export function deltasKey(deltas: Record<number, number>): string {
	return Object.entries(deltas)
		.filter(([, mw]) => Math.abs(mw) > 1e-9)
		.map(([bus, mw]) => [+bus, Math.round(mw * 1e6) / 1e6] as const)
		.sort((a, b) => a[0] - b[0])
		.map(([bus, mw]) => `${bus}:${mw}`)
		.join(',');
}

/** Hourly solves remembered by hour and demand change, so a choice, load or site seen
 * before is not solved again. A solve that fails is remembered as null. */
export class HourCache {
	#entries = new Map<string, Promise<HourSolution | null>>();
	hits = 0;
	misses = 0;

	#run: (hour: number, deltas: Record<number, number>) => Promise<HourSolution | null>;

	constructor(run: (hour: number, deltas: Record<number, number>) => Promise<HourSolution | null>) {
		this.#run = run;
	}

	get(hour: number, deltas: Record<number, number>): Promise<HourSolution | null> {
		const key = `${hour}|${deltasKey(deltas)}`;
		let entry = this.#entries.get(key);
		if (entry) {
			this.hits++;
			// Most recently used last, so the oldest leave first.
			this.#entries.delete(key);
		} else {
			this.misses++;
			entry = this.#run(hour, deltas);
		}
		this.#entries.set(key, entry);
		if (this.#entries.size > CACHE_LIMIT) this.#entries.delete(this.#entries.keys().next().value!);
		return entry;
	}

	clear() {
		this.#entries.clear();
	}
}
