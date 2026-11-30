import {
  AnalysisStatistic,
  CountType,
  DemandModel,
  FlowUnits,
  InitHydOption,
  LinkProperty,
  LinkType,
  NodeProperty,
  NodeType,
  Option,
  Project,
  TimeParameter,
  Workspace,
} from "epanet-js";

const HOUR = 3600;
const DAY = 24 * HOUR;

// OWA-EPANET 2.3 properties. epanet-js 0.9 exposes these through getNodeValue
// but its compatibility enum still ends at the 2.2 demand deficit property.
const deliveredFlow = 31 as NodeProperty;
const requestedFlow = 32 as NodeProperty;

export interface HydraulicHour {
  requestedCoolingM3: number;
  deliveredCoolingM3: number;
  municipalRequestedM3: number;
  municipalDeliveredM3: number;
  minimumPressureM: Record<string, number>;
  pumpKwh: Record<string, number>;
  tankStartM: number;
  tankEndM: number;
  tankStartM3: number;
  tankEndM3: number;
  minimumCustomerPressureM: number | null;
  /** Total forward flow from reservoirs into the network; excludes returns. */
  reservoirProductionM3: number;
  reservoirSupplyM3: number;
  storageChangeM3: number;
}

function emptyHour(): HydraulicHour {
  return {
    requestedCoolingM3: 0,
    deliveredCoolingM3: 0,
    municipalRequestedM3: 0,
    municipalDeliveredM3: 0,
    minimumPressureM: {},
    pumpKwh: {},
    tankStartM: 0,
    tankEndM: 0,
    tankStartM3: 0,
    tankEndM3: 0,
    minimumCustomerPressureM: null,
    reservoirProductionM3: 0,
    reservoirSupplyM3: 0,
    storageChangeM3: 0,
  };
}

interface Element {
  id: string;
  index: number;
}

function topology(p: Project) {
  const junctions: Element[] = [],
    reservoirs: Element[] = [],
    tanks: Element[] = [],
    pumps: Element[] = [];
  for (let index = 1; index <= p.getCount(CountType.NodeCount); index++) {
    const element = { id: p.getNodeId(index), index };
    switch (p.getNodeType(index)) {
      case NodeType.Junction:
        junctions.push(element);
        break;
      case NodeType.Reservoir:
        reservoirs.push(element);
        break;
      case NodeType.Tank:
        tanks.push(element);
        break;
    }
  }
  for (let index = 1; index <= p.getCount(CountType.LinkCount); index++) {
    if (p.getLinkType(index) === LinkType.Pump)
      pumps.push({ id: p.getLinkId(index), index });
  }
  if (tanks.length !== 1)
    throw new Error("The 24-hour study requires a single storage tank.");
  return { junctions, reservoirs, pumps, tank: tanks[0].index };
}

function integrateDay(p: Project, site: string, coolingLps: number) {
  const { junctions, reservoirs, tank, pumps } = topology(p);
  const hours = Array.from({ length: 24 }, emptyHour);
  const accuracy = p.getOption(Option.Accuracy);
  let startVolume = 0;
  p.openH();
  try {
    p.initH(InitHydOption.InitFlow);
    for (;;) {
      const time = p.runH();
      if (p.getStatistic(AnalysisStatistic.RelativeError) > accuracy) {
        throw new Error(
          `Hydraulics did not converge at simulation hour ${time / HOUR}.`,
        );
      }
      const hour = Math.floor(time / HOUR);
      if (time % HOUR === 0) {
        const volume = p.getNodeValue(tank, NodeProperty.TankVolume);
        const level =
          p.getNodeValue(tank, NodeProperty.Head) -
          p.getNodeValue(tank, NodeProperty.Elevation);
        if (hour > 0) {
          hours[hour - 1].tankEndM = level;
          hours[hour - 1].tankEndM3 = volume;
          hours[hour - 1].storageChangeM3 = volume - startVolume;
        }
        if (time === DAY) break;
        hours[hour].tankStartM = level;
        hours[hour].tankStartM3 = volume;
        startVolume = volume;
      }

      const row = hours[hour];
      let municipalRequested = 0,
        municipalDelivered = 0,
        coolingDelivered = 0;
      for (const { id, index } of junctions) {
        const pressure = p.getNodeValue(index, NodeProperty.Pressure);
        row.minimumPressureM[id] = Math.min(
          row.minimumPressureM[id] ?? Infinity,
          pressure,
        );
        const requested = p.getNodeValue(index, requestedFlow);
        const delivered = p.getNodeValue(index, deliveredFlow);
        const siteRequest = id === site ? coolingLps : 0;
        // EPANET applies one pressure-delivery fraction to all demands at a junction.
        const served =
          requested > 0 ? Math.max(0, Math.min(1, delivered / requested)) : 0;
        coolingDelivered += siteRequest * served;
        if (requested - siteRequest > 1e-8) {
          row.minimumCustomerPressureM = Math.min(
            row.minimumCustomerPressureM ?? Infinity,
            pressure,
          );
        }
        municipalRequested += requested - siteRequest;
        municipalDelivered += (requested - siteRequest) * served;
      }
      const reservoirFlows = reservoirs.map(
        (r) => -p.getNodeValue(r.index, NodeProperty.Demand),
      );
      const pumpKw = pumps.map(({ index }) =>
        p.getLinkValue(index, LinkProperty.Energy),
      );
      // nextH advances tank storage. Read flows, power and pressures before this call.
      const seconds = p.nextH();
      if (seconds <= 0 || time + seconds > (hour + 1) * HOUR) {
        throw new Error(
          `Hydraulic timestep did not reach the hourly boundary at ${time} s.`,
        );
      }
      const volumeFactor = seconds / 1000;
      row.requestedCoolingM3 += coolingLps * volumeFactor;
      row.deliveredCoolingM3 += coolingDelivered * volumeFactor;
      row.municipalRequestedM3 += municipalRequested * volumeFactor;
      row.municipalDeliveredM3 += municipalDelivered * volumeFactor;
      for (const flow of reservoirFlows) {
        row.reservoirSupplyM3 += flow * volumeFactor;
        row.reservoirProductionM3 += Math.max(0, flow) * volumeFactor;
      }
      pumps.forEach(({ id }, i) => {
        row.pumpKwh[id] = (row.pumpKwh[id] ?? 0) + (pumpKw[i] * seconds) / HOUR;
      });
    }
    return hours;
  } finally {
    p.closeH();
  }
}

/** A fresh project on each run restores tank level, pump status and time patterns. */
export async function openWaterModel(inp: string) {
  const workspace = new Workspace();
  await workspace.loadModule();
  workspace.writeFile("municipal.inp", inp);
  return (junction: string, coolingM3h: number): HydraulicHour[] => {
    const p = new Project(workspace);
    p.open("municipal.inp", "municipal.rpt", "municipal.bin");
    try {
      if (
        p.getFlowUnits() !== FlowUnits.LPS ||
        p.getDemandModel().type !== DemandModel.PDA ||
        p.getTimeParameter(TimeParameter.Duration) !== DAY
      ) {
        throw new Error(
          "Supply a 24-hour EPANET case with LPS units and pressure-driven demand.",
        );
      }
      const site = p.getNodeIndex(junction);
      if (p.getNodeType(site) !== NodeType.Junction)
        throw new Error("Cooling demand requires a hydraulic junction.");
      // Preserve the model's report times and all native hydraulic/control
      // events while also requesting an exact tank state at each hour.
      const reportStep = p.getTimeParameter(TimeParameter.ReportStep);
      const reportStart = p.getTimeParameter(TimeParameter.ReportStart);
      const divisor = (a: number, b: number): number =>
        b === 0 ? a : divisor(b, a % b);
      p.setTimeParameter(TimeParameter.ReportStart, 0);
      p.setTimeParameter(
        TimeParameter.ReportStep,
        divisor(divisor(HOUR, reportStep), reportStart),
      );
      const coolingLps = coolingM3h / 3.6;
      if (coolingLps > 0) {
        const multiplier = p.getOption(Option.DemandMult);
        if (!(multiplier > 0))
          throw new Error(
            "Cooling demand requires a positive demand multiplier.",
          );
        const used = new Set(
          Array.from({ length: p.getCount(CountType.PatCount) }, (_, i) =>
            p.getPatternId(i + 1).toUpperCase(),
          ),
        );
        let suffix = 0;
        while (used.has(`TELLEGEN_DC_${suffix}`)) suffix++;
        const flat = `TELLEGEN_DC_${suffix}`;
        p.addPattern(flat);
        p.setPattern(p.getPatternIndex(flat), [1]);
        p.addDemand(site, coolingLps / multiplier, flat, "Tellegen cooling");
      }
      return integrateDay(p, junction, coolingLps);
    } finally {
      p.close();
    }
  };
}
