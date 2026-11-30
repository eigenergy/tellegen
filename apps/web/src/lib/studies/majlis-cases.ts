import type { Network } from '@tellegen/engine';
import type {
	PowerWaterModel,
	PowerWaterResult,
	PowerWaterScenario
} from '@tellegen/engine/power-water';

export type RegionId = 'texas' | 'abu-dhabi';
export type Investment = 'wet' | 'dry' | 'supply';
export type Comparison = Record<Investment, PowerWaterResult>;
export const investments: Investment[] = ['wet', 'dry', 'supply'];
export interface Settings {
	itMw: number;
	wetPue: number;
	dryPue: number;
	wue: number;
	capacityM3Day: number;
	supplyKwhM3: number;
}
interface Region {
	label: string;
	gridLabel: string;
	dayLabel: string;
	sourceLabel: string;
	contextFile: string;
	sites: { id: string; name: string; bus: number; junction: string }[];
	pumpBuses: Record<string, number>;
	municipalProduction: { bus: number; kwhPerM3: number };
}
export const regions: Record<RegionId, Region> = {
	texas: {
		label: 'Texas',
		gridLabel: 'Texas7k',
		dayLabel: 'July 15, 2020',
		sourceLabel: 'Reclaimed water',
		contextFile: 'texas-context.json',
		sites: [
			{ id: 'austin', name: 'Austin', bus: 140089, junction: '3' },
			{ id: 'round-rock', name: 'Round Rock', bus: 140283, junction: '6' }
		],
		pumpBuses: { '1': 140088, '2': 140062, '5': 140280 },
		municipalProduction: { bus: 140088, kwhPerM3: 0.4 }
	},
	'abu-dhabi': {
		label: 'Abu Dhabi',
		gridLabel: 'MapToGrid UAE',
		dayLabel: 'Illustrative UAE summer day',
		sourceLabel: 'Modular desalination',
		contextFile: 'uae-context.json',
		sites: [
			{ id: 'abu-dhabi-city', name: 'Abu Dhabi City', bus: 2, junction: '3' },
			{ id: 'musaffah', name: 'Musaffah', bus: 8, junction: '6' }
		],
		pumpBuses: { '1': 19, '2': 20, '5': 23 },
		municipalProduction: { bus: 19, kwhPerM3: 3 }
	}
};
export function defaultSettings(region: RegionId): Settings {
	return {
		itMw: 50,
		wetPue: 1.25,
		dryPue: 1.4,
		wue: 1.2,
		capacityM3Day: 600,
		supplyKwhM3: region === 'texas' ? 0.8 : 4
	};
}
export function scenarioFor(
	option: Investment,
	region: RegionId,
	siteId: string,
	settings: Settings
): PowerWaterScenario {
	const site = regions[region].sites.find((s) => s.id === siteId);
	if (!site) throw new Error('Choose a connection in the selected region.');
	return {
		siteId,
		itMw: settings.itMw,
		pue: option === 'dry' ? settings.dryPue : settings.wetPue,
		wueLitersPerKwh: option === 'dry' ? 0 : settings.wue,
		...(option === 'supply'
			? {
					dedicatedSupply: {
						bus: site.bus,
						capacityM3Day: settings.capacityM3Day,
						kwhPerM3: settings.supplyKwhM3
					}
				}
			: {})
	};
}
export type DayProfile =
	{ date: string; caseId: string; busIds: number[]; mw: number[][] } | { mw: number[] };
export function makeModel(
	regionId: RegionId,
	network: Network,
	moduleJson: string,
	waterInp: string,
	day: DayProfile
): PowerWaterModel {
	const region = regions[regionId];
	const loads = new Map(network.buses.map((b) => [b.id, b.demand_mw]));
	let background: PowerWaterModel['background'];
	if ('busIds' in day) {
		if (
			regionId !== 'texas' ||
			network.id !== 'case7000' ||
			day.caseId !== network.id ||
			day.date !== '2020-07-15'
		)
			throw new Error('Unexpected Texas7k profile.');
		const snapshotMw = day.busIds.map((bus) => {
			const mw = loads.get(bus);
			if (mw === undefined) throw new Error('Missing Texas7k load bus ' + bus);
			return mw;
		});
		background = { busIds: day.busIds, snapshotMw, mw: day.mw };
	} else {
		if (
			regionId !== 'abu-dhabi' ||
			network.id !== 'uae-majlis' ||
			day.mw.length !== 24 ||
			!day.mw.every((v) => Number.isFinite(v) && v > 0)
		)
			throw new Error('Unexpected UAE summer profile.');
		const peak = Math.max(...day.mw);
		const demandBuses = network.buses.filter((b) => b.demand_mw > 0);
		const snapshotMw = demandBuses.map((b) => b.demand_mw);
		background = {
			busIds: demandBuses.map((b) => b.id),
			snapshotMw,
			mw: day.mw.map((h) => snapshotMw.map((mw) => mw * (h / peak)))
		};
	}
	return {
		grid: { moduleJson, snapshotDemandMw: network.buses.reduce((sum, b) => sum + b.demand_mw, 0) },
		background,
		waterInp,
		sites: region.sites,
		pumpBuses: region.pumpBuses,
		municipalProduction: region.municipalProduction
	};
}

export function summarize(result: PowerWaterResult) {
	const rows = result.hours,
		first = rows[0].scenario,
		last = rows[rows.length - 1].scenario;
	const sum = (get: (h: PowerWaterResult['hours'][number]) => number) =>
		rows.reduce((s, h) => s + get(h), 0);
	const infeasibleHours = rows.filter((h) => h.costUsd === null).length;
	return {
		municipalM3: sum((h) => h.scenario.deliveredCoolingM3),
		dedicatedM3: sum((h) => h.dedicatedM3),
		unmetCoolingM3: sum((h) =>
			Math.max(0, h.scenario.requestedCoolingM3 - h.scenario.deliveredCoolingM3)
		),
		customerShortfallM3: sum((h) =>
			Math.max(0, h.scenario.municipalRequestedM3 - h.scenario.municipalDeliveredM3)
		),
		lowPressureHours: rows.filter(
			(h) =>
				h.scenario.minimumCustomerPressureM !== null && h.scenario.minimumCustomerPressureM < 20
		).length,
		tankStartM: first.tankStartM,
		tankEndM: last.tankEndM,
		tankStartM3: first.tankStartM3,
		tankEndM3: last.tankEndM3,
		dispatchCostUsd: infeasibleHours ? null : sum((h) => h.costUsd!),
		facilityMwh: result.facilityMw * rows.length,
		supplyKwh: sum((h) => h.supplyKwh),
		infeasibleHours
	};
}
interface BreakEven {
	kind: 'unavailable' | 'savings' | 'threshold';
	value: number | null;
	costDeltaUsd: number | null;
	avoidedM3: number;
	reason: string;
}
export function breakEven(reference: PowerWaterResult, other: PowerWaterResult): BreakEven {
	const base = summarize(reference),
		alt = summarize(other);
	const avoidedM3 = base.municipalM3 - alt.municipalM3;
	const costDeltaUsd =
		base.dispatchCostUsd === null || alt.dispatchCostUsd === null
			? null
			: alt.dispatchCostUsd - base.dispatchCostUsd;
	let reason = '';
	if (costDeltaUsd === null) reason = 'Full facility load cannot be dispatched in every hour.';
	else if (reference.hours.some((h) => h.conditional) || other.hours.some((h) => h.conditional))
		reason = 'The modeled water supply cannot support full cooling in every hour.';
	else if (avoidedM3 <= 1e-6) reason = 'No municipal cooling water is displaced.';
	if (reason || costDeltaUsd === null)
		return { kind: 'unavailable', value: null, avoidedM3, costDeltaUsd, reason };
	return {
		kind: costDeltaUsd < -1e-6 ? 'savings' : 'threshold',
		value: costDeltaUsd / avoidedM3,
		avoidedM3,
		costDeltaUsd,
		reason: ''
	};
}
