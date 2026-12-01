import { createStudy, type BrowserStudy } from '@tellegen/engine';
import type { AppState, Controller, LocalCase } from '@tellegen/svelte';
import {
	COOLING,
	footprint,
	type Assumptions,
	type Cooling,
	type Footprint
} from './datacenter.js';
import type { SitedPlant } from './plants.js';

/** One cooling choice solved on the grid. `costPerHour` is the dispatch cost above the
 * grid without the data center; null when the grid cannot serve it. */
export interface Outcome extends Footprint {
	costPerHour: number | null;
}

/** A data center placed on the active case: its site, size and cooling, the three
 * cooling choices solved side by side, and the chosen one applied to the map. */
export class Scenario {
	site = $state<number | null>(null);
	itMw = $state(100);
	cooling = $state<Cooling>('evaporative');
	assumptions = $state<Assumptions>({
		pueEvaporative: 1.25,
		pueDry: 1.4,
		litresPerKwh: 1.8,
		kwhPerM3: 3.1
	});
	outcomes = $state.raw<Outcome[]>([]);
	comparing = $state(false);

	#local: LocalCase | null = null;
	#plants: readonly SitedPlant[] = [];
	#study: Promise<BrowserStudy> | null = null;
	#baseCost: number | null = null;
	#applied: Record<number, number> = {};
	#seq = 0;

	constructor(
		private app: AppState,
		private ctrl: Controller
	) {}

	attach(local: LocalCase, plants: readonly SitedPlant[]) {
		this.#local = local;
		this.#plants = plants;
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

	/** Solve the three cooling choices on a study of their own. */
	async compare() {
		const c = this.#local;
		const seq = ++this.#seq;
		const options = this.footprints();
		if (!c?.studyInputJson || options.length === 0) {
			this.outcomes = [];
			return;
		}
		this.comparing = true;
		try {
			this.#study ??= createStudy(c.studyInputJson, 'dcopf', { isolated: true });
			const study = await this.#study;
			this.#baseCost ??= (await study.commit(c.id, {}, {}, null)).solution.objective ?? 0;
			const solved: Outcome[] = [];
			for (const option of options) {
				if (seq !== this.#seq) return;
				let costPerHour: number | null = null;
				try {
					const { solution } = await study.commit(c.id, option.deltas, {}, null);
					if (solution.objective != null) costPerHour = solution.objective - this.#baseCost;
				} catch {
					// The grid cannot serve this choice; the row says so.
				}
				solved.push({ ...option, costPerHour });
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
		(await this.#study?.catch(() => null))?.free();
		this.#study = null;
	}
}
