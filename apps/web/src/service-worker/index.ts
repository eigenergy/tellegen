import { version } from '$app/env';
import { immutable, prerendered } from '$app/manifest';
import { self } from '$app/service-worker';
import digests from 'virtual:offline-integrity';
import {
	anonymousRead,
	cacheable,
	caseOpenLock,
	exampleIntegrity,
	generation,
	prefix,
	publicRequest,
	publicResponse
} from '../lib/public-cache.js';

// Two deployments may carry the same version. Isolate their snapshots before
// installation starts so a failed candidate can never erase the active one.
const cacheName = crypto.subtle
	.digest('SHA-256', new TextEncoder().encode(JSON.stringify(digests)))
	.then(
		(bytes) =>
			generation(version) +
			Array.from(new Uint8Array(bytes), (byte) => byte.toString(16).padStart(2, '0')).join('')
	);
const pages = new Set(prerendered.map(({ path }) => '/' + path).filter((path) => path in digests));
const files = immutable.map(({ path }) => '/' + path).filter((path) => path in digests);
const assets = new Map(files.map((path) => [path, path]));
const engine = files.find((path) => path.endsWith('.wasm') && path.includes('/workers/'));
for (const path of files) {
	// Vite emits the same engine under two hashed names, for pages and workers.
	if (engine && path.endsWith('.wasm') && digests[path] === digests[engine])
		assets.set(path, engine);
}
const shell = new Set(
	[...pages, ...assets.values()].filter(
		(path) =>
			!path.includes('/water-worker-') &&
			!path.includes('/acopf-worker-') &&
			!path.includes('/rms-worker-') &&
			!path.includes('/populated_places.')
	)
);
const reactors = new Set([
	'/experimental-acopf/tellegen_acopf_wasi.wasm',
	'/experimental-water/tellegen_water_wasi.wasm'
]);

async function install() {
	const name = await cacheName;
	const existing = await caches.has(name);
	const cache = await caches.open(name);
	try {
		if (!engine || !pages.has('/')) throw Error('Incomplete offline build');
		const store = async (path: string) => {
			const response = await fetch(publicRequest(path, digests[path]));
			if (!cacheable(response)) throw Error('Unavailable offline asset');
			await cache.put(path, publicResponse(response));
		};
		await Promise.all([...shell].filter((path) => path !== engine).map(store));
		// Let an active case download finish before fetching the large solver.
		// Bound the wait for a stalled case and release the lock before fetching.
		try {
			await navigator.locks?.request(
				caseOpenLock,
				{ signal: AbortSignal.timeout(30_000) },
				() => undefined
			);
		} catch {
			// Lock access is optional. Installation must still finish.
		}
		await store(engine);
	} catch (error) {
		if (!existing) await caches.delete(name);
		throw error;
	}
}

self.addEventListener('install', (event) => event.waitUntil(install()));

self.addEventListener('activate', (event) => {
	// The browser waits for existing tabs to close. No skipWaiting or reload.
	event.waitUntil(
		(async () => {
			const name = await cacheName;
			for (const key of await caches.keys()) {
				if (key.startsWith(prefix) && key !== name) await caches.delete(key);
			}
			await self.clients.claim();
		})()
	);
});

async function cached(path: string) {
	try {
		return await caches.match(path, { cacheName: await cacheName });
	} catch {
		return undefined;
	}
}

async function asset(path: string, integrity: string) {
	const hit = await cached(path);
	if (hit) return hit;
	const response = await fetch(publicRequest(path, integrity));
	if (cacheable(response)) {
		try {
			await (await caches.open(await cacheName)).put(path, publicResponse(response.clone()));
		} catch {
			// Storage can fill up or be revoked while the application is running.
		}
	}
	return response;
}

async function navigate(request: Request, path: string) {
	// The issued HTML must belong to this worker, even during a rolling deploy.
	// Only the anonymous, prerendered page was stored, never this navigation.
	try {
		const response = await fetch(request, {
			integrity: digests[path],
			signal: AbortSignal.timeout(5000)
		});
		if (response.ok) return response;
	} catch {
		// A different release, an incomplete deploy or no connection.
	}
	return (await cached(path)) ?? Response.error();
}

self.addEventListener('fetch', (event) => {
	const { request } = event;
	if (!anonymousRead(request)) return;
	const url = new URL(request.url);
	if (url.origin !== self.location.origin) return;
	if (request.mode === 'navigate') {
		if (pages.has(url.pathname)) event.respondWith(navigate(request, url.pathname));
		return;
	}
	if (request.url !== url.origin + url.pathname) return;
	const path = assets.get(url.pathname) ?? url.pathname;
	const integrity = assets.has(path) || reactors.has(path) ? digests[path] : exampleIntegrity(path);
	if (integrity) event.respondWith(asset(path, integrity));
});
