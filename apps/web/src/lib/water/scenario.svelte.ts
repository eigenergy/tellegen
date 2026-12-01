import { createStudy, type BrowserStudy } from '@tellegen/engine';
import type { AppState, Controller, LocalCase } from '@tellegen/svelte';
import {
	COOLING,
	footprint,
	type Assumptions,
	type Cooling,
	type Footprint
} from './datacenter.js';
import { hourModule, type Day } from './day.js';
import type { SitedPlant } from './plants.js';

/** One cooling choice solved on the grid for each hour of the day. `costPerDay` is the
 * dispatch cost above the grid without the data center, summed over the 24 hours; null when
 * the grid cannot serve it in some hour. */
export interface Outcome extends Footprint {
	costPerDay: number | null;
}

/** A data center placed on the active case: its site, size and cooling, the three
 * cooling choices solved side by side, and the chosen one applied to the map. */
export class Scenario {
	site = $state<number | null>(null);
	itMw = $state(100);
	cooling = $state<Cooling>('evaporative');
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

	get valid() {
		const a = this.assumptions;
		return [this.itMw, a.pueEvaporative, a.pueDry, a.litresPerKwh, a.kwhPerM3].every(
			(n) => Number.isFinite(n) && n >= 0
		);
	}

	footprints(): Footprint[] {
		const site = this.site;
		if (site === null || !this.valid) return [];
		return COOLING.map(({ id }) => footprint(id, site, this.itMw, this.assumptions, this.#plants));
	}

	/** Put the chosen cooling's demand on the case the map shows, keeping any demand
	 * the viewer changed by hand. */
	apply() {
		const c = this.#local;
		if (!c) return;
		const chosen = this.footprints().find((f) => f.cooling === this.cooling);
		const next: Record<number, number> = { ...c.deltas };
		for (const [bus, mw] of Object.entries(this.#applied)) next[+bus] = (next[+bus] ?? 0) - mw;
		this.#applied = chosen?.deltas ?? {};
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

	/** Solve the three cooling choices in every hour of the day. */
	async compare() {
		const c = this.#local;
		const day = this.#day;
		const seq = ++this.#seq;
		const options = this.footprints();
		if (!c?.studyInputJson || !day || options.length === 0) {
			this.outcomes = [];
			return;
		}
		this.comparing = true;
		try {
			this.#hours ??= this.#studies(c.studyInputJson, day);
			const hours = await this.#hours;
			const solved: Outcome[] = [];
			for (const option of options) {
				let costPerDay: number | null = 0;
				for (const [hour, { study, baseCost }] of hours.entries()) {
					if (seq !== this.#seq) return;
					try {
						const { solution } = await study.commit(String(hour), option.deltas, {}, null);
						if (solution.objective == null) throw new Error('No dispatch cost');
						costPerDay += solution.objective - baseCost;
					} catch {
						// The grid cannot serve this choice in this hour; the row says so.
						costPerDay = null;
						break;
					}
				}
				solved.push({ ...option, costPerDay });
			}
			if (seq === this.#seq) this.outcomes = solved;
		} catch (error) {
			this.app.reportError(error);
		} finally {
			if (seq === this.#seq) this.comparing = false;
		}
	}

	async free() {
		this.#seq++;
		const hours = this.#hours;
		this.#hours = null;
		for (const { study } of (await hours?.catch(() => null)) ?? []) study.free();
	}
}
