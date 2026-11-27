import type { Network } from '@tellegen/engine';
import { createApiClient } from '@tellegen/svelte';

export const sites = [
	{ id: 'austin', name: 'Austin', bus: 140089, junction: '3' },
	{ id: 'round-rock', name: 'Round Rock', bus: 140283, junction: '6' }
];
export const pumpBuses = { '1': 140088, '2': 140062, '5': 140280 };

async function asset(name: string, signal: AbortSignal) {
	const response = await fetch('/examples/power-water/' + name, { signal });
	if (!response.ok) throw new Error('Could not load ' + name + ' (HTTP ' + response.status + ').');
	return response;
}

async function readDay(signal: AbortSignal) {
	const blob = await (await asset('texas7k-2020-07-15.json.gz', signal)).blob();
	const magic = new Uint8Array(await blob.slice(0, 2).arrayBuffer());
	const stream =
		magic[0] === 0x1f && magic[1] === 0x8b
			? blob.stream().pipeThrough(new DecompressionStream('gzip'))
			: blob.stream();
	const day = await new Response(stream).json();
	if (day.caseId !== 'case7000' || day.date !== '2020-07-15')
		throw new Error('Unexpected Texas7k demand profile.');
	return day as { busIds: number[]; mw: number[][] };
}

export async function loadTexasWaterModel(
	signal: AbortSignal,
	onNetwork?: (network: Network) => void
) {
	const api = createApiClient({ fetch: (input, init) => fetch(input, { ...init, signal }) });
	function unavailable(error: unknown): never {
		signal.throwIfAborted();
		throw new Error(
			'The Texas7k case is unavailable. Start Tellegen with the Texas7k grid and coordinates staged in its data directory.',
			{ cause: error }
		);
	}
	const [network, moduleJson, waterInp, day, engine] = await Promise.all([
		api
			.getNetwork('case7000')
			.catch(unavailable)
			.then((network) => {
				signal.throwIfAborted();
				if (network.id !== 'case7000' || network.synthetic_coords)
					throw new Error('The study needs the geographic Texas7k case.');
				onNetwork?.(network);
				return network;
			}),
		api.getCaseModuleJson('case7000', signal).catch(unavailable),
		asset('municipal.inp', signal).then((r) => r.text()),
		readDay(signal),
		import('@tellegen/engine/power-water')
	]);
	signal.throwIfAborted();
	const loads = new Map(network.buses.map((b) => [b.id, b.demand_mw]));
	const snapshotMw = day.busIds.map((id) => {
		const mw = loads.get(id);
		if (mw === undefined) throw new Error('Missing Texas7k demand bus ' + id);
		return mw;
	});
	const session = await engine.createPowerWaterStudy({
		grid: { moduleJson, snapshotDemandMw: network.buses.reduce((sum, b) => sum + b.demand_mw, 0) },
		background: { ...day, snapshotMw },
		waterInp,
		sites,
		pumpBuses
	});
	if (signal.aborted) {
		session.free();
		signal.throwIfAborted();
	}
	return { network, session };
}
