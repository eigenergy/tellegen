import { createUsageCounter } from '@tellegen/analytics';

const FEATURES = [
	'feature.analysis',
	'feature.export',
	'feature.stop',
	'feature.retry',
	'feature.tools',
	'feature.water',
	'feature.n1',
	'tools.ready',
	'tools.first_use',
	'tools.unavailable'
] as const;
type Feature = (typeof FEATURES)[number];

let client: ReturnType<typeof createUsageCounter<Feature>> | undefined;
export function browserAnalytics() {
	if (
		typeof window === 'undefined' ||
		!import.meta.env.PROD ||
		import.meta.env.MODE !== 'production'
	)
		return;
	return (client ??= createUsageCounter(
		{
			website: '41f22b57-b287-42b2-935c-037f82a80020',
			origins: ['https://tellegen.dev', 'https://www.tellegen.dev'],
			features: FEATURES
		},
		window
	));
}

export function trackUsage(name: Feature) {
	browserAnalytics()?.track(name);
}
