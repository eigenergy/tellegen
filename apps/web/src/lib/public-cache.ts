// The browser and the service worker can both see the first visit. They share
// only these exact, public files. Never use a visitor's Request as a cache key.
export const prefix = 'tellegen-workspace-';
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
