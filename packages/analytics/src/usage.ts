import { UMAMI_SEND } from './sender.js';

const CONSENT = 'tellegen.analytics.consent.v1';
const PRIOR = 'tellegen.analytics.prior.v1';
const SESSION = 'tellegen.analytics.session.v1';
const LEGACY = 'umami.disabled';
const DAY = 86_400_000;

export type UsageStatus = 'off' | 'on' | 'unavailable' | 'blocked' | 'storage';

export interface UsageOptions<Name extends string> {
	website: string;
	origins: readonly string[];
	features: readonly Name[];
}

/**
 * Counts only fixed event names. Construction does no IO. The host explicitly
 * starts visits, wires the consent control and observes changes in other tabs.
 */
export function createUsageCounter<Name extends string>(options: UsageOptions<Name>, win: Window) {
	const features = new Set(options.features);
	const origins = new Set(options.origins);
	let generation = 0;
	let pending: AbortController | undefined;
	let withdrawn = false;
	let writeFailed = false;

	function interrupt() {
		generation++;
		pending?.abort();
		pending = undefined;
	}

	function status(): UsageStatus {
		try {
			if (
				win.top !== win ||
				win.location.protocol !== 'https:' ||
				!origins.has(win.location.origin)
			)
				return 'unavailable';
			const nav = win.navigator as Navigator & {
				globalPrivacyControl?: boolean;
				msDoNotTrack?: string;
			};
			if (
				nav.globalPrivacyControl ||
				[
					nav.doNotTrack,
					nav.msDoNotTrack,
					(win as Window & { doNotTrack?: string }).doNotTrack
				].some((signal) => signal === '1' || signal?.toLowerCase() === 'yes')
			)
				return 'blocked';
			if (writeFailed) return 'storage';
			if (
				withdrawn ||
				win.localStorage.getItem(LEGACY) !== null ||
				win.localStorage.getItem(CONSENT) !== 'yes'
			)
				return 'off';
			return 'on';
		} catch {
			return 'storage';
		}
	}

	function forget() {
		interrupt();
		try {
			if (win.sessionStorage.getItem(SESSION) !== null) win.sessionStorage.removeItem(SESSION);
		} catch {
			/* Storage denied. */
		}
		try {
			if (win.localStorage.getItem(PRIOR) !== null) win.localStorage.removeItem(PRIOR);
		} catch {
			/* Storage denied. */
		}
	}

	function withdraw() {
		withdrawn = true;
		try {
			const store = win.localStorage;
			if (store.getItem(CONSENT) !== null) {
				// Revoke before removing in case removal is silently ignored.
				try {
					store.setItem(CONSENT, 'no');
				} finally {
					store.removeItem(CONSENT);
				}
			}
		} catch {
			/* A blocked store cannot override the in-memory refusal. */
		}
		forget();
	}

	function allowed(checkWrites = false) {
		const current = status();
		if (current === 'on') {
			if (!checkWrites) return true;
			try {
				// A browser can allow reads but refuse writes. Never rebuild a
				// missing consent choice here, even if another tab just removed it.
				for (const store of [win.localStorage, win.sessionStorage]) {
					const probe = 'tellegen.analytics.check';
					store.setItem(probe, '1');
					if (store.getItem(probe) !== '1') throw new Error();
					store.removeItem(probe);
				}
				return true;
			} catch {
				writeFailed = true;
				withdraw();
				return false;
			}
		}
		if (current === 'blocked') withdraw();
		else if (current === 'off') forget();
		else interrupt();
		return false;
	}

	function send(name: string) {
		try {
			if (!allowed(true) || win.navigator.onLine === false) return false;
			pending ??= new AbortController();
			// Never consume a collector token or follow a redirect. No page
			// view, path, referrer, event properties, credentials or retries.
			void win
				.fetch(UMAMI_SEND, {
					method: 'POST',
					mode: 'cors',
					cache: 'no-store',
					redirect: 'error',
					credentials: 'omit',
					referrerPolicy: 'no-referrer',
					headers: { 'content-type': 'application/json' },
					body: JSON.stringify({ type: 'event', payload: { website: options.website, name } }),
					signal: pending.signal
				})
				.catch(() => {});
			return true;
		} catch {
			return false;
		}
	}

	function once(name: Name | 'visit') {
		if (!allowed()) return;
		try {
			const seen = new Set((win.sessionStorage.getItem(SESSION) ?? '').split(' ').filter(Boolean));
			if (seen.has(name)) return;
			seen.add(name);
			const value = [...seen].sort().join(' ');
			win.sessionStorage.setItem(SESSION, value);
			if (win.sessionStorage.getItem(SESSION) !== value) throw new Error();
			if (name !== 'visit') {
				send(name);
				return;
			}
			// A day-rounded expiry is the entire local prior-visit flag.
			const today = Math.floor(Date.now() / DAY);
			const expiry = Number(win.localStorage.getItem(PRIOR));
			const recent = Number.isInteger(expiry) && expiry > today && expiry <= today + 7;
			win.localStorage.setItem(PRIOR, String(today + 7));
			if (win.localStorage.getItem(PRIOR) !== String(today + 7)) throw new Error();
			send(recent ? 'visit.returning' : 'visit.first');
		} catch {
			writeFailed = true;
			withdraw();
		}
	}

	return {
		status,
		visit: () => once('visit'),
		track(name: Name) {
			if (features.has(name)) once(name);
		},
		// A file selection or drop can yield several cases, sidecars and solves.
		// A single closure follows it and expires on withdrawal.
		beginImport() {
			if (!send('import.start')) return;
			const started = generation;
			let state: 'start' | 'open' | 'done' = 'start';
			return (step: 'open' | 'error' | 'result') => {
				if (started !== generation || state === 'done') return;
				if (step === 'open' && state === 'start') {
					state = 'open';
					if (!send('import.open')) state = 'done';
				} else if (step === 'error' && state === 'start') {
					state = 'done';
					send('import.error');
				} else if (step === 'result' && state === 'open') {
					state = 'done';
					send('import.result');
				}
			};
		},
		setEnabled(enabled: boolean) {
			const current = status();
			if (current === 'unavailable') return;
			if (enabled === false) {
				withdraw();
			} else if (enabled === true && current === 'off') {
				try {
					forget();
					win.localStorage.setItem(CONSENT, 'yes');
					win.localStorage.removeItem(LEGACY);
					withdrawn = false;
					if (!allowed(true)) throw new Error();
					once('visit');
				} catch {
					writeFailed = true;
					withdraw();
				}
			}
		},
		onStorage(key: string | null) {
			if (key !== null && key !== CONSENT && key !== LEGACY) return;
			interrupt();
			withdrawn = false;
			allowed();
		}
	};
}
