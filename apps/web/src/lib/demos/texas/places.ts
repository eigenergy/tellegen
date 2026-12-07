/** Texas cities and towns, at their centres, to say where a substation is. */
const PLACES: readonly { name: string; lon: number; lat: number }[] = [
	{ name: 'Austin', lon: -97.743, lat: 30.267 },
	{ name: 'Round Rock', lon: -97.678, lat: 30.508 },
	{ name: 'Georgetown', lon: -97.678, lat: 30.633 },
	{ name: 'Taylor', lon: -97.409, lat: 30.571 },
	{ name: 'San Marcos', lon: -97.941, lat: 29.883 },
	{ name: 'San Antonio', lon: -98.494, lat: 29.424 },
	{ name: 'Dallas', lon: -96.797, lat: 32.777 },
	{ name: 'Fort Worth', lon: -97.331, lat: 32.755 },
	{ name: 'Houston', lon: -95.369, lat: 29.76 },
	{ name: 'Waco', lon: -97.147, lat: 31.549 },
	{ name: 'Killeen', lon: -97.728, lat: 31.117 },
	{ name: 'Temple', lon: -97.343, lat: 31.098 },
	{ name: 'Bryan', lon: -96.37, lat: 30.674 },
	{ name: 'Corpus Christi', lon: -97.396, lat: 27.801 },
	{ name: 'Laredo', lon: -99.507, lat: 27.531 },
	{ name: 'McAllen', lon: -98.23, lat: 26.203 },
	{ name: 'Brownsville', lon: -97.497, lat: 25.902 },
	{ name: 'Victoria', lon: -97.004, lat: 28.805 },
	{ name: 'Beaumont', lon: -94.127, lat: 30.08 },
	{ name: 'Tyler', lon: -95.301, lat: 32.351 },
	{ name: 'Abilene', lon: -99.733, lat: 32.449 },
	{ name: 'San Angelo', lon: -100.437, lat: 31.464 },
	{ name: 'Midland', lon: -102.078, lat: 31.997 },
	{ name: 'Odessa', lon: -102.368, lat: 31.846 },
	{ name: 'Lubbock', lon: -101.855, lat: 33.578 },
	{ name: 'Wichita Falls', lon: -98.493, lat: 33.914 },
	{ name: 'Sherman', lon: -96.609, lat: 33.636 }
];

/** The nearest city or town within 40 km of a point, or null. */
export function placeName(lon: number, lat: number): string | null {
	let best: { name: string; km: number } | null = null;
	for (const p of PLACES) {
		const km = 111.2 * Math.hypot((lon - p.lon) * Math.cos((lat * Math.PI) / 180), lat - p.lat);
		if (km <= 40 && (!best || km < best.km)) best = { name: p.name, km };
	}
	return best?.name ?? null;
}
