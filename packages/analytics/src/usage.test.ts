import { afterEach, describe, expect, it, vi } from 'vitest';
import { createUsageCounter, UMAMI_SEND } from './index.js';

const site = {
	website: 'site',
	origins: ['https://public.test'],
	features: ['feature.export', 'feature.retry']
} as const;
const flag = 'tellegen.analytics.prior.v1.site';
const grant = 'tellegen.analytics.consent.v1.site';

function storage() {
	const values = new Map<string, string>();
	return {
		values,
		getItem: (key: string) => values.get(key) ?? null,
		setItem: (key: string, value: string) => void values.set(key, value),
		removeItem: (key: string) => void values.delete(key)
	};
}

function browser() {
	const requests: RequestInit[] = [];
	const win = {
		location: new URL('https://public.test/SECRET?SECRET#SECRET'),
		navigator: { globalPrivacyControl: false, doNotTrack: '0', msDoNotTrack: '', onLine: true },
		doNotTrack: '',
		top: null as unknown,
		localStorage: storage(),
		sessionStorage: storage(),
		fetch: vi.fn(async (url: string, init: RequestInit) => {
			expect(url).toBe(UMAMI_SEND);
			requests.push(init);
			return { json: async () => ({ cache: 'SECRET' }) };
		})
	};
	win.top = win;
	const reload = () => createUsageCounter(site, win as unknown as Window);
	const names = () => requests.map((r) => JSON.parse(String(r.body)).payload.name);
	return { win, requests, names, reload, client: reload() };
}

afterEach(() => vi.restoreAllMocks());

describe('opt-in usage counts', () => {
	it('does no IO at construction and accepts only an explicit choice', () => {
		const { client, requests, names, win } = browser();
		expect(requests).toEqual([]);
		client.visit();
		client.track('feature.retry');
		expect(client.beginImport()).toBeUndefined();
		expect(win.localStorage.values.size + win.sessionStorage.values.size).toBe(0);
		win.localStorage.setItem(grant, '1');
		client.visit();
		win.localStorage.setItem(grant, 'yes');
		win.localStorage.setItem('umami.disabled', '1');
		client.visit();
		expect(requests).toEqual([]);
		client.setEnabled(true);
		expect(names()).toEqual(['visit.first']);
		expect(win.localStorage.getItem('umami.disabled')).toBe('1');
	});

	it('binds grants, flags and payloads to the original website and ignores unscoped grants', () => {
		const { win, client, requests, names } = browser();
		const features = ['feature.retry', 'visit.first', 'Save case'];
		const options = { ...site, website: 'other', features };
		const other = createUsageCounter(options, win as unknown as Window);
		win.localStorage.setItem('tellegen.analytics.consent.v1', 'yes');
		expect(client.status()).toBe('off');
		client.setEnabled(true);
		options.website = 'site';
		other.track('feature.retry');
		expect(other.status()).toBe('off');
		expect(names()).toEqual(['visit.first']);
		other.setEnabled(true);
		other.track('visit.first');
		other.track('Save case');
		expect(JSON.parse(String(requests.at(-1)?.body)).payload.website).toBe('other');
		other.setEnabled(false);
		expect(client.status()).toBe('on');
		expect(win.localStorage.getItem(flag)).not.toBeNull();
		expect(names()).toEqual(['visit.first', 'visit.first']);
	});

	it('counts the visit in an already-open tab even if a feature beats the storage event', () => {
		const a = browser();
		const b = browser();
		b.win.localStorage = a.win.localStorage;
		b.client.visit();
		a.client.setEnabled(true);
		expect(b.client.track('feature.retry')).toBe(true);
		b.client.onStorage(grant, 'yes');
		expect(b.requests[0].signal?.aborted).toBe(false);
		expect(b.client.track('feature.retry')).toBe(false);
		a.client.setEnabled(false);
		b.client.onStorage(grant, null);
		a.client.setEnabled(true);
		b.client.onStorage(grant, 'yes');
		expect(b.names()).toEqual(['visit.returning', 'feature.retry']);
		b.client.beginImport();
		expect(b.names().slice(-2)).toEqual(['visit.returning', 'import.start']);
	});

	it('rejects unlisted origins, frames, signals and inaccessible storage even with stored consent', () => {
		for (const change of [
			(w) => (w.location = new URL('https://public.test:1234')),
			(w) => (w.location = new URL('https://public.test.evil.test')),
			(w) => (w.location = new URL('http://public.test')),
			(w) => (w.top = {}),
			(w) => (w.navigator.doNotTrack = '1'),
			(w) => (w.navigator.msDoNotTrack = 'yes'),
			(w) => (w.doNotTrack = '1'),
			(w) => (w.navigator.globalPrivacyControl = true),
			(w) =>
				Object.defineProperty(w, 'localStorage', {
					get() {
						throw Error();
					}
				}),
			(w) =>
				(w.localStorage.setItem = () => {
					throw Error();
				}),
			(w) => (w.sessionStorage.setItem = () => {})
		] as ((win: ReturnType<typeof browser>['win']) => unknown)[]) {
			const { win, client, requests } = browser();
			win.localStorage.setItem(grant, 'yes');
			change(win);
			client.setEnabled(true);
			client.visit();
			client.track('feature.retry');
			expect(client.beginImport()).toBeUndefined();
			expect(requests).toEqual([]);
		}
	});

	it('allows no extra fields and counts one result per attempt, including interleaved imports', () => {
		const { client, requests, names, reload } = browser();
		client.setEnabled(true);
		client.track('SECRET' as 'feature.retry');
		client.track('__proto__' as 'feature.retry');
		client.track('feature.export');
		reload().track('feature.export');
		const first = client.beginImport()!;
		const second = client.beginImport()!;
		first('result');
		first('open');
		first('open');
		second('error');
		second('open');
		first('result');
		first('result');
		expect(names()).toEqual([
			'visit.first',
			'feature.export',
			'import.start',
			'import.start',
			'import.open',
			'import.error',
			'import.result'
		]);
		for (const request of requests) {
			expect(request).toMatchObject({
				credentials: 'omit',
				referrerPolicy: 'no-referrer',
				redirect: 'error',
				cache: 'no-store'
			});
			expect(request.headers).toEqual({ 'content-type': 'application/json' });
			expect(String(request.body)).not.toContain('SECRET');
			expect(JSON.parse(String(request.body))).toEqual({
				type: 'event',
				payload: { website: 'site', name: expect.any(String) }
			});
		}
	});

	it('expires a prior visit, forgets local state on withdrawal and cancels stale work', () => {
		const { client, requests, win, reload, names } = browser();
		const now = Date.now();
		client.setEnabled(true);
		reload().visit();
		win.sessionStorage.values.clear();
		reload().visit();
		vi.spyOn(Date, 'now').mockReturnValue(now + 7 * 86_400_000);
		win.sessionStorage.values.clear();
		reload().visit();
		expect(names()).toEqual(['visit.first', 'visit.returning', 'visit.first']);
		const step = client.beginImport()!;
		const signal = requests.at(-1)?.signal;
		reload().setEnabled(false);
		expect(signal?.aborted).toBe(true);
		expect(win.localStorage.getItem(flag)).toBeNull();
		expect(win.sessionStorage.values.size).toBe(0);
		expect(reload().status()).toBe('off');
		client.setEnabled(true);
		step('open');
		expect(names().at(-1)).toBe('visit.first');
	});

	it('does not revive consent after a privacy signal or ignored removal', () => {
		const { client, win, reload } = browser();
		client.setEnabled(true);
		win.navigator.globalPrivacyControl = true;
		expect(client.status()).toBe('blocked');
		win.navigator.globalPrivacyControl = false;
		expect(reload().status()).toBe('off');
		client.setEnabled(true);
		win.localStorage.setItem('umami.disabled', '1');
		client.onStorage('umami.disabled');
		win.localStorage.removeItem('umami.disabled');
		client.onStorage('umami.disabled');
		expect(client.status()).toBe('off');
		client.setEnabled(true);
		win.localStorage.removeItem = () => {};
		client.setEnabled(false);
		expect(reload().status()).toBe('off');
	});

	it.each(['throw', 'ignore'])('keeps a tab veto when both local writes %s', (failure) => {
		const { client, win, names } = browser();
		client.setEnabled(true);
		const storage = win.localStorage;
		const fail = (): undefined => {
			if (failure === 'throw') throw Error();
		};
		win.localStorage = { ...storage, setItem: fail, removeItem: fail };
		client.setEnabled(false);
		expect(client.status()).toBe('storage');
		expect(storage.getItem(grant)).toBe('yes');
		const next = browser();
		next.win.sessionStorage = win.sessionStorage;
		next.win.localStorage = storage;
		next.client.visit();
		expect(next.client.status()).toBe('off');
		expect(storage.getItem(grant)).toBeNull();
		expect(next.win.sessionStorage.values.size).toBe(0);
		expect(next.names()).toEqual([]);
		expect(names()).toEqual(['visit.first']);
	});

	it('rechecks the grant after testing storage writes', () => {
		const { client, win, names } = browser();
		client.setEnabled(true);
		const storage = win.localStorage;
		const write = storage.setItem;
		storage.setItem = (key, value) => {
			write(key, value);
			if (key === 'tellegen.analytics.check.site') storage.removeItem(grant);
		};
		client.track('feature.retry');
		expect(names()).toEqual(['visit.first']);
	});

	it('clears a saved choice when the browser stops accepting session flags', () => {
		const { client, win, reload, names } = browser();
		client.setEnabled(true);
		win.sessionStorage.setItem = () => {};
		client.track('feature.retry');
		expect(client.status()).toBe('storage');
		expect(reload().status()).toBe('off');
		client.setEnabled(false);
		expect(client.status()).toBe('off');
		expect(win.localStorage.getItem(flag)).toBeNull();
		expect(names()).toEqual(['visit.first']);
	});

	it('drops offline and failed events without replay and rechecks consent before each step', () => {
		const { client, requests, win } = browser();
		win.navigator.onLine = false;
		client.setEnabled(true);
		client.track('feature.retry');
		expect(client.beginImport()).toBeUndefined();
		win.navigator.onLine = true;
		client.visit();
		client.track('feature.retry');
		expect(requests).toEqual([]);
		win.fetch.mockRejectedValueOnce(Error('SECRET'));
		client.track('feature.export');
		client.track('feature.export');
		const step = client.beginImport()!;
		win.localStorage.removeItem(grant);
		step('open');
		expect(win.fetch).toHaveBeenCalledTimes(2);
	});
});
