import type { Assumptions } from './datacenter.js';

/** One figure the demo rests on: its value, the control that changes it where there is
 * one, and where it is published. `source` is null for an assumption no source confirms.
 * Every URL here is recorded with its quoted text in scripts/datasets/uae-source.json. */
export interface AssumptionRow {
	label: string;
	/** The value as shown, for a figure with no control. */
	value?: string;
	/** The assumption a control edits. */
	key?: keyof Assumptions;
	unit?: string;
	step?: number;
	source: string | null;
	/** What the source's figure is, shown as the link's text in place of "Source". */
	sourceLabel?: string;
}

const LBNL = 'https://escholarship.org/content/qt84p772fc/qt84p772fc.pdf#page=38';
const WNA =
	'https://world-nuclear.org/information-library/non-power-nuclear-applications/industry/nuclear-desalination';
const AGEDI = 'https://leap.sei.org/documents/TechnicalReportUAEWaterEnergyNexus.pdf#page=63';
const EMPOWER =
	'https://feeds.dfm.ae/documents/2025/Mar/20/d98a79a2-428a-4269-a2d1-5433ab3b8d2a/EMPOWER%20PR%20E%2020.03.2.pdf';
const EIA = 'https://www.eia.gov/electricity/annual/html/epa_08_02.html';
const UAE_PEAK =
	'https://u.ae/en/information-and-services/environment-and-energy/water-and-energy/electricity';
const EWEC_DAY =
	'https://ewec.ae/uploads/mediakit/0.91096900%201756961868/Statistical%20Report%202024.pdf#page=19';
const PVGIS =
	'https://re.jrc.ec.europa.eu/api/v5_3/seriescalc?lat=24.14&lon=54.52&startyear=2023&endyear=2023&pvcalculation=1&peakpower=1&loss=14&optimalangles=1&outputformat=json';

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
		label: 'Own desalination electricity',
		key: 'kwhPerM3',
		unit: 'kWh/m³',
		step: 0.1,
		source: WNA
	},
	{
		label: 'Recycled water electricity, treating and delivering it',
		key: 'kwhPerM3Recycled',
		unit: 'kWh/m³',
		step: 0.1,
		source: AGEDI
	},
	{
		label: 'Recycled water electricity drawn at',
		value: 'The data center’s substation',
		source: null
	},
	{ label: 'Recycled water available at the site', value: 'Not modelled', source: null },
	{
		label: 'Recycled water in UAE district cooling',
		value: '8.3% of Empower’s cooling water in 2024',
		source: EMPOWER
	},
	{
		label: 'Public plant electricity, reverse osmosis and MSF',
		value: '3.5 kWh/m³',
		source: WNA
	},
	{ label: 'Public plant electricity, MED', value: '1.5 kWh/m³', source: WNA },
	{ label: 'Public water shared among plants', value: 'By capacity', source: null },
	{ label: 'Gas plant heat rates', value: '7,535 to 10,975 Btu/kWh', source: EIA },
	{ label: 'Gas price', value: '$5 per MMBtu', source: null },
	{ label: 'Jebel Ali and Al Aweer heat rate', value: 'Midpoint, 8,914 Btu/kWh', source: null },
	{ label: 'Nuclear running cost', value: '$10/MWh', source: null },
	{ label: 'Peak demand', value: '28,658 MW', source: UAE_PEAK },
	{ label: 'Demand through the day', value: 'August average', source: EWEC_DAY },
	{ label: 'Solar through the day', value: 'Hourly, August', source: PVGIS },
	{
		label: 'Links and transformers added to bridge gaps in the map',
		value: 'Rating doubled, so only mapped lines limit flows',
		source: null
	}
];
