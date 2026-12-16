import { createUsageCounter } from '@tellegen/analytics';

const FEATURES = [
	'feature.analysis',
	'feature.export',
	'feature.stop',
	'feature.retry',
	'feature.tools',
	'feature.water',
	'feature.contingency',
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
	return browserAnalytics()?.track(name);
}

// An opt-out can outlive a failed local storage write. Share only a refusal
// across same-origin tabs. A grant always requires the persisted choice.
let channel: BroadcastChannel | undefined;
export function listenForWithdrawal() {
	const client = browserAnalytics();
	if (!client || client.status() === 'unavailable') return;
	try {
		const open = new BroadcastChannel('tellegen.analytics.withdraw');
		open.onmessage = (event) => {
			if (event.data !== 'off') return;
			client.setEnabled(false);
			window.dispatchEvent(new Event('tellegen-usage-withdrawn'));
		};
		channel = open;
		return () => {
			if (channel === open) channel = undefined;
			open.close();
		};
	} catch {
		// Storage events and local checks still apply if cross-tab messages are disabled.
	}
}

export function withdrawUsage() {
	const client = browserAnalytics();
	client?.setEnabled(false);
	if (client?.status() === 'storage') channel?.postMessage('off');
}
