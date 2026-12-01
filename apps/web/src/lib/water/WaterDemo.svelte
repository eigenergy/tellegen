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
	import StudyWorkspace from '#lib/studies/StudyWorkspace.svelte';
	import Story from './Story.svelte';
	import WaterPanel from './WaterPanel.svelte';
	import { loadDay } from './day.js';
	import { loadModule, loadPlants, sitePlants, type SitedPlant } from './plants.js';
	import { Scenario } from './scenario.svelte.js';

	/** `story` presents the model as slides over the live map. */
	let { story = false }: { story?: boolean } = $props();

	const NAME = 'UAE';
	// Water marks: a cyan the price ramp, the selection cobalt and the line-limit colors do not use.
	const WATER = { light: [0, 122, 153], dark: [94, 214, 240] } as const;
	type RGB = [number, number, number];
	interface Label {
		lon: number;
		lat: number;
		text: string;
	}

	const app = getAppState();
	const ctrl = getController();
	const config = getUiConfig();
	const layout = getPanelLayout();

	let plants = $state.raw<SitedPlant[]>([]);
	let caseId = $state<string | null>(null);
	const scenario = new Scenario(app, ctrl);
	let deck = $state.raw<typeof import('@deck.gl/layers') | null>(null);

	onMount(async () => {
		// Every bus the same size, for this visit only: the plants and the data center are
		// the marks to read here, not the largest generators.
		app.preferences.update({ busSizing: 'uniform', ...(story ? { zen: true } : {}) }, false);
		try {
			const [list, day, layers] = await Promise.all([
				loadPlants(),
				loadDay(),
				import('@deck.gl/layers')
			]);
			const local =
				app.localCases.find((c) => c.label === NAME) ??
				(await ctrl.openBalancedModule({
					name: NAME,
					moduleJson: await loadModule(),
					formulation: 'dcopf'
				}));
			if (!local.network) return;
			plants = sitePlants(list, local.network);
			scenario.attach(local, plants, day);
			caseId = local.id;
			deck = layers;
			if (!story) layout.show('water');
		} catch (error) {
			app.reportError(error);
		}
	});

	onDestroy(() => void scenario.free());

	// In the slides, water moves along the supply lines and the data center pulses.
	let clock = $state(0);
	$effect(() => {
		if (!story || scenario.site === null) return;
		if (window.matchMedia('(prefers-reduced-motion: reduce)').matches) return;
		let frame = requestAnimationFrame(function tick(now) {
			clock = now / 1000;
			frame = requestAnimationFrame(tick);
		});
		return () => cancelAnimationFrame(frame);
	});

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
	/** One label per plant site, at the middle of its plants. */
	const siteLabels = $derived.by((): Label[] => {
		const sites: Record<string, SitedPlant[]> = {};
		for (const plant of plants) (sites[plant.site] ??= []).push(plant);
		return Object.entries(sites).map(([name, group]) => ({
			lon: group.reduce((sum, p) => sum + p.lon, 0) / group.length,
			lat: group.reduce((sum, p) => sum + p.lat, 0) / group.length,
			text: `${name} water plant${group.length > 1 ? 's' : ''}`
		}));
	});
	const layers = $derived.by((): Layer[] => {
		if (!deck || !caseId || app.activeLocal?.id !== caseId) return [];
		const water = [...(dark ? WATER.dark : WATER.light)] as RGB;
		const ink: RGB = dark ? [230, 234, 240] : [24, 32, 43];
		const plate: [number, number, number, number] = dark ? [27, 34, 44, 235] : [255, 255, 255, 235];
		const text = (id: string, data: Label[], color: RGB, dy = -30) =>
			new deck!.TextLayer<Label>({
				id,
				data,
				getPosition: (d) => [d.lon, d.lat],
				getText: (d) => d.text,
				getSize: 15,
				getColor: color,
				getPixelOffset: [0, dy],
				fontFamily: 'IBM Plex Sans Variable, IBM Plex Sans, sans-serif',
				fontWeight: 600,
				background: true,
				getBackgroundColor: plate,
				backgroundPadding: [7, 4],
				updateTriggers: { getColor: dark, getBackgroundColor: dark }
			});
		const supplied =
			site && scenario.cooling === 'evaporative' ? plants.filter((p) => p.capacity_m3_day) : [];
		return [
			// The public water a data center evaporates comes from these plants.
			new deck.ArcLayer<SitedPlant>({
				id: 'water-supply',
				data: supplied,
				getSourcePosition: (p) => [p.lon, p.lat],
				getTargetPosition: () => [site!.lon, site!.lat],
				getSourceColor: [...water, 220],
				getTargetColor: [...water, 220],
				getWidth: (p) => 1.5 + 0.004 * Math.sqrt(p.capacity_m3_day ?? 0),
				getHeight: 0.35,
				updateTriggers: { getTargetPosition: scenario.site, getSourceColor: dark }
			}),
			new deck.ScatterplotLayer<{ plant: SitedPlant; phase: number }>({
				id: 'water-flow',
				data: story
					? supplied.flatMap((plant) => [0, 1 / 3, 2 / 3].map((phase) => ({ plant, phase })))
					: [],
				getPosition: ({ plant, phase }) => {
					const along = (clock / 3 + phase) % 1;
					return [
						plant.lon + (site!.lon - plant.lon) * along,
						plant.lat + (site!.lat - plant.lat) * along
					];
				},
				getRadius: 5,
				radiusUnits: 'pixels',
				getFillColor: dark ? [255, 255, 255] : water,
				updateTriggers: { getPosition: clock }
			}),
			new deck.ScatterplotLayer<{ lon: number; lat: number }>({
				id: 'data-center-pulse',
				data: story && site ? [site] : [],
				getPosition: (b) => [b.lon, b.lat],
				getRadius: 14 + 22 * ((clock / 2) % 1),
				radiusUnits: 'pixels',
				filled: false,
				stroked: true,
				getLineColor: [...ink, Math.round(200 * (1 - ((clock / 2) % 1)))],
				lineWidthUnits: 'pixels',
				getLineWidth: 2,
				updateTriggers: { getRadius: clock, getLineColor: clock }
			}),
			new deck.ScatterplotLayer<SitedPlant>({
				id: 'water-plants',
				data: plants,
				getPosition: (p) => [p.lon, p.lat],
				getRadius: (p) => 7 + 0.006 * Math.sqrt(p.capacity_m3_day ?? 0),
				radiusUnits: 'pixels',
				getFillColor: water,
				stroked: true,
				getLineColor: dark ? [15, 20, 26] : [255, 255, 255],
				lineWidthUnits: 'pixels',
				getLineWidth: 2,
				pickable: true,
				onClick: ({ object }) => {
					if (object) select(object);
					return true;
				},
				updateTriggers: { getFillColor: dark, getLineColor: dark }
			}),
			new deck.ScatterplotLayer<{ lon: number; lat: number }>({
				id: 'data-center',
				data: site ? [site] : [],
				getPosition: (b) => [b.lon, b.lat],
				getRadius: 12,
				radiusUnits: 'pixels',
				getFillColor: ink,
				stroked: true,
				getLineColor: water,
				lineWidthUnits: 'pixels',
				getLineWidth: 4,
				updateTriggers: { getFillColor: dark, getLineColor: dark }
			}),
			text('water-plant-labels', siteLabels, water),
			text('data-center-label', site ? [{ ...site, text: 'Data center' }] : [], ink, 32)
		];
	});
</script>

<TellegenShell extraLayers={layers} />
{#if story}
	<Story {plants} {scenario} ready={caseId !== null} />
{:else}
	<StudyWorkspace />
	<WaterPanel {plants} {caseId} {scenario} onselect={select} />
{/if}
