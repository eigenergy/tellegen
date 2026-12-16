import { UAE_TOUR } from '../../tours.js';
import { COOLING, DEFAULT_ASSUMPTIONS, DEFAULT_CENTER } from '../shared/datacenter.js';
import type { Region } from '../shared/region.js';
import { loadWater } from '../shared/water.js';
import { ASSUMPTIONS } from './assumptions.js';
import { loadDay, loadModule, loadPlants } from './data.js';
import { UAE_NOTE } from './learn/index.js';
import { placeName } from './places.js';

export const UAE: Region = {
	id: 'uae',
	name: 'UAE',
	gridName: 'UAE grid',
	path: '/water-visible/uae/',
	async load() {
		const [moduleJson, day, plants, water] = await Promise.all([
			loadModule(),
			loadDay(),
			loadPlants(),
			loadWater('/examples/uae/', 'uae-water')
		]);
		return { moduleJson, day, plants, precomputed: null, water };
	},
	placeName,
	// A 400 kV substation on Abu Dhabi island, cooled with public water.
	center: DEFAULT_CENTER,
	choices: COOLING,
	localSupply: false,
	words: {
		plant: 'Water plant',
		plants: 'Water plants',
		recycled: 'Recycled water',
		publicFrom: 'from the public plants',
		recycledFrom: 'of treated wastewater',
		publicSupply: 'All public supply',
		recycledSupply: 'Treated wastewater'
	},
	// Sources are in scripts/datasets/uae-source.json under `water.cooling`.
	assumptions: DEFAULT_ASSUMPTIONS,
	rows: ASSUMPTIONS,
	synthetic: "Synthetic network built from public data. Not the operators' model.",
	credit: [
		{ text: 'Grid built from OpenStreetMap with ' },
		{ text: 'maptogrid.com', href: 'https://maptogrid.com' },
		{ text: '. ' },
		{ text: '© OpenStreetMap contributors', href: 'https://www.openstreetmap.org/copyright' }
	],
	camera: { center: [54.2, 24.4], zoom: 6.4 },
	land: '/examples/uae/land.geojson',
	tourId: 'uae-water',
	tour: UAE_TOUR,
	notes: [UAE_NOTE]
};
