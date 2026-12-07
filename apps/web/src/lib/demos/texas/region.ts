import { TEXAS_TOUR } from '../../tours.js';
import type { Region } from '../shared/region.js';
import { loadWater } from '../shared/water.js';
import { ASSUMPTIONS } from './assumptions.js';
import { loadDay, loadModule, loadPrecomputed } from './data.js';
import { placeName } from './places.js';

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
		return { moduleJson, day, plants: [], precomputed, water };
	},
	placeName,
	// Round Rock, a 345 kV substation north of Austin, cooled with public water.
	center: { bus: 140185, itMw: 100, cooling: 'evaporative' },
	// The two power ratios and both treatment figures are assumptions, listed as such.
	assumptions: {
		pueEvaporative: 1.25,
		pueDry: 1.4,
		litresPerKwh: 1.8,
		kwhPerM3: 2,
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
