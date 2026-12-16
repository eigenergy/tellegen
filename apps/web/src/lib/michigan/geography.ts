import type { generateSynthetic, IngestedCase, Solution } from '@tellegen/engine';
type Point = [number, number];
export type Generated = Awaited<ReturnType<typeof generateSynthetic>> & { solution?: Solution };
export type View = NonNullable<IngestedCase['view']>;

// The report lists planned DC ties between AC areas separately from AC branches.
export function transfers(view: View, report: Generated['report']): Point[][] {
	const buses = new Map(view.buses.map((b) => [b.id, [b.lon, b.lat] as Point]));
	return (report.planned_hvdc_links ?? []).flatMap((link) => {
		const from = buses.get(link.from_bus);
		const to = buses.get(link.to_bus);
		return from && to ? [[from, to]] : [];
	});
}
