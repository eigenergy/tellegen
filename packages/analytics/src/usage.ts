import { UMAMI_SEND } from './sender.js';
import { EVENT_NAME_LIMIT } from './vocabulary.js';

const LEGACY = 'umami.disabled';
const DAY = 86_400_000;
// Multiple hosts of the same counter in one document must cancel the same work.
type Activity = { pending?: AbortController; revoking?: boolean };
const activity = new WeakMap<Window, Map<string, Activity>>();

export type UsageStatus = 'off' | 'on' | 'unavailable' | 'blocked' | 'storage';

export interface UsageOptions<Name extends string> {
	website: string;
	origins: readonly string[];
	features: readonly Name[];
}

/** Construction does no IO. The host starts visits and handles consent changes. */
export function createUsageCounter<Name extends string>(options: UsageOptions<Name>, win: Window) {
	const { website } = options;
	const CONSENT = `tellegen.analytics.consent.v1.${website}`;
	const PRIOR = `tellegen.analytics.prior.v1.${website}`;
	const SESSION = `tellegen.analytics.session.v1.${website}`;
	const token = /^(?!(?:visit|import)(?:\.|$))[\w.-]+$/;
	const names = options.features.filter(
		(name) => typeof name === 'string' && name.length <= EVENT_NAME_LIMIT && token.test(name)
	);
	const features = new Set(names);
	const origins = new Set(options.origins);
	const sites = activity.get(win) ?? new Map<string, Activity>();
	activity.set(win, sites);
	const site = sites.get(website) ?? {};
	sites.set(website, site);
	let writeFailed = false;

	function interrupt() {
		site.pending?.abort();
		site.pending = undefined;
	}

	// A coarse-count opt-in must never re-enable a legacy tracker in another tab.
	const choice = () => (win.localStorage.getItem(LEGACY) === null ? 'yes' : 'counts-only');

	function status(): UsageStatus {
		try {
			if (
				typeof website !== 'string' ||
				!website.trim() ||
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
			) {
				withdraw();
				return site.revoking ? 'storage' : 'blocked';
			}
			const grant = win.localStorage.getItem(CONSENT);
			const veto = site.revoking || win.sessionStorage.getItem(CONSENT) === 'no';
			if (veto || (grant !== null && grant !== choice())) {
				withdraw();
				return site.revoking ? 'storage' : 'off';
			}
			if (writeFailed) return 'storage';
			return grant === null ? 'off' : 'on';
		} catch {
			return 'storage';
		}
	}

	function clear(area: 'localStorage' | 'sessionStorage', key: string) {
		try {
			const store = win[area];
			if (store.getItem(key) !== null) store.removeItem(key);
		} catch {
			/* Storage denied. */
		}
	}

	function forget() {
		interrupt();
		clear('sessionStorage', SESSION);
		clear('localStorage', PRIOR);
	}

	function withdraw() {
		site.revoking = true;
		forget();
		clear('localStorage', CONSENT);
		try {
			// Removal can silently fail. Try a refusal and verify the result.
			const store = win.localStorage;
			if (store.getItem(CONSENT) !== null) store.setItem(CONSENT, 'no');
			const saved = store.getItem(CONSENT);
			site.revoking = saved !== null && saved !== 'no';
		} catch {
			/* Keep retrying until the stored grant is gone. */
		}
		try {
			if (site.revoking) win.sessionStorage.setItem(CONSENT, 'no');
			else win.sessionStorage.removeItem(CONSENT);
		} catch {
			/* The page still refuses requests if neither store works. */
		}
	}

	function allowed(checkWrites = false) {
		let current = status();
		if (current === 'on' && checkWrites) {
			try {
				// A browser can allow reads but refuse writes. Never rebuild a
				// missing consent choice here, even if another tab just removed it.
				for (const store of [win.localStorage, win.sessionStorage]) {
					const probe = `tellegen.analytics.check.${website}`;
					store.setItem(probe, '1');
					if (store.getItem(probe) !== '1') throw new Error();
					store.removeItem(probe);
					if (store.getItem(probe) !== null) throw new Error();
				}
				current = status();
			} catch {
				writeFailed = true;
				withdraw();
				return false;
			}
		}
		if (current === 'off') forget();
		else if (current === 'storage') interrupt();
		return current === 'on';
	}

	function send(name: string) {
		try {
			if (!allowed(true) || win.navigator.onLine === false) return false;
			const pending = (site.pending ??= new AbortController());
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
					body: JSON.stringify({ type: 'event', payload: { website, name } }),
					signal: pending.signal
				})
				.catch(() => {});
			return pending.signal;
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
			if (name !== 'visit') return Boolean(send(name));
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
		visit: () => void once('visit'),
		track(name: Name) {
			if (!features.has(name)) return false;
			once('visit');
			return once(name) === true;
		},
		// A file selection or drop can yield several cases, sidecars and solves.
		// A single closure follows it and expires on withdrawal.
		beginImport() {
			once('visit');
			const signal = send('import.start');
			if (!signal) return;
			let state: 'start' | 'open' | 'done' = 'start';
			return (step: 'open' | 'error' | 'result') => {
				if (signal.aborted || state === 'done') return;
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
				writeFailed = false;
				withdraw();
			} else if (enabled === true && current === 'off') {
				try {
					forget();
					win.localStorage.setItem(CONSENT, choice());
					if (!allowed(true)) throw new Error();
					once('visit');
				} catch {
					writeFailed = true;
					withdraw();
				}
			}
		},
		onStorage(key: string | null, value?: string | null) {
			if (key !== null && key !== CONSENT && key !== LEGACY) return;
			// A grant can arrive after the tab's first action. Never count an idle tab.
			if (key !== CONSENT || value === null || value === 'no') {
				interrupt();
				clear('sessionStorage', SESSION);
			}
			allowed();
		}
	};
}
