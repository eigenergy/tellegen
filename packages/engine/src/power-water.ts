import { createStudy, ingestCase, type Solution } from "./index.js";
import { errorCode } from "./errors.js";
import {
  openWaterModel,
  type HydraulicHour,
} from "./power-water-hydraulics.js";
export type { HydraulicHour } from "./power-water-hydraulics.js";

export interface PowerWaterModel {
  /** A balanced MATPOWER case, priced with its original costs and branch ratings. */
  grid: Uint8Array;
  /** A 24-hour, pressure-driven EPANET input in L/s with one storage tank. */
  waterInp: string;
  sites: ReadonlyArray<{ id: string; bus: number; junction: string }>;
  /** EPANET pump ID to external MATPOWER bus ID. */
  pumpBuses: Readonly<Record<string, number>>;
}

export interface PowerWaterScenario {
  siteId: string;
  itMw: number;
  pue: number;
  /** Direct cooling water requested per kWh of IT energy. */
  wueLitersPerKwh: number;
}

export interface PowerWaterHour {
  hour: number;
  baselineLmp: number;
  /** Null when the grid cannot serve this hour at the requested facility load. */
  lmp: number | null;
  baseline: HydraulicHour;
  scenario: HydraulicHour;
  conditional: boolean;
}

export interface PowerWaterResult {
  facilityMw: number;
  coolingRequestM3h: number;
  hours: PowerWaterHour[];
  baselineTankStartM: number;
  baselineTankEndM: number;
  tankStartM: number;
  tankEndM: number;
}

interface RunOptions {
  signal?: AbortSignal;
  onProgress?: (completedHours: number) => void;
}

function prices(solution: Solution): Map<number, number> {
  if (solution.status !== "optimal")
    throw new Error(`DC OPF returned ${solution.status}.`);
  return new Map(solution.prices.map(({ bus, value }) => [bus, value]));
}

function priceAt(prices: Map<number, number>, bus: number): number {
  const value = prices.get(bus);
  if (value === undefined || !Number.isFinite(value))
    throw new Error(`No nodal price for grid bus ${bus}.`);
  return value;
}

/** Pair a hydraulic day with exact OPFs at the same electric background load.
 * Baseline pump loads are embedded in the electric snapshot. Only their hourly
 * change is sent to the grid, together with the full requested facility MW.
 */
export async function createPowerWaterStudy(input: PowerWaterModel) {
  const sites = new Map(input.sites.map((site) => [site.id, { ...site }]));
  if (sites.size === 0 || sites.size !== input.sites.length)
    throw new Error("Supply uniquely named facility sites.");
  const simulate = await openWaterModel(input.waterInp);
  const baseline = simulate(input.sites[0].junction, 0);
  const pumps = Object.entries(input.pumpBuses);
  if (
    pumps.length !== Object.keys(baseline[0].pumpKwh).length ||
    pumps.some(([pump]) => !Object.hasOwn(baseline[0].pumpKwh, pump))
  ) {
    throw new Error("Map every hydraulic pump to its electric bus.");
  }
  for (const { junction } of sites.values()) {
    if (!Object.hasOwn(baseline[0].minimumPressureM, junction))
      throw new Error(`Unknown hydraulic junction ${junction}.`);
  }
  const grid = await ingestCase(input.grid, "matpower");
  const study = await createStudy(grid.module_json, "dcopf", {
    isolated: true,
  });
  let basePrices: Map<number, number>;
  try {
    basePrices = prices(
      (await study.commit("power-water", {}, {}, null)).solution,
    );
    for (const { bus } of sites.values()) priceAt(basePrices, bus);
    for (const [, bus] of pumps) priceAt(basePrices, bus);
  } catch (error) {
    study.free();
    throw error;
  }

  let closed = false;
  async function run(
    scenario: PowerWaterScenario,
    options: RunOptions = {},
  ): Promise<PowerWaterResult> {
    if (closed) throw new Error("The power-water study has been released.");
    options.signal?.throwIfAborted();
    const site = sites.get(scenario.siteId);
    if (!site) throw new Error("Choose a site in the coupled model.");
    const { itMw, pue, wueLitersPerKwh } = scenario;
    const facilityMw = itMw * pue,
      coolingRequestM3h = itMw * wueLitersPerKwh;
    if (
      ![itMw, pue, wueLitersPerKwh, facilityMw, coolingRequestM3h].every(
        Number.isFinite,
      ) ||
      itMw < 0 ||
      pue < 1 ||
      wueLitersPerKwh < 0
    ) {
      throw new Error(
        "Use nonnegative IT load and water intensity, and PUE of at least one.",
      );
    }
    const water =
      coolingRequestM3h === 0
        ? baseline
        : simulate(site.junction, coolingRequestM3h);
    const baselineLmp = priceAt(basePrices, site.bus);
    const hours: PowerWaterHour[] = [];
    // Dry cooling and zero load often produce the identical OPF all day.
    // Reuse only bit-identical absolute edit sets for this site and run.
    const solved = new Map<string, number | null>([["{}", baselineLmp]]);
    for (const [hour, row] of water.entries()) {
      options.signal?.throwIfAborted();
      if (closed) throw new Error("The power-water study has been released.");
      const edits: Record<string, number> = {};
      if (facilityMw !== 0) edits[site.bus] = facilityMw;
      for (const [pump, bus] of pumps) {
        const deltaMw =
          (row.pumpKwh[pump] - baseline[hour].pumpKwh[pump]) / 1000;
        if (deltaMw !== 0) edits[bus] = (edits[bus] ?? 0) + deltaMw;
      }
      const key = JSON.stringify(edits);
      let lmp = solved.get(key);
      if (lmp === undefined) {
        // Cancelling a BrowserStudy.commit terminates its worker. Finish the
        // in-flight hour and observe cancellation before publishing its result.
        try {
          const solvedHour = await study.commit("power-water", edits, {}, null);
          lmp = priceAt(prices(solvedHour.solution), site.bus);
        } catch (error) {
          if (errorCode(error) !== "infeasible") throw error;
          lmp = null;
        }
        options.signal?.throwIfAborted();
        solved.set(key, lmp);
      }
      const shortfall = row.requestedCoolingM3 - row.deliveredCoolingM3;
      hours.push({
        hour,
        lmp,
        baselineLmp,
        baseline: structuredClone(baseline[hour]),
        scenario: structuredClone(row),
        conditional: shortfall > Math.max(1e-5, row.requestedCoolingM3 * 1e-6),
      });
      options.onProgress?.(hour + 1);
    }
    return {
      facilityMw,
      coolingRequestM3h,
      hours,
      baselineTankStartM: baseline[0].tankStartM,
      baselineTankEndM: baseline[23].tankEndM,
      tankStartM: water[0].tankStartM,
      tankEndM: water[23].tankEndM,
    };
  }
  return {
    run,
    free() {
      if (!closed) {
        closed = true;
        study.free();
      }
    },
  };
}
