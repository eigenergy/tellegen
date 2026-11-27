export type Position = number[];
export interface MapContext {
	land: Array<{ name: string; rings: Position[][] }>;
	rivers: Position[][];
}
export interface GridGeometry {
	buses: ReadonlyArray<{
		id: number;
		name?: string | null;
		lon: number;
		lat: number;
		base_kv?: number | null;
	}>;
	branches: ReadonlyArray<{
		from: number;
		to: number;
		status?: number | boolean;
		path?: ReadonlyArray<ReadonlyArray<number>> | null;
	}>;
}
export interface SiteConnection {
	id: string;
	name: string;
	bus: number;
	junction: string;
}
export const statewide = { x: -100.03, y: northing(31.4), zoom: 1 };
export const priceColors = [
	'#1a4675',
	'#296790',
	'#4385a9',
	'#77a9c4',
	'#b6d1dc',
	'#c0c1b4',
	'#e9bc86',
	'#da8d51',
	'#c76636',
	'#ad4427',
	'#812c22'
];
export function northing(latitude: number) {
	return (180 / Math.PI) * Math.log(Math.tan(Math.PI / 4 + (latitude * Math.PI) / 360));
}
export function priceColor(change: number, limit: number) {
	return priceColors[Math.round((Math.min(1, Math.max(-1, change / limit)) + 1) * 5)];
}
export function signed(value: number): string {
	if (Math.abs(value) < 0.000005) return '0.000';
	const digits =
		Math.abs(value) >= 100 ? 1 : Math.abs(value) >= 1 ? 2 : Math.abs(value) >= 0.001 ? 3 : 5;
	return (value > 0 ? '+' : '−') + Math.abs(value).toFixed(digits);
}
export function indexGeometry(network: GridGeometry) {
	const buses = network.buses
		.filter((b) => Number.isFinite(b.lon) && Number.isFinite(b.lat))
		.map((b) => ({ ...b, x: b.lon, y: northing(b.lat) }));
	const byId = new Map(buses.map((b) => [b.id, b]));
	const paths = network.branches.flatMap((b) => {
		if (b.status === 0 || b.status === false) return [];
		const a = byId.get(b.from),
			z = byId.get(b.to);
		if (!a || !z) return [];
		const points =
			b.path && b.path.length >= 2
				? b.path.map((p) => [p[0], northing(p[1])])
				: [
						[a.x, a.y],
						[z.x, z.y]
					];
		return [points];
	});
	return { buses, byId, paths };
}
export const towns = [
	['Amarillo', -101.83, 35.22],
	['Lubbock', -101.85, 33.58],
	['El Paso', -106.49, 31.76],
	['Midland', -102.08, 31.997],
	['Abilene', -99.73, 32.45],
	['Dallas', -96.8, 32.78],
	['San Antonio', -98.49, 29.42],
	['Houston', -95.37, 29.76],
	['Corpus Christi', -97.4, 27.8],
	['Laredo', -99.5, 27.53],
	['Waco', -97.15, 31.55],
	['Beaumont', -94.13, 30.08]
] as const;
