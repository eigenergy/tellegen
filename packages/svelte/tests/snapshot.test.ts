import { createHash } from 'node:crypto';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { createApiClient, type Network } from '../src/lib/api.js';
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

describe('hosted case paths', () => {
	const type = 'application/json; profile=tellegen-routes-v1';
	const compactType = 'application/json; profile=tellegen-routes-v2';
	const network: Network = {
		id: 'c1',
		name: 'Case 1',
		base_mva: 100,
		synthetic_coords: false,
		buses: [],
		branches: [
			{
				id: 1,
				from: 1,
				to: 2,
				rate_mw: 10,
				status: 1,
				path: [
					[-73.2, 41.25],
					[-73.75, 41.375],
					[-74.5, 41.99700000000001]
				]
			},
			{
				id: 2,
				from: 2,
				to: 1,
				rate_mw: 10,
				status: 1,
				path: [
					[0, 0],
					[1, 1]
				]
			}
		]
	};
	const begin = '{"name":"Łódź", "route": ';
	const end = ', "other": -0.0}';
	const text =
		begin +
		`[
            {
              "x": -73.2,
              "y": 41.25
            },
            {
              "x": -73.75,
              "y": 41.375
            },
            {
              "x": -74.5,
              "y": 41.99700000000001
            }
          ]` +
		end;
	const wire = { id: id(text), pieces: [begin, 0, end] };
	afterEach(() => vi.unstubAllGlobals());

	it('verifies every source byte before retaining the input, without sending the displayed network', async () => {
		const controller = new Controller(new AppState(), { apiBase: null, loadDefaultCases: false });
		const hosted = new CaseState({ id: 'c1', name: 'Hosted', n_bus: 2, n_gen: 1, n_branch: 2 });
		hosted.network = network;
		const fetch = vi.fn(async (_url: string, _init?: RequestInit) =>
			Response.json(wire, { headers: { 'Content-Type': type } })
		);
		controller.api = createApiClient({ fetch });
		try {
			fetch.mockResolvedValueOnce(
				Response.json({ ...wire, id: id('different') }, { headers: { 'Content-Type': type } })
			);
			await expect(controller.captureSavedCase(hosted)).rejects.toThrow();
			expect(hosted.studyInputJson).toBeNull();
			expect(hosted.solveFallbackReason).toContain('Server case changed');
			await expect(controller.captureSavedCase(hosted)).resolves.toEqual({ input: text });
			expect(hosted.studyInputJson).toBe(text);
			expect(fetch).toHaveBeenCalledTimes(2);
			expect(fetch).toHaveBeenCalledWith('/api/cases/c1/case', {
				signal: undefined,
				headers: { Accept: compactType + ', ' + type + ', application/json' }
			});
		} finally {
			controller.dispose();
		}
	});

	it('restores compact routes only for the matching profile and content ID', async () => {
		const source =
			begin + JSON.stringify(network.branches[0].path.map(([x, y]) => ({ x, y }))) + end;
		const client = (profile: string, content: string) =>
			createApiClient({
				fetch: async () =>
					Response.json({ ...wire, id: id(content) }, { headers: { 'Content-Type': profile } })
			});
		await expect(
			client(compactType, source).getCaseModuleJson('c1', undefined, network)
		).resolves.toBe(source);
		for (const [profile, content] of [
			[compactType, text],
			[type, source],
			[compactType + '; profile=tellegen-routes-v1', source]
		]) {
			await expect(
				client(profile, content).getCaseModuleJson('c1', undefined, network)
			).rejects.toThrow();
		}
	});

	it('rejects unexpected, changed, duplicate and invalid paths', async () => {
		const client = (pieces: unknown = wire.pieces) =>
			createApiClient({
				fetch: async () => Response.json({ ...wire, pieces }, { headers: { 'Content-Type': type } })
			});
		await expect(client().getCaseModuleJson('c1')).rejects.toThrow('Unexpected compact');
		await expect(client().getCaseModuleJson('other', undefined, network)).rejects.toThrow(
			'Unexpected compact'
		);
		const changed = structuredClone(network);
		changed.branches[0].path[1][0] += 1e-10;
		await expect(client().getCaseModuleJson('c1', undefined, changed)).rejects.toThrow(
			'Server case changed'
		);
		for (const pieces of [
			[begin, 0],
			[begin, 0, '', 0, end],
			[begin, -1, end],
			[begin, 2, end],
			[begin, 1, end],
			[begin, 0.1, end],
			[begin, '0', end],
			[begin, 0, null]
		]) {
			await expect(client(pieces).getCaseModuleJson('c1', undefined, network)).rejects.toThrow(
				'Invalid compact'
			);
		}
	});

	it('retains plain responses and never requests paths without Web Crypto', async () => {
		const fetch = vi.fn(async (_url: string, _init?: RequestInit) => new Response(text));
		const api = createApiClient({ fetch });
		const signal = new AbortController().signal;
		await expect(api.getCaseModuleJson('c1', signal, network)).resolves.toBe(text);
		vi.stubGlobal('crypto', undefined);
		await expect(api.getCaseModuleJson('c1', signal, network)).resolves.toBe(text);
		expect(fetch).toHaveBeenLastCalledWith('/api/cases/c1/case', { signal });
	});
});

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
