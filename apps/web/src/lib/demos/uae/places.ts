/** UAE cities and towns, at their centres, to say where a substation is. */
const PLACES: readonly { name: string; lon: number; lat: number }[] = [
	{ name: 'Abu Dhabi', lon: 54.377, lat: 24.454 },
	{ name: 'Dubai', lon: 55.271, lat: 25.205 },
	{ name: 'Jebel Ali', lon: 55.03, lat: 24.99 },
	{ name: 'Sharjah', lon: 55.421, lat: 25.346 },
	{ name: 'Ajman', lon: 55.514, lat: 25.405 },
	{ name: 'Umm Al Quwain', lon: 55.555, lat: 25.565 },
	{ name: 'Ras Al Khaimah', lon: 55.976, lat: 25.801 },
	{ name: 'Fujairah', lon: 56.327, lat: 25.129 },
	{ name: 'Khor Fakkan', lon: 56.356, lat: 25.339 },
	{ name: 'Al Ain', lon: 55.745, lat: 24.208 },
	{ name: 'Ruwais', lon: 52.731, lat: 24.11 },
	{ name: 'Mirfa', lon: 53.44, lat: 24.099 },
	{ name: 'Madinat Zayed', lon: 53.705, lat: 23.683 }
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
