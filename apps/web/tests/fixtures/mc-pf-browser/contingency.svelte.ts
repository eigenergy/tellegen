import { ingestCase } from '@tellegen/engine';
import { Controller, createAppState } from '@tellegen/svelte';
import { createTellegenWebMcpAdapter } from '@tellegen/svelte/webmcp';
import { registerDocumentTellegenWebMcp } from '@tellegen/webmcp';
import { CaseAccess } from '../../../src/lib/webmcp/case-access.svelte.js';
import { PlanningActivityStore } from '../../../src/lib/webmcp/planning-activity.svelte.js';
import { bindContingencyTools } from '../../../src/lib/webmcp/contingency.js';
import { setContingencyDeck } from '../../../src/lib/contingency/input.svelte.js';

declare global {
	interface Window {
		openExample(text: string): Promise<void>;
		attachStudy(con: string | null): void;
	}
}

// Use the application's grant and worker with a small, deterministic example.
// The file controls live on this fixture alone.
const app = createAppState();
const ctrl = new Controller(app, { loadDefaultCases: false });
const access = new CaseAccess(
	ctrl,
	() => {
		throw Error('No saved workspace');
	},
	new PlanningActivityStore()
);
const adapter = createTellegenWebMcpAdapter(ctrl, undefined, undefined, access.visible);
bindContingencyTools(adapter, ctrl, access);
const watch = access.watch.bind(access);
const dispose = $effect.root(() => {
	$effect.pre(watch);
});
window.addEventListener('pagehide', dispose, { once: true });
document.querySelector<HTMLButtonElement>('#read')!.onclick = (event) =>
	access.setRead(access.offer.token, true, event);

window.openExample = async (text) => {
	const payload = await ingestCase(new TextEncoder().encode(text), 'matpower');
	payload.coords_kind = 'file';
	payload.view = {
		buses: payload.topology.buses.map((bus, n) => ({ ...bus, lon: -81 + n * 0.1, lat: 34 })),
		branches: payload.topology.branches.map((line) => ({ ...line, path: [] }))
	};
	const c = await ctrl.openBalancedModule({
		name: 'example',
		payload,
		publicExample: true,
		activate: false
	});
	c.network = {
		...payload.view,
		id: c.id,
		name: 'example',
		base_mva: payload.base_mva,
		synthetic_coords: true
	};
	app.addLocal(c);
	window.attachStudy = (con) => {
		const deck = con === null ? null : { con };
		setContingencyDeck(c, deck);
		if (deck) deck.con = 'Caller mutated the original object';
	};
	await registerDocumentTellegenWebMcp(document, adapter, { authorize: access.authorize });
};
