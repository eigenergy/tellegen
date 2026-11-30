import { createStudy, ingestCase, type Solution } from "./index.js";
import { errorCode } from "./errors.js";
import {
  openWaterModel,
  type HydraulicHour,
} from "./power-water-hydraulics.js";
export type { HydraulicHour } from "./power-water-hydraulics.js";

export interface PowerWaterModel {
  /** MATPOWER input, or the same prepared PowerIO module used by the Tellegen case API. */
  grid: Uint8Array | { moduleJson: string; snapshotDemandMw: number };
  /** Hourly absolute bus withdrawals, in MW, replacing the corresponding snapshot loads. */
  background?: { busIds: number[]; snapshotMw: number[]; mw: number[][] };
  /** A 24-hour, pressure-driven EPANET input in L/s with one storage tank. */
  waterInp: string;
  sites: ReadonlyArray<{ id: string; bus: number; junction: string }>;
  /** Incremental electricity for treatment of water leaving municipal reservoirs. */
  municipalProduction?: { bus: number; kwhPerM3: number };
  /** EPANET pump ID to external MATPOWER bus ID. */
  pumpBuses: Readonly<Record<string, number>>;
}

export interface PowerWaterScenario {
  siteId: string;
  itMw: number;
  pue: number;
  /** Direct cooling water requested per kWh of IT energy. */
  wueLitersPerKwh: number;
  /** Separate product-water connection delivering directly to facility cooling. */
  dedicatedSupply?: { bus: number; capacityM3Day: number; kwhPerM3: number };
}

export interface PowerWaterHour {
  hour: number;
  backgroundDemandMw: number;
  /** Exact nodal prices in the order of PowerWaterResult.busIds. */
  baselinePrices: Float64Array;
  prices: Float64Array | null;
  dedicatedM3: number;
  supplyKwh: number;
  municipalProductionDeltaKwh: number;
  baselineCostUsd: number;
  /** Hourly total grid production cost at full facility load. */
  costUsd: number | null;
  baselineLmp: number;
  /** Null when no scenario price is available at the requested facility load. */
  lmp: number | null;
  /** Why the scenario has no price. Older saved studies only recorded proven infeasibility. */
  dispatchFailure?: "infeasible" | "nonconvergence";
  baseline: HydraulicHour;
  scenario: HydraulicHour;
  conditional: boolean;
}

export interface PowerWaterResult {
  busIds: number[];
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
  onHour?: (row: PowerWaterHour, busIds: number[]) => void;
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

interface Dispatch {
  prices: Float64Array;
  costUsd: number;
}

function dispatch(
  solution: Solution,
  nodal: Map<number, number>,
  busIds: number[],
): Dispatch {
  if (
    solution.objective_kind !== "cost" ||
    solution.objective === null ||
    !Number.isFinite(solution.objective)
  )
    throw new Error(
      "The grid must provide a finite generation-cost objective for DC OPF.",
    );
  return {
    prices: Float64Array.from(busIds, (bus) => priceAt(nodal, bus)),
    costUsd: solution.objective,
  };
}

function electricDay(
  profile: PowerWaterModel["background"],
  snapshotMw: number,
  buses: Map<number, number>,
) {
  if (!profile) {
    const hour = { edits: {} as Record<string, number>, demand: snapshotMw };
    return Array(24).fill(hour) as (typeof hour)[];
  }
  const { busIds, snapshotMw: base, mw } = profile;
  if (
    busIds.length !== base.length ||
    new Set(busIds).size !== busIds.length ||
    busIds.some((id) => !buses.has(id)) ||
    !base.every(Number.isFinite) ||
    mw.length !== 24
  ) {
    throw new Error(
      "Hourly demand must cover 24 hours and identify distinct buses in this grid.",
    );
  }
  return mw.map((row) => {
    if (
      row.length !== base.length ||
      !row.every((v) => Number.isFinite(v) && v >= 0)
    ) {
      throw new Error(
        "Every hourly bus withdrawal must be finite and nonnegative.",
      );
    }
    const edits: Record<string, number> = {};
    let demand = snapshotMw;
    for (let i = 0; i < row.length; i++) {
      const delta = row[i] - base[i];
      if (delta !== 0) edits[busIds[i]] = delta;
      demand += delta;
    }
    return { edits, demand };
  });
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
  const grid =
    input.grid instanceof Uint8Array
      ? await ingestCase(input.grid, "matpower").then((g) => ({
          moduleJson: g.module_json,
          snapshotDemandMw: g.load_mw,
        }))
      : input.grid;
  const production = input.municipalProduction;
  if (
    production &&
    !(Number.isFinite(production.kwhPerM3) && production.kwhPerM3 >= 0)
  )
    throw new Error(
      "Municipal treatment energy must be finite and nonnegative.",
    );
  const study = await createStudy(grid.moduleJson, "dcopf", { isolated: true });
  const initialized = await (async () => {
    try {
      const solution = (await study.commit("power-water", {}, {}, null))
        .solution;
      const snapshot = prices(solution);
      if (production) priceAt(snapshot, production.bus);
      for (const { bus } of sites.values()) priceAt(snapshot, bus);
      for (const [, bus] of pumps) priceAt(snapshot, bus);
      const busIds = [...snapshot.keys()];
      const day = electricDay(
        input.background,
        grid.snapshotDemandMw,
        snapshot,
      );
      return {
        busIds,
        day,
        snapshot: dispatch(solution, snapshot, busIds),
      };
    } catch (error) {
      study.free();
      throw error;
    }
  })();
  const { busIds, day } = initialized;
  const baselines = new Map<(typeof day)[number], Dispatch>();
  async function solve(edits: Record<string, number>) {
    const solution = (await study.commit("power-water", edits, {}, null))
      .solution;
    return dispatch(solution, prices(solution), busIds);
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
    const supply = scenario.dedicatedSupply;
    if (
      supply &&
      (!busIds.includes(supply.bus) ||
        ![supply.capacityM3Day, supply.kwhPerM3].every(
          (v) => Number.isFinite(v) && v >= 0,
        ))
    )
      throw new Error(
        "Dedicated supply needs a grid bus and nonnegative capacity and energy use.",
      );
    const dedicatedM3 = Math.min(
      coolingRequestM3h,
      (supply?.capacityM3Day ?? 0) / 24,
    );
    const supplyKwh = dedicatedM3 * (supply?.kwhPerM3 ?? 0);
    const municipalCoolingM3h = coolingRequestM3h - dedicatedM3;
    const water =
      municipalCoolingM3h === 0
        ? baseline
        : simulate(site.junction, municipalCoolingM3h);
    const siteIndex = busIds.indexOf(site.bus);
    const hours: PowerWaterHour[] = [];
    const solved = new Map<
      string,
      Dispatch | NonNullable<PowerWaterHour["dispatchFailure"]>
    >();
    for (const [hour, row] of water.entries()) {
      options.signal?.throwIfAborted();
      if (closed) throw new Error("The power-water study has been released.");
      const background = day[hour];
      let base = baselines.get(background);
      if (!base) {
        base = Object.keys(background.edits).length
          ? await solve(background.edits)
          : initialized.snapshot;
        baselines.set(background, base);
      }
      options.signal?.throwIfAborted();
      const additional: Record<string, number> = {};
      if (facilityMw !== 0) additional[site.bus] = facilityMw;
      for (const [pump, bus] of pumps) {
        const delta = (row.pumpKwh[pump] - baseline[hour].pumpKwh[pump]) / 1000;
        if (delta !== 0) additional[bus] = (additional[bus] ?? 0) + delta;
      }
      const municipalProductionDeltaKwh =
        (row.reservoirProductionM3 - baseline[hour].reservoirProductionM3) *
        (production?.kwhPerM3 ?? 0);
      if (production && municipalProductionDeltaKwh !== 0)
        additional[production.bus] =
          (additional[production.bus] ?? 0) +
          municipalProductionDeltaKwh / 1000;
      if (supply && supplyKwh !== 0)
        additional[supply.bus] =
          (additional[supply.bus] ?? 0) + supplyKwh / 1000;
      const key = JSON.stringify([input.background ? hour : null, additional]);
      let outcome = solved.get(key);
      if (outcome === undefined) {
        outcome = base;
        if (Object.keys(additional).length) {
          const edits = { ...background.edits };
          for (const [bus, delta] of Object.entries(additional))
            edits[bus] = (edits[bus] ?? 0) + delta;
          try {
            outcome = await solve(edits);
          } catch (error) {
            const code = errorCode(error);
            if (code === "infeasible") outcome = "infeasible";
            else if (code === "not_converged") outcome = "nonconvergence";
            else throw error;
          }
        }
        solved.set(key, outcome);
      }
      const scenarioDispatch = typeof outcome === "string" ? null : outcome;
      // Aborting a commit terminates its worker. Finish that solve, then withhold the obsolete row.
      options.signal?.throwIfAborted();
      const shortfall = row.requestedCoolingM3 - row.deliveredCoolingM3;
      const entry = {
        hour,
        backgroundDemandMw: background.demand,
        dedicatedM3,
        supplyKwh,
        municipalProductionDeltaKwh,
        baselineCostUsd: base.costUsd,
        costUsd: scenarioDispatch?.costUsd ?? null,
        baselinePrices: base.prices.slice(),
        prices: scenarioDispatch?.prices.slice() ?? null,
        baselineLmp: base.prices[siteIndex],
        lmp: scenarioDispatch?.prices[siteIndex] ?? null,
        ...(typeof outcome === "string" ? { dispatchFailure: outcome } : {}),
        baseline: structuredClone(baseline[hour]),
        scenario: structuredClone(row),
        conditional: shortfall > Math.max(1e-5, row.requestedCoolingM3 * 1e-6),
      };
      hours.push(entry);
      options.onHour?.(entry, busIds.slice());
      options.onProgress?.(hour + 1);
    }
    return {
      busIds: busIds.slice(),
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
