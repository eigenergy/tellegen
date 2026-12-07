import { LBNL, type AssumptionRow } from '../shared/assumptions.js';

const TAMU = 'https://electricgrids.engr.tamu.edu/texas7k/';
const PGLEARN =
	'https://github.com/AI4OPT/pglearn-Texas7k/tree/03e2ec0f8bc23288c027b9783a60b149ed1c550f';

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
		label: 'Own desalination electricity, brackish groundwater',
		key: 'kwhPerM3',
		unit: 'kWh/m³',
		step: 0.1,
		source: null
	},
	{
		label: 'Recycled water electricity, treating and delivering it',
		key: 'kwhPerM3Recycled',
		unit: 'kWh/m³',
		step: 0.1,
		source: null
	},
	{
		label: 'Recycled water electricity drawn at',
		value: 'The data center’s substation',
		source: null
	},
	{
		label: 'Public water pumping',
		value: 'Extra pumping at the nearest delivery site',
		source: null
	},
	{ label: 'Grid', value: 'Texas7k, 2021 release', source: TAMU },
	{ label: 'Demand through the day', value: '15 July 2020, hourly by bus', source: PGLEARN },
	{
		label: 'Hourly results',
		value: 'Precomputed prices; Solve live re-solves each hour',
		source: null
	}
];
