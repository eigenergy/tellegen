import { dev, version } from '$app/env';
import { registerOffline } from '#lib/offline.js';

export function init() {
	if (!dev) registerOffline(version);
}
