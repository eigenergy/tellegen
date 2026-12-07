import { createStudy, type BrowserStudy } from '@tellegen/engine';
import type { AppState, Controller, LocalCase } from '@tellegen/svelte';
import {
	COOLING,
	DEFAULT_ASSUMPTIONS,
	DEFAULT_CENTER,
	centersDeltas,
	footprint,
	sumDeltas,
	type Assumptions,
	type Cooling,
	type DataCenter,
	type Footprint
} from './datacenter.js';
import { hourModule, type Day } from './hour.js';
import { HourCache, deltasKey, type HourSolution } from './hours.js';
import type { SitedPlant } from './plants.js';

/** One cooling choice solved on the grid for each hour of the day. `costPerDay` is the
 * dispatch cost above the grid with the other data centers but not this one, summed over
 * the 24 hours: null until every hour is solved, and when the grid cannot serve it in
 * some hour (`unserved`). */
export interface Outcome extends Footprint {
	costPerDay: number | null;
	/** Hours solved so far. */
	hours: number;
	unserved: boolean;
	/** The last full cost of this choice for this data center, shown while a new one is solved. */
	previous: number | null;
	/** The data center it is for. */
	centerId: number;
}

/** Data centers placed on the active case, each with its own size and cooling; every
 * cooling choice solved over the day for the selected one, the chosen one first; and the
 * chosen cooling of every data center applied to the map. */
export class Scenario {
	centers = $state<DataCenter[]>([]);
	/** The data center the panel and the cooling comparison are about. */
	selectedId = $state<number | null>(null);
	// Sources are in scripts/datasets/uae-source.json under `water.cooling`.
	assumptions = $state<Assumptions>({ ...DEFAULT_ASSUMPTIONS });
	/** The selected data center's choices, in `COOLING` order. */
	outcomes = $state.raw<Outcome[]>([]);
	/** Each hour's prices with every data center on its chosen cooling; null for an
	 * hour not solved yet or that does not solve. */
	prices = $state.raw<(ReadonlyMap<number, number> | null)[]>([]);
	/** What all the data centers together add to the day's dispatch cost, $/day. */
	totalCostPerDay = $state<number | null>(null);
	comparing = $state(false);

	#local: LocalCase | null = null;
	#plants: readonly SitedPlant[] = [];
	#day: Day | null = null;
	/** One study per hour of the day, each with its base dispatch cost. */
	#hours: Promise<{ study: BrowserStudy; baseCost: number }[]> | null = null;
	#cache = new HourCache((hour, deltas) => this.#solve(hour, deltas));
	#applied: Record<number, number> = {};
	#seq = 0;
	/** The last full cost of each data center's choices, by `id|cooling`. */
	#lastCost = new Map<string, number>();

	private app: AppState;
	private ctrl: Controller;

	constructor(app: AppState, ctrl: Controller) {
		this.app = app;
		this.ctrl = ctrl;
	}

	attach(local: LocalCase, plants: readonly SitedPlant[], day: Day) {
		this.#local = local;
		this.#plants = plants;
		this.#day = day;
	}

	get plants() {
		return this.#plants;
	}

	get day() {
		return this.#day;
	}

	get selected(): DataCenter | null {
		return this.centers.find((c) => c.id === this.selectedId) ?? null;
	}

	/** Place a data center at `bus` with the last one's size and cooling, and select it. */
	add(bus: number): DataCenter {
		const last = this.centers.at(-1);
		this.centers.push({
			id: Math.max(0, ...this.centers.map((c) => c.id)) + 1,
			bus,
			itMw: last?.itMw ?? DEFAULT_CENTER.itMw,
			cooling: last?.cooling ?? DEFAULT_CENTER.cooling
		});
		const center = this.centers.at(-1)!;
		this.selectedId = center.id;
		return center;
	}

	/** Remove a data center; the selection moves to the last one left. */
	remove(id: number) {
		this.centers = this.centers.filter((c) => c.id !== id);
		if (this.selectedId === id) this.selectedId = this.centers.at(-1)?.id ?? null;
	}

	/** Replace the list with one data center at `bus`, or none. */
	only(bus: number | null, cooling?: Cooling) {
		this.centers = [];
		this.selectedId = null;
		if (bus === null) return;
		const center = this.add(bus);
		if (cooling) center.cooling = cooling;
	}

	/** The page's opening state: one data center on Abu Dhabi island with public water
	 * cooling, and the assumptions as published. */
	reset() {
		this.assumptions = { ...DEFAULT_ASSUMPTIONS };
		this.centers = [{ id: 1, ...DEFAULT_CENTER }];
		this.selectedId = 1;
	}

	get valid() {
		const a = this.assumptions;
		return [
			...this.centers.map((c) => c.itMw),
			a.pueEvaporative,
			a.pueDry,
			a.litresPerKwh,
			a.kwhPerM3,
			a.kwhPerM3Recycled
		].every((n) => Number.isFinite(n) && n >= 0);
	}

	/** Each cooling choice for the selected data center. */
	footprints(): Footprint[] {
		const center = this.selected;
		if (!center || !this.valid) return [];
		return COOLING.map(({ id }) =>
			footprint(id, center.bus, center.itMw, this.assumptions, this.#plants)
		);
	}

	/** The demand every data center adds with its chosen cooling, MW by bus. */
	deltas(): Record<number, number> {
		return this.valid ? centersDeltas(this.centers, this.assumptions, this.#plants) : {};
	}

	/** Put every data center's chosen cooling on the case the map shows, keeping any
	 * demand the viewer changed by hand. */
	apply() {
		const c = this.#local;
		if (!c) return;
		const next: Record<number, number> = { ...c.deltas };
		for (const [bus, mw] of Object.entries(this.#applied)) next[+bus] = (next[+bus] ?? 0) - mw;
		this.#applied = this.deltas();
		for (const [bus, mw] of Object.entries(this.#applied)) next[+bus] = (next[+bus] ?? 0) + mw;
		for (const bus of Object.keys(next)) if (Math.abs(next[+bus]) < 1e-6) delete next[+bus];
		c.deltas = next;
		this.ctrl.bumpRevision(c);
		this.ctrl.runSolve(c, this.ctrl.selectionTarget);
	}

	/** The 24 hourly studies: each hour's demand and solar on the case's network. */
	async #studies(moduleJson: string, day: Day) {
		const hours = [];
		for (let hour = 0; hour < day.demand.length; hour++) {
			const study = await createStudy(hourModule(moduleJson, day, hour), 'dcopf');
			const { solution } = await study.commit(String(hour), {}, {}, null);
			hours.push({ study, baseCost: solution.objective ?? 0 });
		}
		return hours;
	}

	/** One hour with `deltas`, or null when it does not solve. */
	async #solve(hour: number, deltas: Record<number, number>): Promise<HourSolution | null> {
		const { study } = (await this.#hours!)[hour];
		try {
			const { solution } = await study.commit(String(hour), deltas, {}, null);
			if (solution.objective == null) return null;
			return {
				cost: solution.objective,
				prices: new Map((solution.prices ?? []).map((p) => [p.bus, p.value]))
			};
		} catch {
			return null;
		}
	}

	/** Solve the selected data center's cooling choices in every hour of the day, with the
	 * other data centers on their chosen cooling: the chosen one first, so its results and
	 * prices come in first, then the others. Each cost is what that choice adds to the grid
	 * with the others in place. Hours already solved come from the cache, and a newer call
	 * stops this one between hours. */
	async compare() {
		const c = this.#local;
		const day = this.#day;
		const seq = ++this.#seq;
		const options = this.footprints();
		const center = this.selected;
		if (!c?.studyInputJson || !day || !center || options.length === 0) {
			this.outcomes = [];
			this.prices = [];
			this.totalCostPerDay = null;
			this.comparing = false;
			return;
		}
		const others = centersDeltas(
			this.centers.filter((d) => d.id !== center.id),
			this.assumptions,
			this.#plants
		);
		const alone = Object.keys(others).length === 0;
		const count = day.demand.length;
		const order = [
			...options.filter((o) => o.cooling === center.cooling),
			...options.filter((o) => o.cooling !== center.cooling)
		];
		const lastKey = (cooling: Cooling) => `${center.id}|${cooling}`;
		let outcomes: Outcome[] = options.map((o) => ({
			...o,
			costPerDay: null,
			hours: 0,
			unserved: false,
			previous: this.#lastCost.get(lastKey(o.cooling)) ?? null,
			centerId: center.id
		}));
		const prices: (ReadonlyMap<number, number> | null)[] = Array(count).fill(null);
		const publish = () => {
			if (seq !== this.#seq) return;
			this.outcomes = outcomes;
		};
		this.comparing = true;
		this.totalCostPerDay = null;
		publish();
		try {
			this.#hours ??= this.#studies(c.studyInputJson, day);
			const hours = await this.#hours;
			// Each hour's cost with the other data centers alone; null where the grid cannot serve them.
			const bases: (number | null)[] = [];
			let total: number | null = 0;
			for (const [rank, option] of order.entries()) {
				const deltas = sumDeltas([others, option.deltas]);
				let costPerDay = 0;
				let unserved = false;
				for (let hour = 0; hour < count; hour++) {
					if (seq !== this.#seq) return;
					if (rank === 0) {
						bases[hour] = alone
							? hours[hour].baseCost
							: ((await this.#cache.get(hour, others))?.cost ?? null);
					}
					const solved = await this.#cache.get(hour, deltas);
					if (seq !== this.#seq) return;
					const base = bases[hour];
					if (solved === null || base === null) unserved = true;
					else costPerDay += solved.cost - base;
					if (rank === 0) {
						prices[hour] = solved?.prices ?? null;
						if (total !== null)
							total = solved === null ? null : total + solved.cost - hours[hour].baseCost;
					}
					const done = hour + 1;
					if (done === count && !unserved) this.#lastCost.set(lastKey(option.cooling), costPerDay);
					outcomes = outcomes.map((o) =>
						o.cooling === option.cooling
							? {
									...o,
									hours: done,
									unserved,
									costPerDay: done === count && !unserved ? costPerDay : null
								}
							: o
					);
					// The chosen choice reports each hour as it arrives; the others once each is done.
					if (rank === 0 || done === count) publish();
				}
				if (rank === 0 && seq === this.#seq) {
					this.prices = [...prices];
					this.totalCostPerDay = total;
				}
			}
		} catch (error) {
			if (seq === this.#seq) this.outcomes = [];
			this.app.reportError(error);
		} finally {
			if (seq === this.#seq) this.comparing = false;
		}
	}

	/** What one data center alone, `itMw` of computing at `bus` with `cooling`, adds to
	 * the day's dispatch cost, $/day: summed over the 24 hourly solves. Null when some
	 * hour cannot serve it or the case is not attached. Hours already solved come from
	 * the cache. */
	async dayCost(bus: number, cooling: Cooling, itMw: number): Promise<number | null> {
		const c = this.#local;
		const day = this.#day;
		if (!c?.studyInputJson || !day || !this.valid) return null;
		const { deltas } = footprint(cooling, bus, itMw, this.assumptions, this.#plants);
		this.#hours ??= this.#studies(c.studyInputJson, day);
		const hours = await this.#hours;
		let total = 0;
		for (let hour = 0; hour < hours.length; hour++) {
			const solved = await this.#cache.get(hour, deltas);
			if (solved === null) return null;
			total += solved.cost - hours[hour].baseCost;
		}
		return total;
	}

	/** A newer change is on its way: stop the comparison in progress, whose later hours
	 * are not solved, and show the costs as pending until the next one. */
	wait() {
		this.#seq++;
		this.comparing = true;
	}

	/** Each choice for the selected data center as its inputs stand now: electricity and
	 * water at once, and the cost from the last comparison of the same demand, or pending
	 * with the last full cost to show meanwhile. */
	current(): Outcome[] {
		const center = this.selected;
		if (!center) return [];
		return this.footprints().map((f) => {
			const o = this.outcomes.find((x) => x.cooling === f.cooling && x.centerId === center.id);
			if (o && deltasKey(o.deltas) === deltasKey(f.deltas)) return { ...o, ...f };
			return {
				...f,
				costPerDay: null,
				hours: 0,
				unserved: false,
				previous: o ? (o.costPerDay ?? o.previous) : null,
				centerId: center.id
			};
		});
	}

	async free() {
		this.#seq++;
		this.#cache.clear();
		const hours = this.#hours;
		this.#hours = null;
		for (const { study } of (await hours?.catch(() => null)) ?? []) study.free();
	}
}
