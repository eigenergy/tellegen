<script lang="ts">
	import { onMount } from 'svelte';
	import type { Layer } from '@deck.gl/core';
	import {
		TellegenShell,
		getAppState,
		getController,
		getPanelLayout,
		getUiConfig
	} from '@tellegen/svelte';
	import UsageObserver from '#lib/analytics/UsageObserver.svelte';
	import SeoHead from '#lib/components/SeoHead.svelte';
	import StudyWorkspace from '#lib/studies/StudyWorkspace.svelte';
	import WaterPanel from '#lib/water/WaterPanel.svelte';
	import { loadModule, loadPlants, sitePlants, type SitedPlant } from '#lib/water/plants.js';

	const NAME = 'UAE';
	// Water marks: a cyan the price ramp, the selection cobalt and the line-limit colors do not use.
	const WATER = { light: [0, 122, 153], dark: [94, 214, 240] } as const;

	const app = getAppState();
	const ctrl = getController();
	const config = getUiConfig();
	const layout = getPanelLayout();

	let plants = $state.raw<SitedPlant[]>([]);
	let caseId = $state<string | null>(null);
	let kwhPerM3 = $state(3.1);
	let deck = $state.raw<typeof import('@deck.gl/layers') | null>(null);

	onMount(async () => {
		try {
			const [list, layers] = await Promise.all([loadPlants(), import('@deck.gl/layers')]);
			const local =
				app.localCases.find((c) => c.label === NAME) ??
				(await ctrl.openBalancedModule({
					name: NAME,
					moduleJson: await loadModule(),
					formulation: 'dcopf'
				}));
			if (!local.network) return;
			plants = sitePlants(list, local.network);
			caseId = local.id;
			deck = layers;
			layout.show('water');
		} catch (error) {
			app.reportError(error);
		}
	});

	function select(plant: SitedPlant) {
		if (!caseId) return;
		void ctrl.selectLocalBus(caseId, plant.bus);
		app.requestCamera({ center: [plant.lon, plant.lat], zoom: 8.5, bearing: 0, pitch: 0 });
	}

	const dark = $derived(config.theme === 'dark');
	const layers = $derived.by((): Layer[] => {
		if (!deck || !caseId || app.activeLocal?.id !== caseId) return [];
		const color = [...(dark ? WATER.dark : WATER.light)] as [number, number, number];
		return [
			new deck.ScatterplotLayer<SitedPlant>({
				id: 'water-plants',
				data: plants,
				getPosition: (p) => [p.lon, p.lat],
				getRadius: (p) => 12 + 0.012 * Math.sqrt(p.capacity_m3_day ?? 0),
				radiusUnits: 'pixels',
				filled: false,
				stroked: true,
				getLineColor: color,
				lineWidthUnits: 'pixels',
				getLineWidth: 3,
				pickable: true,
				onClick: ({ object }) => {
					if (object) select(object);
					return true;
				},
				updateTriggers: { getLineColor: dark }
			})
		];
	});
</script>

<SeoHead
	path="/water-visible/"
	title="UAE water and power · tellegen"
	description="The UAE grid with its water plants and the electricity price at each."
	socialDescription="The UAE grid with its water plants and the electricity price at each."
/>

<UsageObserver />
<TellegenShell extraLayers={layers} />
<StudyWorkspace />
<WaterPanel {plants} {caseId} bind:kwhPerM3 onselect={select} />
