<script lang="ts">
	import {
		getMapPrivacy,
		getUiConfig,
		defaultBasemap,
		attachBasemapFallback
	} from '@tellegen/svelte';
	import { transfers, type Generated, type View } from './geography.js';

	let { view, report }: { view: View; report: Generated['report'] } = $props();

	const ui = getUiConfig();
	const maps = getMapPrivacy();
	const enabled = $derived(
		!maps.disabled && (maps.view.kind === 'empty' || maps.view.kind === 'example')
	);
	const links = $derived(transfers(view, report));

	// Keep the network visible immediately, including offline and without WebGL.
	// The non-interactive map and its overlay use the same Mercator bounds.
	const west = -86.35,
		south = 41.91,
		east = -82.65,
		north = 43.59;
	const mercator = (lat: number) => Math.asinh(Math.tan((lat * Math.PI) / 180));
	const x = (lon: number) => ((lon - west) * 500) / (east - west);
	const y = (lat: number) =>
		((mercator(north) - mercator(lat)) * 500) / (((east - west) * Math.PI) / 180);
	const points = (path: [number, number][]) =>
		path.map(([lon, lat]) => [x(lon), y(lat)].join(',')).join(' ');

	function backdrop(container: HTMLDivElement) {
		$effect(() => {
			if (!enabled) return;
			const spec = defaultBasemap(ui.theme, { cartoApiKey: ui.cartoApiKey, hideLabels: false });
			let stopped = false;
			let remove: (() => void) | undefined;
			Promise.all([import('maplibre-gl'), import('@tellegen/svelte/maplibre-worker')])
				.then(async ([gl, worker]) => {
					const url = await worker.maplibreWorkerUrl();
					if (stopped || !enabled) return;
					gl.setWorkerUrl(url);
					const bounds: [number, number, number, number] = [west, south, east, north];
					const map = new gl.Map({
						container,
						interactive: false,
						style: spec.primary,
						bounds,
						attributionControl: { compact: true },
						transformRequest: (url) =>
							!stopped && enabled
								? { url }
								: Promise.reject(new DOMException('Map closed', 'AbortError'))
					});
					// The SVG refits its viewBox on resize. Keep the map at that same scale.
					const resize = map.on('resize', () => map.fitBounds(bounds, { duration: 0 }));
					const detach = attachBasemapFallback(map, spec);
					remove = () => {
						resize.unsubscribe();
						detach();
						map.remove();
					};
				})
				.catch(() => {
					/* The network is usable without a basemap. */
				});
			return () => {
				stopped = true;
				remove?.();
			};
		});
	}
</script>

<figure>
	<div class="preview">
		<div class="map" use:backdrop></div>
		<svg
			viewBox={`0 0 500 ${y(south)}`}
			aria-label="Geographic preview of the fictional grid in southern Michigan, north up"
			role="img"
		>
			{#each view.branches as branch (branch.id)}
				<polyline points={points(branch.path)} />
			{/each}
			{#each links as path (path)}
				<polyline class="transfer" points={points(path)} />
			{/each}
			{#each view.buses as bus (bus.id)}
				<circle cx={x(bus.lon)} cy={y(bus.lat)} r="3.2" />
			{/each}
		</svg>
	</div>
	<figcaption>
		Southern Michigan
		<a href="/credits/#geography" target="_blank" rel="noreferrer" aria-label="Map credits">
			Credits
		</a>
	</figcaption>
</figure>

<style>
	figure {
		margin: 10px 0;
	}
	.preview {
		position: relative;
		height: min(38dvh, 290px);
		background: var(--bg);
		border: 1px solid var(--line);
		border-radius: var(--radius-control);
		overflow: hidden;
	}
	.map,
	svg {
		position: absolute;
		inset: 0;
		width: 100%;
		height: 100%;
	}
	svg {
		pointer-events: none;
	}
	polyline {
		fill: none;
		stroke: var(--ink);
		stroke-width: 1.6;
	}
	.transfer {
		stroke: #de7611;
		stroke-width: 2.8;
	}
	circle {
		fill: var(--accent);
		stroke: var(--panel);
		stroke-width: 1.1;
	}
	figcaption {
		display: flex;
		justify-content: space-between;
		margin-top: 4px;
		color: var(--ink-dim);
		font-size: var(--fs-meta);
	}
	@media (max-height: 670px) {
		.preview {
			height: 28dvh;
		}
	}
</style>
