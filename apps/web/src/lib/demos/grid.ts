import type { SynthRequest } from '@tellegen/engine';

// The build and live generator use the same request.
export const gridPreset = {
	id: 'michigan',
	description: 'A fictional grid in southern Michigan and nearby Ontario.',
	request: {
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
		seed: 42,
		target_bus_count: 60,
		demand: { kind: 'total_mw', mw: 1000 }
	} satisfies SynthRequest,
	comparison: { sites: ['Grand Rapids', 'Kalamazoo'], delta: 140 }
};
