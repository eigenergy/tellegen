<script lang="ts">
	import { onDestroy, onMount, untrack } from 'svelte';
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
	import { Scenario } from '#lib/water/scenario.svelte.js';

	const NAME = 'UAE';
	// Water marks: a cyan the price ramp, the selection cobalt and the line-limit colors do not use.
	const WATER = { light: [0, 122, 153], dark: [94, 214, 240] } as const;

	const app = getAppState();
	const ctrl = getController();
	const config = getUiConfig();
	const layout = getPanelLayout();

	let plants = $state.raw<SitedPlant[]>([]);
	let caseId = $state<string | null>(null);
	const scenario = new Scenario(app, ctrl);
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
			scenario.attach(local, plants);
			caseId = local.id;
			deck = layers;
			layout.show('water');
		} catch (error) {
			app.reportError(error);
		}
	});

	onDestroy(() => void scenario.free());

	// The chosen cooling goes on the map; all three are solved beside it.
	$effect(() => {
		void [scenario.site, scenario.itMw, scenario.cooling, JSON.stringify(scenario.assumptions)];
		if (caseId) untrack(() => scenario.apply());
	});
	$effect(() => {
		void [scenario.site, scenario.itMw, JSON.stringify(scenario.assumptions)];
		if (caseId) untrack(() => void scenario.compare());
	});

	function select(plant: SitedPlant) {
		if (!caseId) return;
		void ctrl.selectLocalBus(caseId, plant.bus);
		app.requestCamera({ center: [plant.lon, plant.lat], zoom: 8.5, bearing: 0, pitch: 0 });
	}

	const dark = $derived(config.theme === 'dark');
	const site = $derived(
		app.activeLocal?.network?.buses.find((bus) => bus.id === scenario.site) ?? null
	);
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
			}),
			new deck.ScatterplotLayer<{ lon: number; lat: number }>({
				id: 'data-center',
				data: site ? [site] : [],
				getPosition: (b) => [b.lon, b.lat],
				getRadius: 11,
				radiusUnits: 'pixels',
				getFillColor: dark ? [230, 234, 240] : [24, 32, 43],
				stroked: true,
				getLineColor: color,
				lineWidthUnits: 'pixels',
				getLineWidth: 4
			})
		];
	});
</script>

<SeoHead
	path="/water-visible/"
	title="UAE water and power in tellegen"
	description="Place a data center on the UAE grid and compare what each way of cooling it asks of power and water."
	socialDescription="Place a data center on the UAE grid and compare what each way of cooling it asks of power and water."
/>

<UsageObserver />
<TellegenShell extraLayers={layers} />
<StudyWorkspace />
<WaterPanel {plants} {caseId} {scenario} onselect={select} />
