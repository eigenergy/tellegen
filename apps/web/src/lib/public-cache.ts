// The browser and the service worker can both see the first visit. They share
// only these exact, public files. Never use a visitor's Request as a cache key.
export const prefix = 'tellegen-workspace-';
export const caseOpenLock = 'tellegen-open-case';

// The case request is already running. Never wait for a lock on the user path.
export function prioritizeCase<T>(opening: Promise<T>, signal: AbortSignal) {
	try {
		if (!navigator.serviceWorker?.controller) {
			// Closing the dialog can leave a network request in flight.
			const hold = () =>
				new Promise<void>((resolve) => {
					if (signal.aborted) return resolve();
					const release = () => {
						signal.removeEventListener('abort', release);
						resolve();
					};
					signal.addEventListener('abort', release);
					void opening.then(release, release);
				});
			void navigator.locks?.request(caseOpenLock, { mode: 'shared', signal }, hold).catch(() => {});
		}
	} catch {
		// Storage policy may deny access to locks or service workers.
	}
	return opening;
}

export function generation(version: string) {
	return prefix + version + ':';
}

declare const __TELLEGEN_EXAMPLES__: Record<string, string>;

export function exampleIntegrity(path: string) {
	const examples = __TELLEGEN_EXAMPLES__;
	return Object.hasOwn(examples, path) ? examples[path] : undefined;
}

export function publicRequest(path: string, integrity: string) {
	return new Request(path, {
		credentials: 'omit',
		redirect: 'error',
		referrerPolicy: 'no-referrer',
		cache: path.startsWith('/_app/immutable/') ? 'default' : 'no-cache',
		integrity
	});
}

// Keep custom headers and credentialed fetches on their original network path.
// An anonymous replacement could silently answer a private request with public bytes.
export function anonymousRead(request: Request) {
	if (
		request.method !== 'GET' ||
		(!request.destination && request.credentials === 'include') ||
		request.cache === 'no-store' ||
		/(?:private|no-store)/i.test(request.headers.get('cache-control') ?? '')
	)
		return false;
	let standard = true;
	request.headers.forEach((_, key) => {
		if (
			!/^(?:accept(?:-encoding|-language)?|cache-control|pragma|origin|referer|user-agent|upgrade-insecure-requests|dnt|sec-.+)$/i.test(
				key
			)
		)
			standard = false;
	});
	return standard;
}

export function cacheable(response: Response) {
	return (
		response.status === 200 &&
		!response.redirected &&
		(response.headers.get('vary') ?? '')
			.split(',')
			.every((key) => /^(?:accept-encoding|origin)?$/i.test(key.trim())) &&
		!/(?:private|no-store)/i.test(response.headers.get('cache-control') ?? '')
	);
}

// Integrity checks cover the public bytes. An intermediary can still add
// visitor IDs or timing data to headers, even without a Vary directive.
export function publicResponse(response: Response) {
	const headers = new Headers();
	for (const key of [
		'Content-Type',
		'Content-Security-Policy',
		'Content-Security-Policy-Report-Only',
		'Cross-Origin-Embedder-Policy',
		'Cross-Origin-Opener-Policy',
		'Cross-Origin-Resource-Policy',
		'Permissions-Policy',
		'Referrer-Policy',
		'X-Content-Type-Options',
		'X-Frame-Options'
	]) {
		const value = response.headers.get(key);
		if (value !== null) headers.set(key, value);
	}
	// Fetch has decoded the stream. Its original encoding and length no longer apply.
	return new Response(response.body, { headers });
}
