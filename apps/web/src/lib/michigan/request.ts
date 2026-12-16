import type { SynthRequest } from '@tellegen/engine';

export const defaultSeed = 42;

// Keep the build-time preview and live regeneration on the same request.
export function michiganRequest(seed: number): SynthRequest {
	return {
		region: {
			label: 'Southern Michigan',
			geometry: {
				type: 'Polygon',
				coordinates: [
					[
						[-86, 42.1],
						[-83, 42.1],
						[-83, 43.4],
						[-86, 43.4],
						[-86, 42.1]
					]
				]
			}
		},
		source: 'synthetic',
		seed,
		target_bus_count: 60,
		demand: { kind: 'total_mw', mw: 1000 }
	};
}
