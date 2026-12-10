import { scenarioComparisons } from '@tellegen/svelte/webmcp';
import type { Controller } from '@tellegen/svelte';
import counties from './bay-area.json';
export function configuredComparisons(ctrl: Controller) {
	const service = scenarioComparisons(ctrl);
	service.configureCase('cats', {
		regions: { 'bay-area': Object.values(counties).flat() },
		currency: 'USD'
	});
	return service;
}
