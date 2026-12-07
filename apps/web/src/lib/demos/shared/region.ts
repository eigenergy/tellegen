import type { LearnNoteEntry, TourStep } from '@tellegen/svelte';
import type { AssumptionRow } from './assumptions.js';
import type { Assumptions, Cooling } from './datacenter.js';
import type { Day } from './hour.js';
import type { Plant } from './plants.js';
import type { WaterNetwork } from './water.js';

/** Each hour's dispatch cost and the price at every bus, solved ahead of time. */
export interface Precomputed {
	busIds: number[];
	/** Dispatch cost each hour, $/h. */
	baseCost: number[];
	/** `lmp[hour][i]` is the price at `busIds[i]`, $/MWh. */
	lmp: number[][];
}

/** What a region's demo loads before it opens. */
export interface RegionData {
	moduleJson: string;
	day: Day;
	plants: Plant[];
	/** Hourly results solved ahead of time, the default where a live day takes too long. */
	precomputed: Precomputed | null;
	water: WaterNetwork | null;
}

/** A piece of the credit line: text, or a link when it has `href`. */
export interface CreditPart {
	text: string;
	href?: string;
}

/** One demo region: its grid, its day, its water and its wording. */
export interface Region {
	id: 'texas' | 'uae';
	/** The local case's name, and the region in the header. */
	name: string;
	/** "Loading the …" while the case loads. */
	gridName: string;
	/** Where the page's path starts. */
	path: string;
	load(): Promise<RegionData>;
	/** The nearest city or town to a point, to say where a substation is. */
	placeName(lon: number, lat: number): string | null;
	/** The page's opening data center. */
	center: { bus: number; itMw: number; cooling: Cooling };
	assumptions: Readonly<Assumptions>;
	rows: readonly AssumptionRow[];
	/** Said once in each view: what the model is and is not. */
	synthetic: string;
	/** The credit line after the synthetic label, as the grid's licence asks. */
	credit: readonly CreditPart[];
	/** The map's first frame while the case loads. */
	camera: { center: [number, number]; zoom: number };
	/** Land outlines served from this site, for when the basemap hosts are blocked. */
	land: string | null;
	tourId: string;
	tour: readonly TourStep[];
	notes: readonly LearnNoteEntry[];
}
