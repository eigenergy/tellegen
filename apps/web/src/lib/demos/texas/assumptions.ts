import { LBNL, type AssumptionRow } from '../shared/assumptions.js';

const TAMU = 'https://electricgrids.engr.tamu.edu/texas7k/';
const PGLEARN =
	'https://github.com/AI4OPT/pglearn-Texas7k/tree/03e2ec0f8bc23288c027b9783a60b149ed1c550f';

/** Austin Water's 2024 water conservation plan, page 24: its reclaimed water system serves
 * cooling towers, and developments within 250 feet of a main must connect. */
const RECLAIMED = 'https://services.austintexas.gov/edims/document.cfm?id=439631#page=24';

/** Electricity to draw lake water and treat it at the city's plants, kWh/m³. No public
 * per-plant figure was found, so it is an assumption. */
export const TREATMENT_KWH_PER_M3 = 0.2;

export const ASSUMPTIONS: readonly AssumptionRow[] = [
	{
		label: 'Site power per MW of computing, evaporative',
		key: 'pueEvaporative',
		unit: 'MW',
		step: 0.05,
		source: null
	},
	{
		label: 'Site power per MW of computing, air',
		key: 'pueDry',
		unit: 'MW',
		step: 0.05,
		source: null
	},
	{
		label: 'Cooling water per kWh at the site',
		key: 'litresPerKwh',
		unit: 'L',
		step: 0.1,
		source: LBNL,
		sourceLabel: '2016 US average (LBNL)'
	},
	{
		label: 'City water treatment electricity, at the plants',
		key: 'kwhPerM3Treatment',
		unit: 'kWh/m³',
		step: 0.05,
		source: null
	},
	{
		label: 'City water pumping',
		value: 'From the network day, at the delivery point that serves the site',
		source: null
	},
	{
		label: 'Outside the Austin network',
		value: 'Treated and pumped at the data center’s substation',
		source: null
	},
	{
		label: 'Reclaimed water electricity, treating and delivering it',
		key: 'kwhPerM3Recycled',
		unit: 'kWh/m³',
		step: 0.1,
		source: null
	},
	{
		label: 'Reclaimed water',
		value: 'Where it is available, drawn at the data center’s substation',
		source: RECLAIMED,
		sourceLabel: 'Austin Water 2024 plan, p. 24'
	},
	{ label: 'Grid', value: 'Texas7k, 2021 release', source: TAMU },
	{ label: 'Demand through the day', value: '15 July 2020, hourly by bus', source: PGLEARN },
	{
		label: 'Hourly results',
		value: 'Precomputed prices by default. Select “Solve live” to recalculate each hour.',
		source: null
	}
];
