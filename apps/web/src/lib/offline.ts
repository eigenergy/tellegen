import {
	cacheable,
	exampleIntegrity,
	generation,
	publicRequest,
	publicResponse
} from './public-cache.js';

let installing: Promise<string | undefined> | undefined;

export function registerOffline(version: string) {
	// Registration may be denied by browser policy, including when accessing
	// navigator.serviceWorker itself. Keep startup independent of installation.
	installing = (async () => {
		const service = navigator.serviceWorker;
		if (!service) return;
		const registration = await service.register('/service-worker.js', {
			type: 'module',
			updateViaCache: 'none'
		});
		const worker = registration?.active ?? registration?.installing;
		if (!worker) return;
		if (worker.state !== 'activated') {
			await new Promise<void>((done) => {
				const changed = () => {
					if (worker.state !== 'activated' && worker.state !== 'redundant') return;
					worker.removeEventListener('statechange', changed);
					done();
				};
				worker.addEventListener('statechange', changed);
				changed();
			});
		}
		if (worker.state !== 'activated') return;
		const candidates = (await caches.keys()).filter((name) => name.startsWith(generation(version)));
		// A waiting update can reuse this version. Never write to an ambiguous cache.
		if (candidates.length === 1) return candidates[0];
	})().catch(() => undefined);
}

export async function localSolverReady() {
	const name = await installing;
	if (!name) return false;
	try {
		const files = await (await caches.open(name)).keys();
		return (
			files.some((file) => file.url === location.origin + '/') &&
			files.some((file) => file.url.includes('/workers/worker-')) &&
			files.some((file) => file.url.includes('/workers/assets/tellegen_bg-'))
		);
	} catch {
		return false;
	}
}

// A visitor can open a demo directly, before the first worker takes control.
// Retain that response without requesting the dataset a second time.
export async function fetchExample(path: string) {
	if (!installing) return fetch(path);
	try {
		if (!navigator.serviceWorker || navigator.serviceWorker.controller) return fetch(path);
	} catch {
		return fetch(path);
	}
	const integrity = exampleIntegrity(path);
	if (!integrity) return fetch(path);
	const response = await fetch(publicRequest(path, integrity));
	if (cacheable(response)) {
		const copy = response.clone();
		void installing
			.then(async (name) => {
				if (name) await (await caches.open(name)).put(path, publicResponse(copy));
			})
			.catch(() => {});
	}
	return response;
}
