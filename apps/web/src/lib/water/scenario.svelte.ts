import { createStudy, type BrowserStudy } from '@tellegen/engine';
import type { AppState, Controller, LocalCase } from '@tellegen/svelte';
import {
	COOLING,
	centersDeltas,
	footprint,
	sumDeltas,
	type Assumptions,
	type Cooling,
	type DataCenter,
	type Footprint
} from './datacenter.js';
import { hourModule, type Day } from './day.js';
import type { SitedPlant } from './plants.js';

/** One cooling choice solved on the grid for each hour of the day. `costPerDay` is the
 * dispatch cost above the grid with the other data centers but not this one, summed over
 * the 24 hours; null when the grid cannot serve it in some hour. */
export interface Outcome extends Footprint {
	costPerDay: number | null;
}

/** Data centers placed on the active case, each with its own size and cooling; the
 * three cooling choices solved side by side for the selected one; and the chosen
 * cooling of every data center applied to the map. */
export class Scenario {
	centers = $state<DataCenter[]>([]);
	/** The data center the panel and the cooling comparison are about. */
	selectedId = $state<number | null>(null);
	// Sources are in scripts/datasets/uae-source.json under `water.cooling`: water per site
	// kWh is Berkeley Lab's 2016 figure and reverse osmosis the World Nuclear Association's;
	// the two power ratios are editable assumptions no fetched source confirms.
	assumptions = $state<Assumptions>({
		pueEvaporative: 1.25,
		pueDry: 1.4,
		litresPerKwh: 1.8,
		kwhPerM3: 3.5
	});
	outcomes = $state.raw<Outcome[]>([]);
	comparing = $state(false);

	#local: LocalCase | null = null;
	#plants: readonly SitedPlant[] = [];
	#day: Day | null = null;
	/** One study per hour of the day, each with its base dispatch cost. */
	#hours: Promise<{ study: BrowserStudy; baseCost: number }[]> | null = null;
	#applied: Record<number, number> = {};
	#seq = 0;

	constructor(
		private app: AppState,
		private ctrl: Controller
	) {}

	attach(local: LocalCase, plants: readonly SitedPlant[], day: Day) {
		this.#local = local;
		this.#plants = plants;
		this.#day = day;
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
			itMw: last?.itMw ?? 100,
			cooling: last?.cooling ?? 'evaporative'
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

	get valid() {
		const a = this.assumptions;
		return [
			...this.centers.map((c) => c.itMw),
			a.pueEvaporative,
			a.pueDry,
			a.litresPerKwh,
			a.kwhPerM3
		].every((n) => Number.isFinite(n) && n >= 0);
	}

	/** The three cooling choices for the selected data center. */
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

	/** Solve the selected data center's three cooling choices in every hour of the day,
	 * with the other data centers on their chosen cooling. Each cost is what that choice
	 * adds to the grid with the others in place. */
	async compare() {
		const c = this.#local;
		const day = this.#day;
		const seq = ++this.#seq;
		const options = this.footprints();
		const selected = this.selectedId;
		if (!c?.studyInputJson || !day || options.length === 0) {
			this.outcomes = [];
			this.comparing = false;
			return;
		}
		const others = centersDeltas(
			this.centers.filter((d) => d.id !== selected),
			this.assumptions,
			this.#plants
		);
		this.comparing = true;
		try {
			this.#hours ??= this.#studies(c.studyInputJson, day);
			const hours = await this.#hours;
			// Each hour's cost with the other data centers alone; null where the grid cannot serve them.
			const bases: (number | null)[] = [];
			for (const [hour, { study, baseCost }] of hours.entries()) {
				if (seq !== this.#seq) return;
				if (Object.keys(others).length === 0) bases.push(baseCost);
				else bases.push(await this.#cost(study, hour, others));
			}
			const solved: Outcome[] = [];
			for (const option of options) {
				const deltas = sumDeltas([others, option.deltas]);
				let costPerDay: number | null = 0;
				for (const [hour, { study }] of hours.entries()) {
					if (seq !== this.#seq) return;
					const cost = await this.#cost(study, hour, deltas);
					const base = bases[hour];
					// The grid cannot serve this choice in this hour; the row says so.
					if (cost === null || base === null) {
						costPerDay = null;
						break;
					}
					costPerDay += cost - base;
				}
				solved.push({ ...option, costPerDay });
			}
			if (seq === this.#seq) this.outcomes = solved;
		} catch (error) {
			if (seq === this.#seq) this.outcomes = [];
			this.app.reportError(error);
		} finally {
			if (seq === this.#seq) this.comparing = false;
		}
	}

	/** The dispatch cost of one hour with `deltas`, or null when it does not solve. */
	async #cost(study: BrowserStudy, hour: number, deltas: Record<number, number>) {
		try {
			const { solution } = await study.commit(String(hour), deltas, {}, null);
			return solution.objective ?? null;
		} catch {
			return null;
		}
	}

	async free() {
		this.#seq++;
		const hours = this.#hours;
		this.#hours = null;
		for (const { study } of (await hours?.catch(() => null)) ?? []) study.free();
	}
}
