import {
	acScenarioMetrics,
	diagnoseLoadService,
	exportNetworkCase,
	solveAcScenario,
	type ResolvedSettings,
	type ScenarioMetrics,
	type LoadServiceReport,
	createStudy,
	ingestCase,
	solveAcOpfModule,
	type Network,
	type Solution,
	type SolveResponse
} from '@tellegen/engine';

declare global {
	interface Window {
		checkAcScenario(
			text: string,
			wasmUrl: string
		): Promise<{
			baseline: ScenarioMetrics;
			repeated: ScenarioMetrics;
			edited: ScenarioMetrics;
			reopened: ScenarioMetrics;
			exchanged: ScenarioMetrics;
			applied: SolveResponse;
			diagnosis: LoadServiceReport;
		}>;
		prepareAcOpfInstance(text: string): Promise<string>;
		prepareBackendTransmissionCase(text: string): Promise<{
			moduleJson: string;
			network: Network;
			solution: Solution;
			nGen: number;
		}>;
		solveAcOpfCase(text: string, wasmUrl: string): Promise<SolveResponse>;
	}
}

// The server API returns the same network, cached DC result, and retained
// PowerIO module separately. Build consistent data through the real importer.
window.prepareBackendTransmissionCase = async (text) => {
	const input = await ingestCase(new TextEncoder().encode(text), 'matpower');
	const study = await createStudy(input.module_json, 'dcopf');
	try {
		const buses = input.topology.buses.map((bus, index) => ({
			...bus,
			lon: -81.1 + index * 0.1,
			lat: 34 + (index % 2) * 0.1
		}));
		return {
			moduleJson: input.module_json,
			nGen: input.n_gen,
			network: {
				id: 'transmission',
				name: 'Transmission test',
				base_mva: input.base_mva,
				synthetic_coords: true,
				buses,
				branches: input.topology.branches.map((branch) => ({
					...branch,
					path: [branch.from, branch.to].map((id) => {
						const bus = buses.find((candidate) => candidate.id === id)!;
						return [bus.lon, bus.lat] as [number, number];
					})
				}))
			},
			solution: await study.currentSolution()
		};
	} finally {
		study.free();
	}
};

// Produce a canonical instance through PowerIO's existing Study boundary,
// rather than hand-maintaining a second serializer in the browser tests.
window.prepareAcOpfInstance = async (text) => {
	const input = await ingestCase(new TextEncoder().encode(text), 'matpower');
	const study = await createStudy(input.module_json, 'socwr');
	try {
		return await study.saveInstanceModule();
	} finally {
		study.free();
	}
};

// The external corpus exercises the production importer and disposable worker.
window.solveAcOpfCase = async (text, wasmUrl) => {
	const input = await ingestCase(new TextEncoder().encode(text), 'matpower');
	return solveAcOpfModule(wasmUrl, input.module_json);
};

window.checkAcScenario = async (text, url) => {
	const module = await window.prepareAcOpfInstance(text);
	const settings: ResolvedSettings = {
		version: 1,
		calculation: 'acopf',
		effective: {},
		overrides: {},
		engine_defaults: {},
		baseline: {}
	};
	const edits = { deltas: { '2': 10, '3': 5 }, rates: { '3': 5 } };
	const baseline = await acScenarioMetrics(url, module, {}, settings);
	const edited = await acScenarioMetrics(url, module, edits, settings);
	const applied = await solveAcScenario(url, module, edits, settings);
	const reopened = await acScenarioMetrics(url, applied.moduleJson, {}, settings);
	const exported = await exportNetworkCase(module, edits, 'matpower');
	const restored = await ingestCase(new TextEncoder().encode(exported.text), 'matpower');
	const exchanged = await acScenarioMetrics(url, restored.module_json, {}, settings);
	const repeated = await acScenarioMetrics(url, module, {}, settings);
	const diagnosis = await diagnoseLoadService(
		module,
		'acopf',
		{ deltas: { '2': 500 } },
		settings,
		url
	);
	return { baseline, edited, reopened, exchanged, repeated, applied: applied.response, diagnosis };
};
