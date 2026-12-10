import { createStudy, type BrowserStudy } from '@tellegen/engine';
import type { AppState, Controller, LocalCase } from '@tellegen/svelte';
import {
	centersDeltas,
	footprint,
	sumDeltas,
	type Assumptions,
	type Cooling,
	type DataCenter,
	type Footprint,
	type WaterSupply
} from './datacenter.js';
import { hourModule, type Day } from './hour.js';
import { HourCache, deltasKey, type HourSolution } from './hours.js';
import type { SitedPlant } from './plants.js';
import type { Precomputed, Region } from './region.js';
import { localSite, type WaterNetwork, type WaterSite } from './water.js';

/** The day's hours: each one's dispatch cost before any data center, and a solve of it with
 * demand changes. */
interface Hours {
	baseCost: number[];
	get(hour: number, deltas: Record<number, number>): Promise<HourSolution | null>;
}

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
	assumptions = $state<Assumptions>({} as Assumptions);
	/** The selected data center's choices, in the region's order. */
	outcomes = $state.raw<Outcome[]>([]);
	/** Each hour's prices with every data center on its chosen cooling; null for an
	 * hour not solved yet or that does not solve. */
	prices = $state.raw<(ReadonlyMap<number, number> | null)[]>([]);
	/** What all the data centers together add to the day's dispatch cost, $/day. */
	totalCostPerDay = $state<number | null>(null);
	comparing = $state(false);
	/** Solve each hour live, rather than read the precomputed prices. */
	live = $state(true);

	#local: LocalCase | null = null;
	#plants: readonly SitedPlant[] = [];
	#day = $state.raw<Day | null>(null);
	#precomputed = $state.raw<Precomputed | null>(null);
	#water = $state.raw<WaterNetwork | null>(null);
	/** The site that serves each bus, by bus. */
	/** The supply outside the network, made once a network is attached. */
	#localSite: WaterSite | null = null;
	/** One study per hour of the day, each with its base dispatch cost. */
	#hours: Promise<{ study: BrowserStudy; baseCost: number }[]> | null = null;
	#cache = new HourCache((hour, deltas) => this.#solve(hour, deltas));
	/** Each hour's prices from the precomputed results, by bus. */
	#priceMaps: Map<number, number>[] | null = null;
	#applied: Record<number, number> = {};
	#seq = 0;
	/** The last full cost of each data center's choices, by `id|cooling`. */
	#lastCost = new Map<string, number>();

	private app: AppState;
	private ctrl: Controller;
	readonly region: Region;

	constructor(app: AppState, ctrl: Controller, region: Region) {
		this.app = app;
		this.ctrl = ctrl;
		this.region = region;
		this.assumptions = { ...region.assumptions };
	}

	attach(
		local: LocalCase,
		plants: readonly SitedPlant[],
		day: Day,
		precomputed: Precomputed | null = null,
		water: WaterNetwork | null = null
	) {
		this.#local = local;
		this.#plants = plants;
		// Both days are whole-system demand, so the water system's own draw is already in them;
		// only what a data center adds for its cooling water goes on top.
		this.#day = day;
		this.#precomputed = precomputed;
		this.#water = water;
		this.#localSite = null;
		this.live = precomputed === null;
	}

	/** Whether the hourly results can come from the precomputed prices. */
	get canPrecompute() {
		return this.#precomputed !== null;
	}

	get water() {
		return this.#water;
	}

	/** The water network's delivery point for each bus, as the network's power file maps
	 * them; elsewhere the local supply, where the region has one. */
	readonly supply: WaterSupply = {
		siteOf: (bus) => {
			const water = this.#water;
			if (!water) return null;
			const site = water.siteByBus.get(bus);
			if (site) return site;
			if (!this.region.localSupply) return null;
			this.#localSite ??= localSite(water);
			return this.#localSite;
		}
	};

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
			itMw: last?.itMw ?? this.region.center.itMw,
			cooling: last?.cooling ?? this.region.center.cooling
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
		if (bus === null) {
			if (this.centers.length) this.centers = [];
			this.selectedId = null;
			return;
		}
		const { itMw } = this.region.center;
		const choice = cooling ?? this.region.center.cooling;
		const current = this.centers[0];
		this.selectedId = 1;
		if (
			this.centers.length === 1 &&
			current.id === 1 &&
			current.bus === bus &&
			current.itMw === itMw &&
			current.cooling === choice
		)
			return;
		this.centers = [{ id: 1, bus, itMw, cooling: choice }];
	}

	/** The page's opening state: one data center at the region's site with public water
	 * cooling, and the assumptions as published. */
	reset() {
		this.assumptions = { ...this.region.assumptions };
		this.centers = [{ id: 1, ...this.region.center }];
		this.selectedId = 1;
	}

	get valid() {
		const a = this.assumptions;
		return [
			...this.centers.map((c) => c.itMw),
			a.pueEvaporative,
			a.pueDry,
			a.litresPerKwh,
			a.kwhPerM3 ?? 0,
			a.kwhPerM3Treatment ?? 0,
			a.kwhPerM3Recycled
		].every((n) => Number.isFinite(n) && n >= 0);
	}

	/** Each cooling choice for the selected data center. */
	footprints(): Footprint[] {
		const center = this.selected;
		if (!center || !this.valid) return [];
		return this.region.choices.map(({ id }) =>
			footprint(id, center.bus, center.itMw, this.assumptions, this.#plants, this.supply)
		);
	}

	/** The demand every data center adds with its chosen cooling, MW by bus. */
	deltas(): Record<number, number> {
		return this.valid
			? centersDeltas(this.centers, this.assumptions, this.#plants, this.supply)
			: {};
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

	/** The day's hours, live or from the precomputed prices. */
	async #source(): Promise<Hours | null> {
		const c = this.#local;
		const day = this.#day;
		if (!c?.studyInputJson || !day) return null;
		const pre = this.#precomputed;
		if (!this.live && pre) {
			this.#priceMaps ??= pre.lmp.map(
				(prices) => new Map(pre.busIds.map((bus, i) => [bus, prices[i]]))
			);
			const maps = this.#priceMaps;
			return {
				baseCost: pre.baseCost,
				// The added demand at each bus times its price: the cost of a small change.
				get: async (hour, deltas) => {
					const prices = maps[hour];
					let cost = pre.baseCost[hour];
					for (const [bus, mw] of Object.entries(deltas)) {
						const price = prices.get(+bus);
						if (price === undefined) return null;
						cost += price * mw;
					}
					return { cost, prices };
				}
			};
		}
		this.#hours ??= this.#studies(c.studyInputJson, day);
		const hours = await this.#hours;
		return {
			baseCost: hours.map((h) => h.baseCost),
			get: (hour, deltas) => this.#cache.get(hour, deltas)
		};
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
			this.#plants,
			this.supply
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
			const hours = await this.#source();
			if (!hours) return;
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
							? hours.baseCost[hour]
							: ((await hours.get(hour, others))?.cost ?? null);
					}
					const solved = await hours.get(hour, deltas);
					if (seq !== this.#seq) return;
					const base = bases[hour];
					if (solved === null || base === null) unserved = true;
					else costPerDay += solved.cost - base;
					if (rank === 0) {
						prices[hour] = solved?.prices ?? null;
						if (total !== null)
							total = solved === null ? null : total + solved.cost - hours.baseCost[hour];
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
		if (!this.valid) return null;
		const { deltas } = footprint(cooling, bus, itMw, this.assumptions, this.#plants, this.supply);
		const hours = await this.#source();
		if (!hours) return null;
		let total = 0;
		for (let hour = 0; hour < hours.baseCost.length; hour++) {
			const solved = await hours.get(hour, deltas);
			if (solved === null) return null;
			total += solved.cost - hours.baseCost[hour];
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
