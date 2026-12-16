import { createHash } from 'node:crypto';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { createApiClient } from '../src/lib/api.js';
import { Controller } from '../src/lib/controller.svelte.js';
import { AppState, CaseState, LocalCase } from '../src/lib/state.svelte.js';

const media = 'application/json; profile=tellegen-snapshot-v1';
const base = '{"label":"東京 😀","data":{\n  "x": -0.0, "value": 1.00e-7\n}}';
const id = (s: string) => 'sha256:' + createHash('sha256').update(s).digest('hex');

function embed(source: string, field: string) {
	const data = source.slice(source.indexOf(':{') + 1, -1);
	const head = `{"field":"λ","data":{\n  "${field}": `;
	const tail = '\n}}';
	const text = head + data.replaceAll('\n', '\n  ') + tail;
	const end = Buffer.byteLength(source) - 1;
	return { text, part: { start: end - Buffer.byteLength(data), end, head, tail, id: id(text) } };
}

const input = embed(base, 'network');
const solution = embed(input.text, 'instance');
const view = { formulation: 'dcopf', status: 'optimal' } as const;
const display_solution = {
	...view,
	objective: 2,
	prices: [],
	va: [],
	w: [],
	flows: [],
	dispatch: []
};
const compact = {
	base_id: id(base),
	input: input.part,
	solution: solution.part,
	view,
	display_solution
};
const full = {
	base_input: base,
	input: input.text,
	solution: solution.text,
	view,
	display_solution
};

function server(body: unknown, type = media) {
	const fetch = vi.fn(async (_url: string, _init?: RequestInit) =>
		Response.json(body, { headers: { 'Content-Type': type } })
	);
	const api = createApiClient({ fetch });
	return {
		read: (source?: string) => api.getSavedCase!('c1', source),
		offer: () => new Headers(fetch.mock.calls[0][1]?.headers).get('Accept')
	};
}

describe('hosted snapshot content negotiation', () => {
	afterEach(() => vi.unstubAllGlobals());

	it('preserves original UTF-8 spelling, indentation and IDs, including negative zero', async () => {
		const host = server(compact, media + '; charset=utf-8');
		await expect(host.read(base)).resolves.toEqual(full);
		expect(host.offer()).toBe(media + ', application/json');
	});

	it('keeps full snapshots from older servers and requests them without a base or Web Crypto', async () => {
		const legacy = server(full, 'application/json');
		await expect(legacy.read(base)).resolves.toEqual(full);
		const standalone = server(full, 'application/json');
		await expect(standalone.read()).resolves.toEqual(full);
		expect(standalone.offer()).toBeNull();
		vi.stubGlobal('crypto', undefined);
		const insecure = server(full, 'application/json');
		await expect(insecure.read(base)).resolves.toEqual(full);
		expect(insecure.offer()).toBeNull();
	});

	it('refuses missing, changed or malformed source bytes and inconsistent envelopes', async () => {
		await expect(server(compact).read()).rejects.toThrow();
		await expect(server(compact).read(base.replace('-0.0', '0.0'))).rejects.toThrow(
			'Server case changed'
		);
		await expect(server(compact).read(base + '\ud800')).rejects.toThrow();
		for (const data of [
			{ base_id: id('other') },
			{ base_input: base },
			{ input: null },
			{ solution: { ...solution.part, id: id('other') } },
			{ view: { status: 17 } },
			{ display_solution: {} },
			...[
				{ start: -1 },
				{ start: 2.5 },
				{ end: 2 ** 40 },
				{ end: 1 },
				{ head: 'changed' },
				{ tail: '\udfff' }
			].map((item) => ({ input: { ...input.part, ...item } }))
		])
			await expect(server({ ...compact, ...data }).read(base)).rejects.toThrow();
		await expect(server(compact, 'application/json').read(base)).rejects.toThrow();
	});
});

it('uses only an unedited hosted base and retains the exact display and base checks', async () => {
	const controller = new Controller(new AppState(), { apiBase: null, loadDefaultCases: false });
	const hosted = new CaseState({ id: 'c1', name: 'Hosted', n_bus: 1, n_gen: 1, n_branch: 0 });
	hosted.studyInputJson = base;
	hosted.solution = display_solution;
	const read = vi.fn(async () => Response.json(compact, { headers: { 'Content-Type': media } }));
	controller.api = createApiClient({ fetch: read });
	try {
		await expect(controller.captureSavedCase(hosted)).resolves.toEqual({
			input: input.text,
			solution: solution.text,
			view
		});
		hosted.solution = { ...display_solution, objective: 2.000000000000001 };
		await expect(controller.captureSavedCase(hosted)).rejects.toThrow('Server case changed');
		hosted.solution = display_solution;
		controller.api.getSavedCase = async (_id: string) => ({ ...full, base_input: base + ' ' });
		await expect(controller.captureSavedCase(hosted)).rejects.toThrow('Server case changed');
		controller.api.getSavedCase = async () => {
			hosted.studyInputJson = 'changed';
			return full;
		};
		await expect(controller.captureSavedCase(hosted)).rejects.toThrow('Server case changed');
		hosted.studyInputJson = base;
		const getSavedCase = vi.fn(async () => full);
		controller.api.getSavedCase = getSavedCase;
		hosted.deltas = { 1: 0.5 };
		await expect(controller.captureSavedCase(hosted)).rejects.toThrow('Wait for the solve');
		const local = new LocalCase({
			id: 'local',
			label: 'Local',
			fileName: 'input.json',
			studyInputJson: base
		});
		await expect(controller.captureSavedCase(local)).resolves.toEqual({ input: base });
		expect(getSavedCase).not.toHaveBeenCalled();
	} finally {
		controller.dispose();
	}
});

it.each(['success', 'failure'])(
	'keeps the saved base after a late module request ends in %s',
	async (outcome) => {
		const hosted = new CaseState({ id: 'c1', name: 'Hosted', n_bus: 1, n_gen: 1, n_branch: 0 });
		hosted.solution = display_solution;
		let resolve!: (value: string) => void;
		let reject!: (error: Error) => void;
		const earlier = new Promise<string>((yes, no) => {
			resolve = yes;
			reject = no;
		});
		const api = {
			...createApiClient(),
			getCaseModuleJson: vi.fn(async () => base).mockReturnValueOnce(earlier),
			getSavedCase: vi.fn(async () => full)
		};
		const controller = new Controller(new AppState(), { api });
		try {
			const loading = controller.ensureStudyInputJson(hosted);
			await controller.captureSavedCase(hosted);
			expect(api.getSavedCase).toHaveBeenCalledExactlyOnceWith(hosted.id, base);
			if (outcome === 'success') resolve('different');
			else reject(new Error('request failed'));
			expect(await loading).toBe(base);
			expect(hosted.studyInputJson).toBe(base);
			expect(hosted.solveFallbackReason).toBeNull();
		} finally {
			controller.dispose();
		}
	}
);
