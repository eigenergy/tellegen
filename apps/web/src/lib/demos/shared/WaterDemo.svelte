<script lang="ts">
	import { trackUsage } from '#lib/analytics/client.js';
	import { onDestroy, onMount, tick, untrack } from 'svelte';
	import type { Layer } from '@deck.gl/core';
	import type { IconLayerProps } from '@deck.gl/layers';
	import {
		BusColorLegend,
		MapActionBar,
		MapActionButton,
		LearnMore,
		TellegenShell,
		getAppState,
		getCommandRegistry,
		getController,
		getPanelLayout,
		getUiConfig,
		plainBasemap,
		Tour,
		type MapTheme
	} from '@tellegen/svelte';
	import { DisplayControls } from '@tellegen/svelte/components';
	import type { LocalCase } from '@tellegen/svelte';
	import StudyWorkspace from '#lib/studies/StudyWorkspace.svelte';
	import { StudyWorkspace as Workspace } from '#lib/studies/workspace.svelte.js';
	import type { TellegenToolActivityEvent } from '@tellegen/webmcp';
	import AgentStatus from '#lib/webmcp/AgentStatus.svelte';
	import TellegenWebMcp from '#lib/webmcp/TellegenWebMcp.svelte';
	import Story from './Story.svelte';
	import WaterPanel from './WaterPanel.svelte';
	import { dayTotals, type HourTotals } from './hour.js';
	import { busesOf, sitePlants, type SitedPlant } from './plants.js';
	import type { Region } from './region.js';
	import { Scenario } from './scenario.svelte.js';
	import { fitCamera, type Bounds } from './camera.js';
	import type { DataCenter } from './datacenter.js';
	import { markerAtlas, type MarkerName } from './markers.js';
	import { waterKind, type WaterFeature, type WaterKind } from './water.js';

	/** The regions shown, the first one first. `story` presents them as slides over the
	 * live map, one region after the other. */
	let {
		regions,
		story = false,
		event = null
	}: {
		regions: readonly Region[];
		story?: boolean;
		/** Where and when the talk is given, for the title slide. */
		event?: string | null;
	} = $props();

	/** A region once its case is open. */
	interface Loaded {
		local: LocalCase;
		plants: SitedPlant[];
		day: HourTotals[];
	}
	// Water marks: a cyan the demand ramp, the selection cobalt and the line-limit colors do not use.
	const WATER = { light: [0, 122, 153], dark: [94, 214, 240] } as const;
	type RGB = [number, number, number];
	interface Label {
		lon: number;
		lat: number;
		text: string;
		dx: number;
		dy: number;
		/** Higher wins where labels would overlap. */
		priority: number;
	}
	/** A plant's square: at its bus, `reach` pixels out at `angle` degrees. */
	interface PlantMark {
		plant: SitedPlant;
		lon: number;
		lat: number;
		angle: number;
		reach: number;
	}
	/** A data center at its bus's position. */
	interface Placed {
		center: DataCenter;
		lon: number;
		lat: number;
	}

	const app = getAppState();
	const ctrl = getController();
	const workspace = new Workspace(ctrl);
	let activities = $state.raw<TellegenToolActivityEvent[]>([]);
	const config = getUiConfig();
	const layout = getPanelLayout();
	const scalesOnMap = $derived(layout.keyOnMap && !app.zen && ctrl.drawnOnMap);
	// Below the minimum room for a scale, a placement row and a useful map,
	// keep the controls in the Water panel. Closing it gives the map the space.
	const inPanel = $derived(
		!app.zen &&
			(layout.compact
				? !!layout.drawer &&
					(layout.viewportWidth < 370 ||
						layout.viewportHeight - app.headerInset - app.sheetInset < 320)
				: layout.visible('water') &&
					layout.viewportWidth - layout.dockWidth('left') - layout.dockWidth('right') < 530)
	);
	const commands = getCommandRegistry();

	// One scenario per region, from the start, so the panel and the slides have one to read.
	const scenarios = untrack(() =>
		Object.fromEntries(regions.map((r) => [r.id, new Scenario(app, ctrl, r)]))
	);
	let loaded = $state.raw<Partial<Record<Region['id'], Loaded>>>({});
	let activeId = $state(untrack(() => regions[0].id));
	const region = $derived(regions.find((r) => r.id === activeId)!);
	const scenario = $derived(scenarios[activeId]);
	const current = $derived(loaded[activeId] ?? null);
	const plants = $derived(current?.plants ?? []);
	const dayHours = $derived(current?.day ?? []);
	/** The active region's case, once it is open and on the map. */
	const caseId = $derived(
		!app.studyView && current && app.activeLocal?.id === current.local.id ? current.local.id : null
	);
	let deck = $state.raw<typeof import('@deck.gl/layers') | null>(null);
	let labelLayer = $state.raw<typeof import('./labels.js') | null>(null);

	/** Open one region's case; on the map at once if it is the active region. */
	async function open(r: Region) {
		const data = await r.load();
		const active = r.id === untrack(() => activeId);
		const local =
			app.localCases.find((c) => c.label === r.name) ??
			(await ctrl.openBalancedModule({
				publicExample: true,
				name: r.name,
				moduleJson: data.moduleJson,
				formulation: 'dcopf',
				activate: active,
				frame: false
			}));
		// A case not on the map yet has no network; its module has the buses' places.
		const buses = local.network?.buses ?? busesOf(data.moduleJson);
		const plants = sitePlants(data.plants, buses);
		const scenario = scenarios[r.id];
		scenario.attach(local, plants, data.day, data.precomputed, data.water);
		const day = local.studyInputJson ? dayTotals(local.studyInputJson, scenario.day!) : [];
		// The page opens with one data center placed, so the numbers are there at once.
		if (!story && scenario.centers.length === 0) scenario.reset();
		loaded = { ...loaded, [r.id]: { local, plants, day } };
		return buses;
	}

	/** Show region `id`: its case on the map and its scenario in the panel. */
	function activate(id: Region['id']) {
		activeId = id;
		const l = loaded[id];
		if (!l) return;
		const added = app.localCases.find((c) => c.id === l.local.id);
		if (added) {
			if (app.activeLocalId !== added.id) ctrl.activateLocal(added);
		} else ctrl.addAndActivateLocal(l.local, { frame: false });
	}

	onMount(async () => {
		// Every bus the same size, for this visit only: the plants and the data centers are
		// the marks to read here, not the largest generators.
		app.preferences.update({ busSizing: 'uniform', ...(story ? { zen: true } : {}) }, false);
		// Buses are colored by demand, so the load a data center adds shows on the map.
		app.displayMode = 'demand';
		try {
			const [layers, extra] = await Promise.all([import('@deck.gl/layers'), import('./labels.js')]);
			deck = layers;
			labelLayer = extra;
			// The first region first; the others after it, while it is on screen.
			for (const r of regions) {
				const buses = await open(r);
				if (r.id === activeId) activate(r.id);
				if (r !== regions[0]) continue;
				if (!story) layout.show('water');
				if (story || !buses.length) {
					app.requestCamera({ ...r.camera, bearing: 0, pitch: 0 });
					continue;
				}
				// Follow the usable viewport on rotation and drawer changes until
				// the user pans, zooms or focuses a plant. Hourly solves do not move it.
				await tick();
				if (caseId && caseId === loaded[r.id]?.local.id) void app.requestFrame(caseId);
			}
		} catch (error) {
			app.reportError(error);
		}
	});

	// This page reads at a larger scale on wide screens (see the style below); the mark
	// keeps that scale to this page.
	onMount(() => {
		if (story) return;
		document.documentElement.dataset.page = 'water-demo';
		return () => delete document.documentElement.dataset.page;
	});

	onDestroy(() => {
		if (app.busPlacement && app.busPlacement.caseId === caseId) app.busPlacement = null;
		for (const s of Object.values(scenarios)) void s.free();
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

	// Every data center's chosen cooling goes on the map, and the selected one's choices are
	// solved over the day with the others in place. A change of cooling or selection starts
	// at once (its hours are usually solved already); a load or assumption being typed or
	// dragged waits until it pauses, and the work for a value passed over is dropped.
	let settled = '';
	$effect(() => {
		const sizes = JSON.stringify([scenario.centers.map((c) => c.itMw), scenario.assumptions]);
		const sites = scenario.centers.map((c) => `${c.id}@${c.bus}`).join();
		void [scenario.selectedId, scenario.centers.map((c) => c.cooling).join(), scenario.live];
		if (!caseId) return;
		const run = () => {
			settled = sites + sizes;
			scenario.apply();
			// The slides solve their fixed sites in Story. Outcomes and hourly prices belong to the panel.
			if (!story) void scenario.compare();
		};
		// Only a changed size or assumption waits: placing, removing and choosing run at once.
		const previous = untrack(() => settled);
		if (previous === sites + sizes || !previous.startsWith(sites + '[')) return untrack(run);
		const s = scenario;
		untrack(() => s.wait());
		const timer = setTimeout(run, 180);
		return () => clearTimeout(timer);
	});

	function select(plant: SitedPlant) {
		trackUsage('feature.water');
		if (!caseId) return;
		if (plant.bus !== null) void ctrl.selectLocalBus(caseId, plant.bus);
		frame([plant.lon, plant.lat, plant.lon, plant.lat], 8.5);
	}

	/** Keep the selected plant in the map area above the action bar
	 * and clear of the open panel. A sheet can still be sliding into place. */
	function frame(bounds: Bounds, zoom: number) {
		const map = document.querySelector('.maplibregl-map')?.getBoundingClientRect() ?? {
			left: 0,
			top: 0,
			right: innerWidth,
			bottom: innerHeight
		};
		const height = layout.mapActionHeight;
		const pad = app.compactLayout ? 16 : 32;
		const top = Math.max(layout.top, app.headerInset + layout.keyInset) + pad;
		const box = {
			left: map.left + (app.compactLayout ? 0 : layout.dockWidth('left')) + pad,
			right: map.right - (app.compactLayout ? 0 : layout.dockWidth('right')) - pad,
			top,
			bottom: Math.max(top + 64, map.bottom - app.sheetInset - height - 2 * pad)
		};
		app.requestCamera({ ...fitCamera(bounds, box, map, zoom), bearing: 0, pitch: 0 });
	}

	// Placing a data center: one click or tap on or near a bus.
	const placing = $derived(app.busPlacement !== null);
	// Expose the map while choosing a bus. A different tab opened in the
	// meantime takes precedence over restoring the earlier sheet.
	$effect(() => {
		if (story || !placing || !layout.compact) return;
		const drawer = untrack(() => layout.drawer);
		if (!drawer) return;
		layout.drawer = null;
		return () => {
			if (layout.compact && !layout.drawer && !app.zen && app.activeLocal?.id === caseId)
				layout.drawer = drawer;
		};
	});
	// Opening a different sheet can hide the only Cancel control. Leave
	// that sheet open and let the next tap select equipment normally.
	$effect(() => {
		if (!story && placing && (!caseId || (layout.compact && inPanel && layout.drawer !== 'water')))
			app.busPlacement = null;
	});
	function togglePlacement() {
		trackUsage('feature.water');
		if (app.busPlacement) {
			app.busPlacement = null;
			return;
		}
		if (!caseId) return;
		const touch = window.matchMedia('(pointer: coarse)').matches;
		app.busPlacement = {
			caseId,
			cue: `${touch ? 'Tap' : 'Click'} a substation to place a data center`,
			place: (bus) => void scenario.add(bus)
		};
	}
	onMount(() => {
		if (story) return;
		return commands.registerSource(() =>
			caseId
				? [
						{
							id: 'water-place-data-center',
							title: () => (app.busPlacement ? 'Stop placing a data center' : 'Place data center'),
							keywords: ['data', 'center', 'add', 'site'],
							shortcut: 'D',
							run: togglePlacement
						}
					]
				: []
		);
	});

	const dark = $derived(config.theme === 'dark');
	/** Sea and the land around the UAE, served from this site: the map still reads when a
	 * venue's network blocks or slows the basemap hosts. */
	const offlineBasemap = (theme: MapTheme) =>
		plainBasemap(
			theme,
			typeof location === 'undefined' || !region.land
				? undefined
				: new URL(region.land, location.href).href
		);
	const busById = $derived(
		new Map((app.activeLocal?.network?.buses ?? []).map((bus) => [bus.id, bus]))
	);
	const placed = $derived(
		scenario.centers.flatMap((center): Placed[] => {
			const bus = busById.get(center.bus);
			return bus ? [{ center, lon: bus.lon, lat: bus.lat }] : [];
		})
	);
	const plantSize = (p: SitedPlant) => 14 + 0.008 * Math.sqrt(p.capacity_m3_day ?? 0);
	/** Each plant's square, drawn a short way out from the bus it draws power from with
	 * a tie back to it, so the link shows at any zoom. Plants on one bus fan out; a
	 * plant with no bus sits where it is. */
	const marks = $derived.by((): PlantMark[] => {
		const byBus: Record<number, { plant: SitedPlant; angle: number }[]> = {};
		const loose: PlantMark[] = [];
		for (const plant of plants) {
			const bus = plant.bus === null ? undefined : busById.get(plant.bus);
			if (!bus) {
				loose.push({ plant, lon: plant.lon, lat: plant.lat, angle: 0, reach: 0 });
				continue;
			}
			const dx = (plant.lon - bus.lon) * Math.cos((bus.lat * Math.PI) / 180);
			const dy = plant.lat - bus.lat;
			const angle = Math.hypot(dx, dy) < 1e-4 ? 90 : (Math.atan2(dy, dx) * 180) / Math.PI;
			(byBus[bus.id] ??= []).push({ plant, angle });
		}
		const tied = Object.entries(byBus).flatMap(([id, group]) => {
			const bus = busById.get(+id)!;
			group.sort((a, b) => a.angle - b.angle);
			const mid = group.reduce((sum, g) => sum + g.angle, 0) / group.length;
			return group.map(({ plant }, i) => ({
				plant,
				lon: bus.lon,
				lat: bus.lat,
				angle: group.length > 1 ? mid + (i - (group.length - 1) / 2) * 60 : group[0].angle,
				reach: plantSize(plant) / 2 + (group.length > 1 ? 18 : 10)
			}));
		});
		return [...tied, ...loose];
	});
	const offset = (m: PlantMark): [number, number] => [
		Math.cos((m.angle * Math.PI) / 180) * m.reach,
		-Math.sin((m.angle * Math.PI) / 180) * m.reach
	];
	const loose = (group: PlantMark[]) => group.every((m) => m.plant.bus === null);
	/** One label per plant site, its short name, over the site's first square. */
	const siteLabels = $derived.by((): Label[] => {
		const sites: Record<string, PlantMark[]> = {};
		for (const mark of marks) (sites[mark.plant.site] ??= []).push(mark);
		return Object.entries(sites).map(([name, group]) => {
			const [x, y] = offset(group[0]);
			return {
				lon: group[0].lon,
				lat: group[0].lat,
				text: name + (loose(group) ? ', not connected' : ''),
				dx: x,
				dy: y - plantSize(group[0].plant) / 2 - 14,
				// A plant off the grid is the point of its label, so it outranks the others.
				priority: loose(group)
					? 900
					: Math.min(999, group.reduce((sum, m) => sum + (m.plant.capacity_m3_day ?? 0), 0) / 1e4)
			};
		});
	});

	/** The water network on the map: its mains, then its pumps, tanks, plants and the sites
	 * it delivers to. */
	const network = $derived.by(() => {
		const features = scenario.water?.features ?? [];
		const pipes: [number, number][][] = [];
		const points: { position: [number, number]; kind: WaterKind }[] = [];
		for (const f of features as WaterFeature[]) {
			const kind = waterKind(f);
			if (kind === 'pipe' && f.geometry.type === 'LineString') pipes.push(f.geometry.coordinates);
			// Plants the region lists are drawn with their own markers.
			else if (kind === 'plant' && plants.length) continue;
			else if (kind && f.geometry.type === 'Point')
				points.push({ position: f.geometry.coordinates, kind });
		}
		return { pipes, points };
	});
	const POINT_RADIUS: Record<WaterKind, number> = { pipe: 0, pump: 3, site: 4, tank: 5, plant: 6 };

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
		if (!deck || !labelLayer || !markers || !caseId || app.activeLocal?.id !== caseId) return [];
		const water = [...(dark ? WATER.dark : WATER.light)] as RGB;
		const ink: RGB = dark ? [230, 234, 240] : [24, 32, 43];
		const plate: [number, number, number, number] = dark ? [27, 34, 44, 235] : [255, 255, 255, 235];
		const compact = app.compactLayout;
		const selectedId = scenario.selectedId;
		// deck.gl makes a texture from a canvas, but types iconAtlas as a URL or a Texture.
		const atlas = markers.canvas as unknown as IconLayerProps['iconAtlas'];
		// Connect each site to its modeled delivery point. The day allocates
		// electricity to buses, not cubic meters to individual source plants.
		const supply = placed.flatMap((site) => {
			const { center } = site;
			if (center.cooling !== 'evaporative' || (!story && center.id !== selectedId)) return [];
			const point = scenario.supply.siteOf(center.bus);
			return point && !point.local ? [{ point, site }] : [];
		});
		const paper: RGB = dark ? [17, 22, 29] : [255, 255, 255];
		return [
			// The water network: mains, then pumps, tanks, plants and delivery sites.
			new deck.PathLayer<[number, number][]>({
				id: 'water-mains',
				data: network.pipes,
				getPath: (path) => path,
				getColor: [...water, 170],
				getWidth: 2,
				widthUnits: 'pixels',
				widthMinPixels: 1.5,
				updateTriggers: { getColor: dark }
			}),
			new deck.ScatterplotLayer<(typeof network.points)[number]>({
				id: 'water-points',
				data: network.points,
				getPosition: (d) => d.position,
				getRadius: (d) => POINT_RADIUS[d.kind],
				radiusUnits: 'pixels',
				stroked: true,
				getFillColor: (d) => (d.kind === 'site' ? paper : water),
				getLineColor: (d) => (d.kind === 'site' ? water : paper),
				lineWidthUnits: 'pixels',
				getLineWidth: 1.5,
				updateTriggers: { getFillColor: dark, getLineColor: dark }
			}),
			// Schematic connection from the water network to the computing load.
			new deck.ArcLayer<(typeof supply)[number]>({
				id: 'water-supply',
				data: supply,
				getSourcePosition: ({ point }) => [point.lon, point.lat],
				getTargetPosition: ({ site }) => [site.lon, site.lat],
				getSourceColor: [...water, 120],
				getTargetColor: [...water, 120],
				getWidth: 2,
				getHeight: 0.35,
				updateTriggers: {
					getSourceColor: dark,
					getTargetColor: dark
				}
			}),
			new deck.ScatterplotLayer<(typeof supply)[number] & { phase: number }>({
				id: 'water-flow',
				data: story
					? supply.flatMap((s) => [0, 1 / 3, 2 / 3].map((phase) => ({ ...s, phase })))
					: [],
				getPosition: ({ point, site, phase }) => {
					const along = (clock / 3 + phase) % 1;
					return [
						point.lon + (site.lon - point.lon) * along,
						point.lat + (site.lat - point.lat) * along
					];
				},
				getRadius: 5,
				radiusUnits: 'pixels',
				getFillColor: dark ? [255, 255, 255] : water,
				updateTriggers: { getPosition: clock }
			}),
			// Each plant's tie to the bus it draws power from.
			new deck.IconLayer<PlantMark>({
				id: 'water-plant-ties',
				data: marks.filter((m) => m.reach > 0),
				getPosition: (m) => [m.lon, m.lat],
				iconAtlas: atlas,
				iconMapping: markers.mapping,
				getIcon: (): MarkerName => 'tie',
				// The tie icon is eight times as long as it is thick.
				getSize: (m) => m.reach / 8,
				getAngle: (m) => m.angle,
				sizeUnits: 'pixels',
				updateTriggers: { getSize: marks, getAngle: marks }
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
			new deck.IconLayer<PlantMark>({
				id: 'water-plants',
				data: marks,
				getPosition: (m) => [m.lon, m.lat],
				getPixelOffset: offset,
				iconAtlas: atlas,
				iconMapping: markers.mapping,
				getIcon: (m): MarkerName => (m.plant.bus === null ? 'plant-off' : 'plant'),
				getSize: (m) => plantSize(m.plant),
				sizeUnits: 'pixels',
				pickable: true,
				onClick: ({ object }) => {
					if (object && !app.busPlacement) select(object.plant);
					return true;
				},
				updateTriggers: { getIcon: dark, getPixelOffset: marks }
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
			// Labels never overlap; data center labels win over plant labels.
			new labelLayer.UnclutteredTextLayer({
				id: 'water-labels',
				covered: {
					left: compact || app.zen ? 0 : layout.dockWidth('left') + 16,
					right: compact || app.zen ? 0 : layout.dockWidth('right') + 16,
					top: app.headerInset + layout.keyInset + 4,
					bottom:
						Math.max(app.sheetInset, app.dockInset) + layout.mapActionHeight + (placing ? 56 : 8)
				},
				data: [
					...siteLabels.map((label) => ({ ...label, color: water })),
					...placed.map(({ center, lon, lat }) => ({
						lon,
						lat,
						text: `Data center ${center.id}`,
						dx: 0,
						dy: 42,
						priority: 1000,
						color: ink
					}))
				],
				// A data center's own marker stays clear of every label.
				obstacles: placed.map(({ center, lon, lat }) => ({
					lon,
					lat,
					half: center.id === selectedId ? 23 : 20
				})),
				// Smaller on a phone, where the whole country is a few hundred pixels across.
				getSize: compact ? 12 : 15,
				fontFamily: 'IBM Plex Sans Variable, IBM Plex Sans, sans-serif',
				fontWeight: 600,
				background: true,
				getBackgroundColor: plate,
				backgroundPadding: compact ? [5, 3] : [7, 4],
				updateTriggers: { getBackgroundColor: dark }
			})
		];
	});
</script>

{#snippet headerStatus()}<AgentStatus {activities} />{/snippet}
<TellegenShell
	headerStatus={story ? undefined : headerStatus}
	extraLayers={layers}
	{offlineBasemap}
	networkPanel={story ? {} : { open: false, followSelection: false }}
/>
{#if story}
	<Story
		demos={regions.map((r) => ({
			region: r,
			scenario: scenarios[r.id],
			plants: loaded[r.id]?.plants ?? [],
			ready: loaded[r.id] !== undefined
		}))}
		active={activeId}
		ready={caseId !== null}
		onregion={activate}
		{event}
	/>
{:else}
	<TellegenWebMcp {workspace} bind:activities />
	<StudyWorkspace {workspace} />
	{#snippet mapActions()}
		{#if !layout.compact || inPanel || (!placing && layout.viewportWidth >= 370)}
			<div class="bar-key" class:water-only={scalesOnMap}>
				{#if caseId && app.activeLocal?.id === caseId}
					{#if !scalesOnMap}
						<BusColorLegend compact showResponse />
						<DisplayControls linesOnly />
					{/if}
					<ul class="key">
						{#if plants.length}
							<li>
								<i style:background={css(dark ? WATER.dark : WATER.light)}></i>{region.words.plant}
							</li>
						{/if}
						{#if network.pipes.length}
							<li>
								<i class="line" style:background={css(dark ? WATER.dark : WATER.light)}></i>Water
								main
							</li>
						{/if}
					</ul>
				{/if}
			</div>
		{/if}
		<div class="actions" class:compact={inPanel || layout.compact}>
			<MapActionButton
				data-tour="place-data-center"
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
						label={inPanel || layout.compact ? 'Remove' : `Remove data center ${center.id}`}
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
		</div>
	{/snippet}
	{#snippet panelActions()}
		<div class="panel-actions" role="toolbar" aria-label="Map actions">
			{@render mapActions()}
		</div>
	{/snippet}
	{#if !app.studyView}
		<WaterPanel
			{plants}
			{caseId}
			{scenario}
			day={dayHours}
			onselect={select}
			mapActions={inPanel ? panelActions : undefined}
		/>
		{#if !inPanel}
			<MapActionBar label="Map actions">{@render mapActions()}</MapActionBar>
		{/if}
	{/if}
	<Tour id={region.tourId} steps={region.tour} ready={caseId !== null} />
	{#if region.notes.length}
		<LearnMore notes={region.notes} note={region.notes[0].id} />
	{/if}
{/if}

<style>
	/* A projector at 1920 by 1080 or a large screen: one step up the type scale for this page. */
	@media (min-width: 1680px) {
		:global(html[data-page='water-demo'] .tellegen) {
			--fs-title: 17px;
			--fs-heading: 17px;
			--fs-body: 15px;
			--fs-data: 15px;
			--fs-label: 14px;
			--fs-control: 14px;
			--fs-meta: 14px;
			--fs-micro: 13px;
		}
		:global(html[data-page='water-demo']) .bar-key {
			width: 300px;
		}
	}
	/* The key keeps its size while the case loads, so the bar does not shift. Not `.legend`:
	   the package styles that class as an 8 px ramp. */
	.panel-actions {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: 10px;
		padding-bottom: var(--space-sm);
		border-bottom: 1px solid var(--line);
	}
	.bar-key {
		display: grid;
		align-items: center;
		gap: 5px;
		flex: none;
		width: 250px;
		min-height: 70px;
	}
	.bar-key.water-only {
		width: auto;
		min-height: 0;
	}
	.water-only .key {
		margin-top: 0;
	}
	.actions {
		display: contents;
	}
	.key {
		display: flex;
		flex-wrap: wrap;
		gap: 2px var(--space-md);
		margin: 4px 0 0;
		padding: 0;
		list-style: none;
		font-size: var(--fs-label);
		color: var(--text-secondary);
	}
	.key li {
		display: flex;
		align-items: center;
		gap: 6px;
		white-space: nowrap;
	}
	.key i {
		width: 10px;
		height: 10px;
		border-radius: 2px;
	}
	.key i.line {
		width: 14px;
		height: 3px;
		border-radius: 2px;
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
	.panel-actions .bar-key {
		flex: 1 1 auto;
		min-width: 0;
		width: auto;
	}
	.actions.compact {
		display: grid;
		flex: none;
		width: 76px;
		gap: var(--space-xs);
	}
	.actions.compact .aside {
		display: contents;
	}
	.actions.compact :global(button) {
		justify-content: center;
		padding: 2px 4px;
		white-space: normal;
		line-height: var(--lh-snug);
	}
	.actions.compact :global(.icon),
	.actions.compact :global(.keys) {
		display: none;
	}
	@media (min-width: 520px) and (max-width: 760px) {
		.panel-actions .bar-key {
			grid-template-columns: 1fr 1fr;
			gap: 4px 18px;
		}
		.panel-actions .key {
			grid-column: 1 / -1;
		}
	}
	@media (max-width: 760px) {
		.bar-key {
			flex: 0 1 184px;
			min-width: 0;
		}
		.key {
			gap: 2px var(--space-sm);
		}
	}
</style>
