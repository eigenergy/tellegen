import { TEXAS_TOUR } from '../../tours.js';
import type { CoolingChoice } from '../shared/datacenter.js';
import type { Plant } from '../shared/plants.js';
import type { Region } from '../shared/region.js';
import { loadWater } from '../shared/water.js';
import { ASSUMPTIONS, TREATMENT_KWH_PER_M3 } from './assumptions.js';
import { loadDay, loadModule, loadPrecomputed } from './data.js';
import { placeName } from './places.js';

/** Air, or evaporative cooling on city water or on reclaimed water. */
const CHOICES: readonly CoolingChoice[] = [
	{ id: 'dry', label: 'Air cooled' },
	{ id: 'evaporative', label: 'City water' },
	{ id: 'recycled', label: 'Reclaimed water' }
];

export const TEXAS: Region = {
	id: 'texas',
	name: 'Texas7k',
	gridName: 'Texas7k grid',
	path: '/water-visible/texas/',
	async load() {
		const [moduleJson, day, precomputed, water] = await Promise.all([
			loadModule(),
			loadDay(),
			loadPrecomputed(),
			loadWater('/examples/texas/', 'texas-water')
		]);
		// The treatment plants the network draws from, at the buses its power file names.
		const plants: Plant[] = (water?.plants ?? []).map((p) => ({
			id: p.id,
			name: p.name.replace(/ WTP$/, ' treatment plant'),
			site: p.name.replace(/ WTP$/, ''),
			lon: p.lon,
			lat: p.lat,
			osm: null,
			capacity_m3_day: p.capacityM3Day,
			technology: 'surface water treatment',
			kwh_per_m3: TREATMENT_KWH_PER_M3,
			source: null,
			bus: p.bus
		}));
		return { moduleJson, day, plants, precomputed, water };
	},
	placeName,
	// Round Rock, a 345 kV substation north of Austin, cooled with city water.
	center: { bus: 140185, itMw: 100, cooling: 'evaporative' },
	choices: CHOICES,
	localSupply: true,
	words: {
		plant: 'Treatment plant',
		plants: 'Treatment plants',
		recycled: 'Reclaimed water',
		publicFrom: 'from the city supply',
		recycledFrom: 'of reclaimed water, where it is available',
		publicSupply: 'All city water',
		recycledSupply: 'Reclaimed water'
	},
	// The two power ratios and both treatment figures are assumptions, listed as such.
	assumptions: {
		pueEvaporative: 1.25,
		pueDry: 1.4,
		litresPerKwh: 1.8,
		kwhPerM3Treatment: TREATMENT_KWH_PER_M3,
		kwhPerM3Recycled: 0.8
	},
	rows: ASSUMPTIONS,
	synthetic:
		"Texas7k synthetic grid (Texas A&M). Synthetic water network built from public data. Not the operators' model.",
	credit: [
		{ text: 'Texas7k', href: 'https://electricgrids.engr.tamu.edu/texas7k/' },
		{ text: ', ' },
		{ text: 'Birchfield et al. 2017', href: 'https://doi.org/10.1109/TPWRS.2016.2616385' },
		{ text: '. Demand from ' },
		{ text: 'PGLearn', href: 'https://github.com/AI4OPT/pglearn-Texas7k' },
		{ text: ' (MIT).' }
	],
	camera: { center: [-98.6, 31.2], zoom: 5.4 },
	land: null,
	tourId: 'texas-water',
	tour: TEXAS_TOUR,
	notes: []
};
