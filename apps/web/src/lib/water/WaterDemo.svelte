<script lang="ts">
	import { onDestroy, onMount, untrack } from 'svelte';
	import type { Layer } from '@deck.gl/core';
	import type { IconLayerProps } from '@deck.gl/layers';
	import {
		BusColorLegend,
		MapActionBar,
		MapActionButton,
		TellegenShell,
		getAppState,
		getCommandRegistry,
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
	import type { DataCenter } from './datacenter.js';
	import { markerAtlas, type MarkerName } from './markers.js';

	/** `story` presents the model as slides over the live map. */
	let { story = false }: { story?: boolean } = $props();

	const NAME = 'UAE';
	// Water marks: a cyan the demand ramp, the selection cobalt and the line-limit colors do not use.
	const WATER = { light: [0, 122, 153], dark: [94, 214, 240] } as const;
	type RGB = [number, number, number];
	interface Label {
		lon: number;
		lat: number;
		text: string;
	}
	/** A data center at its bus's position. */
	interface Placed {
		center: DataCenter;
		lon: number;
		lat: number;
	}

	const app = getAppState();
	const ctrl = getController();
	const config = getUiConfig();
	const layout = getPanelLayout();
	const commands = getCommandRegistry();

	let plants = $state.raw<SitedPlant[]>([]);
	let caseId = $state<string | null>(null);
	const scenario = new Scenario(app, ctrl);
	let deck = $state.raw<typeof import('@deck.gl/layers') | null>(null);

	onMount(async () => {
		// Every bus the same size, for this visit only: the plants and the data centers are
		// the marks to read here, not the largest generators.
		app.preferences.update({ busSizing: 'uniform', ...(story ? { zen: true } : {}) }, false);
		// Buses are colored by demand, so the load a data center adds shows on the map.
		app.displayMode = 'demand';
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

	onDestroy(() => {
		if (app.busPlacement && app.busPlacement.caseId === caseId) app.busPlacement = null;
		void scenario.free();
	});

	// In the slides, water moves along the supply lines and the data center pulses.
	let clock = $state(0);
	$effect(() => {
		if (!story || scenario.centers.length === 0) return;
		if (window.matchMedia('(prefers-reduced-motion: reduce)').matches) return;
		let frame = requestAnimationFrame(function tick(now) {
			clock = now / 1000;
			frame = requestAnimationFrame(tick);
		});
		return () => cancelAnimationFrame(frame);
	});

	// Every data center's chosen cooling goes on the map.
	$effect(() => {
		void [JSON.stringify(scenario.centers), JSON.stringify(scenario.assumptions)];
		if (caseId) untrack(() => scenario.apply());
	});
	// The selected one's three choices are solved beside it, with the others in place.
	$effect(() => {
		void [
			scenario.selectedId,
			JSON.stringify(scenario.centers),
			JSON.stringify(scenario.assumptions)
		];
		if (caseId) untrack(() => void scenario.compare());
	});

	function select(plant: SitedPlant) {
		if (!caseId) return;
		if (plant.bus !== null) void ctrl.selectLocalBus(caseId, plant.bus);
		app.requestCamera({ center: [plant.lon, plant.lat], zoom: 8.5, bearing: 0, pitch: 0 });
	}

	// Placing a data center: one click or tap on or near a bus.
	const placing = $derived(app.busPlacement !== null);
	function togglePlacement() {
		if (app.busPlacement) {
			app.busPlacement = null;
			return;
		}
		if (!caseId) return;
		const touch = window.matchMedia('(pointer: coarse)').matches;
		app.busPlacement = {
			caseId,
			cue: `${touch ? 'Tap' : 'Click'} a bus to place a data center`,
			place: (bus) => void scenario.add(bus)
		};
	}
	onMount(() => {
		if (story) return;
		return commands.register({
			id: 'water-place-data-center',
			title: () => (app.busPlacement ? 'Stop placing a data center' : 'Place data center'),
			keywords: ['data', 'center', 'add', 'site'],
			shortcut: 'D',
			run: togglePlacement
		});
	});

	const dark = $derived(config.theme === 'dark');
	const busById = $derived(
		new Map((app.activeLocal?.network?.buses ?? []).map((bus) => [bus.id, bus]))
	);
	const placed = $derived(
		scenario.centers.flatMap((center): Placed[] => {
			const bus = busById.get(center.bus);
			return bus ? [{ center, lon: bus.lon, lat: bus.lat }] : [];
		})
	);
	/** One label per plant site, at the middle of its plants. */
	const siteLabels = $derived.by((): Label[] => {
		const sites: Record<string, SitedPlant[]> = {};
		for (const plant of plants) (sites[plant.site] ??= []).push(plant);
		return Object.entries(sites).map(([name, group]) => ({
			lon: group.reduce((sum, p) => sum + p.lon, 0) / group.length,
			lat: group.reduce((sum, p) => sum + p.lat, 0) / group.length,
			text:
				(app.compactLayout ? name : `${name} water plant${group.length > 1 ? 's' : ''}`) +
				(group.every((p) => p.bus === null) ? ', not connected' : '')
		}));
	});
	/** Each connected plant's short line to the bus it draws power from. */
	const ties = $derived(
		plants.flatMap((plant) => {
			const bus = plant.bus === null ? undefined : busById.get(plant.bus);
			return bus ? [{ plant, lon: bus.lon, lat: bus.lat }] : [];
		})
	);

	const css = (c: readonly number[]) => `rgb(${c.slice(0, 3).join(' ')})`;
	const markers = $derived(
		typeof document === 'undefined'
			? null
			: markerAtlas({
					badge: dark ? '#e6eaf0' : '#18202b',
					glyph: dark ? '#11161d' : '#ffffff',
					halo: dark ? '#0f141a' : '#ffffff',
					ring: dark ? '#8fa6ff' : '#2747b8',
					water: css(dark ? WATER.dark : WATER.light)
				})
	);

	const layers = $derived.by((): Layer[] => {
		if (!deck || !markers || !caseId || app.activeLocal?.id !== caseId) return [];
		const water = [...(dark ? WATER.dark : WATER.light)] as RGB;
		const ink: RGB = dark ? [230, 234, 240] : [24, 32, 43];
		const plate: [number, number, number, number] = dark ? [27, 34, 44, 235] : [255, 255, 255, 235];
		const compact = app.compactLayout;
		const text = (id: string, data: Label[], color: RGB, dy = -30) =>
			new deck!.TextLayer<Label>({
				id,
				data,
				getPosition: (d) => [d.lon, d.lat],
				getText: (d) => d.text,
				// Smaller on a phone, where the whole country is a few hundred pixels across.
				getSize: compact ? 12 : 15,
				getColor: color,
				getPixelOffset: [0, dy],
				fontFamily: 'IBM Plex Sans Variable, IBM Plex Sans, sans-serif',
				fontWeight: 600,
				background: true,
				getBackgroundColor: plate,
				backgroundPadding: compact ? [5, 3] : [7, 4],
				updateTriggers: { getColor: dark, getBackgroundColor: dark, getSize: compact }
			});
		const selectedId = scenario.selectedId;
		// deck.gl makes a texture from a canvas, but types iconAtlas as a URL or a Texture.
		const atlas = markers.canvas as unknown as IconLayerProps['iconAtlas'];
		const supplied = plants.filter((p) => p.bus !== null && p.capacity_m3_day);
		const supply = placed
			.filter(({ center }) => center.cooling === 'evaporative')
			.flatMap((site) => supplied.map((plant) => ({ plant, site })));
		const sites = placed.map(({ center }) => `${center.id}@${center.bus}`).join();
		return [
			// The public water a data center evaporates comes from these plants.
			new deck.ArcLayer<(typeof supply)[number]>({
				id: 'water-supply',
				data: supply,
				getSourcePosition: ({ plant }) => [plant.lon, plant.lat],
				getTargetPosition: ({ site }) => [site.lon, site.lat],
				getSourceColor: [...water, 150],
				getTargetColor: [...water, 150],
				getWidth: ({ plant }) => 1 + 0.0025 * Math.sqrt(plant.capacity_m3_day ?? 0),
				getHeight: 0.35,
				updateTriggers: { getTargetPosition: sites, getSourceColor: dark, getTargetColor: dark }
			}),
			new deck.ScatterplotLayer<(typeof supply)[number] & { phase: number }>({
				id: 'water-flow',
				data: story
					? supply.flatMap((s) => [0, 1 / 3, 2 / 3].map((phase) => ({ ...s, phase })))
					: [],
				getPosition: ({ plant, site, phase }) => {
					const along = (clock / 3 + phase) % 1;
					return [
						plant.lon + (site.lon - plant.lon) * along,
						plant.lat + (site.lat - plant.lat) * along
					];
				},
				getRadius: 5,
				radiusUnits: 'pixels',
				getFillColor: dark ? [255, 255, 255] : water,
				updateTriggers: { getPosition: clock }
			}),
			// Each plant's tie to the bus it draws power from.
			new deck.LineLayer<(typeof ties)[number]>({
				id: 'water-plant-ties',
				data: ties,
				getSourcePosition: ({ plant }) => [plant.lon, plant.lat],
				getTargetPosition: (tie) => [tie.lon, tie.lat],
				getColor: [...water, 235],
				getWidth: 3,
				widthUnits: 'pixels',
				updateTriggers: { getColor: dark }
			}),
			new deck.ScatterplotLayer<Placed>({
				id: 'data-center-pulse',
				data: story ? placed : [],
				getPosition: (p) => [p.lon, p.lat],
				getRadius: 24 + 22 * ((clock / 2) % 1),
				radiusUnits: 'pixels',
				filled: false,
				stroked: true,
				getLineColor: [...ink, Math.round(200 * (1 - ((clock / 2) % 1)))],
				lineWidthUnits: 'pixels',
				getLineWidth: 2,
				updateTriggers: { getRadius: clock, getLineColor: clock }
			}),
			new deck.IconLayer<SitedPlant>({
				id: 'water-plants',
				data: plants,
				getPosition: (p) => [p.lon, p.lat],
				iconAtlas: atlas,
				iconMapping: markers.mapping,
				getIcon: (p): MarkerName => (p.bus === null ? 'plant-off' : 'plant'),
				getSize: (p) => 14 + 0.008 * Math.sqrt(p.capacity_m3_day ?? 0),
				sizeUnits: 'pixels',
				pickable: true,
				onClick: ({ object }) => {
					if (object && !app.busPlacement) select(object);
					return true;
				},
				updateTriggers: { getIcon: dark }
			}),
			new deck.IconLayer<Placed>({
				id: 'data-center',
				data: placed,
				getPosition: (p) => [p.lon, p.lat],
				iconAtlas: atlas,
				iconMapping: markers.mapping,
				getIcon: ({ center }): MarkerName =>
					center.id === selectedId ? 'center-selected' : 'center',
				getSize: ({ center }) => (center.id === selectedId ? 46 : 40),
				sizeUnits: 'pixels',
				pickable: true,
				onClick: ({ object }) => {
					if (object && !app.busPlacement) scenario.selectedId = object.center.id;
					return true;
				},
				updateTriggers: { getIcon: [dark, selectedId], getSize: selectedId }
			}),
			text('water-plant-labels', siteLabels, water),
			text(
				'data-center-label',
				placed.map(({ center, lon, lat }) => ({ lon, lat, text: `Data center ${center.id}` })),
				ink,
				36
			)
		];
	});
</script>

<TellegenShell extraLayers={layers} />
{#if story}
	<Story {plants} {scenario} ready={caseId !== null} />
{:else}
	<StudyWorkspace />
	<WaterPanel {plants} {caseId} {scenario} onselect={select} />
	<MapActionBar label="Map actions">
		<div class="legend">
			{#if caseId && app.activeLocal?.id === caseId}<BusColorLegend compact />{/if}
		</div>
		<MapActionButton
			label="Place data center"
			pressedLabel="Cancel"
			shortcut="D"
			pressedShortcut="Esc"
			pressed={placing}
			disabled={!caseId}
			onclick={togglePlacement}
		>
			{#snippet icon()}
				<svg viewBox="0 0 18 18" fill="none" stroke="currentColor" stroke-width="1.8">
					{#if placing}
						<circle cx="9" cy="9" r="5" /><path d="M9 1.5v3.5M9 13v3.5M1.5 9H5M13 9h3.5" />
					{:else}
						<path d="M9 3.5v11M3.5 9h11" stroke-linecap="round" />
					{/if}
				</svg>
			{/snippet}
		</MapActionButton>
		{#if scenario.selected && !placing}
			{@const center = scenario.selected}
			<div class="aside">
				<MapActionButton
					tone="plain"
					label={app.compactLayout ? 'Remove' : `Remove data center ${center.id}`}
					ariaLabel={`Remove data center ${center.id}`}
					onclick={() => scenario.remove(center.id)}
				>
					{#snippet icon()}
						<svg viewBox="0 0 18 18" fill="none" stroke="currentColor" stroke-width="1.8">
							<path d="M4.5 4.5l9 9M13.5 4.5l-9 9" stroke-linecap="round" />
						</svg>
					{/snippet}
				</MapActionButton>
			</div>
		{/if}
	</MapActionBar>
{/if}

<style>
	/* The key keeps its width while the case loads, so the bar does not shift. */
	.legend {
		width: 150px;
		min-height: 40px;
	}
	/* Above the bar's right end, where the placement cue would be, so the bar keeps its size. */
	.aside {
		position: absolute;
		right: 0;
		bottom: calc(100% + 8px);
		border-radius: var(--radius-control);
		background: var(--panel);
		box-shadow: var(--elev-menu);
		animation: aside-in var(--dur-med) var(--ease-out);
	}
	@keyframes aside-in {
		from {
			opacity: 0;
		}
	}
	@media (max-width: 760px) {
		.legend {
			width: 104px;
		}
	}
</style>
