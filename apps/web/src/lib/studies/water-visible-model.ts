import type { Network } from '@tellegen/engine';
import type {
	PowerWaterModel,
	PowerWaterResult,
	PowerWaterScenario
} from '@tellegen/engine/power-water';

import connections from './uae-connections.json' with { type: 'json' };

export type RegionId = 'abu-dhabi';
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
	'abu-dhabi': {
		label: 'Abu Dhabi',
		gridLabel: 'MapToGrid UAE',
		dayLabel: 'Illustrative UAE summer day',
		sourceLabel: 'Modular desalination',
		contextFile: 'uae-context.json',
		sites: connections.sites,
		pumpBuses: {
			'1': connections.sites[0].bus,
			'2': connections.sites[1].bus,
			'5': connections.sites[0].bus
		},
		municipalProduction: { bus: connections.sites[0].bus, kwhPerM3: 3 }
	}
};
export function defaultSettings(_region: RegionId): Settings {
	return {
		itMw: 50,
		wetPue: 1.25,
		dryPue: 1.4,
		wue: 1.2,
		capacityM3Day: 600,
		supplyKwhM3: 4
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
export type DayProfile = { mw: number[] };
export function makeModel(
	regionId: RegionId,
	network: Network,
	moduleJson: string,
	waterInp: string,
	day: DayProfile
): PowerWaterModel {
	const region = regions[regionId];
	if (
		regionId !== 'abu-dhabi' ||
		network.id !== 'uae-osm' ||
		day.mw.length !== 24 ||
		!day.mw.every((v) => Number.isFinite(v) && v > 0)
	)
		throw new Error('Unexpected UAE summer profile.');
	const peak = Math.max(...day.mw);
	const demandBuses = network.buses.filter((b) => b.demand_mw > 0);
	const snapshotMw = demandBuses.map((b) => b.demand_mw);
	const background = {
		busIds: demandBuses.map((b) => b.id),
		snapshotMw,
		mw: day.mw.map((h) => snapshotMw.map((mw) => mw * (h / peak)))
	};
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
	const unavailableHours = rows.filter((h) => h.costUsd === null).length;
	const nonconvergedHours = rows.filter((h) => h.dispatchFailure === 'nonconvergence').length;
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
		dispatchCostUsd: unavailableHours ? null : sum((h) => h.costUsd!),
		facilityMwh: result.facilityMw * rows.length,
		supplyKwh: sum((h) => h.supplyKwh),
		infeasibleHours: unavailableHours - nonconvergedHours,
		nonconvergedHours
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
	if (base.nonconvergedHours || alt.nonconvergedHours)
		reason = 'The grid solver did not converge in every hour, so the daily cost is unknown.';
	else if (costDeltaUsd === null) reason = 'Full facility load cannot be dispatched in every hour.';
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
