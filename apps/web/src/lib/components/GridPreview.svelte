<script lang="ts">
	import {
		attachBasemapFallback,
		getMapPrivacy,
		getUiConfig,
		MAP_PALETTE,
		plainBasemap,
		resolveBasemap
	} from '@tellegen/svelte';
	import type { IngestedCase } from '@tellegen/engine';

	let { view, label }: { view: NonNullable<IngestedCase['view']>; label: string } = $props();
	const ui = getUiConfig();
	const maps = getMapPrivacy();

	function preview(container: HTMLDivElement) {
		const network = view;
		const { theme, cartoApiKey } = ui;
		const spec = maps.disabled
			? null
			: resolveBasemap({ theme, cartoApiKey, hideBasemapLabels: false });
		let detachFallback: (() => void) | undefined;
		const palette = MAP_PALETTE[theme];
		let closed = false;
		let map: import('maplibre-gl').Map | undefined;
		void Promise.all([
			import('maplibre-gl'),
			import('@tellegen/svelte/maplibre-worker').then((m) => m.maplibreWorkerUrl()),
			import('@deck.gl/maplibre'),
			import('@deck.gl/layers')
		])
			.then(([gl, workerUrl, { MapLibreOverlay }, { PathLayer, ScatterplotLayer }]) => {
				if (closed || !network.buses.length) return;
				gl.setWorkerUrl(workerUrl);
				const bounds = new gl.LngLatBounds();
				for (const { lon, lat } of network.buses) bounds.extend([lon, lat]);
				const fitBoundsOptions = { padding: 20, duration: 0 };
				const m = (map = new gl.Map({
					container,
					style: spec?.primary ?? plainBasemap(theme),
					bounds,
					fitBoundsOptions,
					interactive: false,
					attributionControl: maps.disabled ? false : { compact: true },
					transformRequest: (url) =>
						!closed && !maps.disabled
							? { url }
							: Promise.reject(new DOMException('Map closed', 'AbortError'))
				}));
				if (spec) detachFallback = attachBasemapFallback(m, spec, {}, { retryAfterMs: 8000 });
				m.on('resize', () => m.fitBounds(bounds, fitBoundsOptions));
				m.addControl(
					new MapLibreOverlay({
						layers: [
							new PathLayer({
								id: 'branches',
								data: network.branches,
								getPath: (branch) => branch.path,
								getWidth: 1.75,
								widthUnits: 'pixels',
								getColor: palette.substationLine
							}),
							new ScatterplotLayer({
								id: 'buses',
								data: network.buses,
								getPosition: (bus) => [bus.lon, bus.lat],
								getRadius: 3,
								radiusUnits: 'pixels',
								getFillColor: palette.selected
							})
						]
					})
				);
			})
			.catch(() => {
				/* The grid can still be opened and exported without WebGL. */
			});
		return () => {
			closed = true;
			detachFallback?.();
			map?.remove();
		};
	}
</script>

<figure>
	<div
		class="preview"
		role="img"
		aria-label={`Geographic preview of the synthetic grid in ${label}, north up`}
		{@attach preview}
	></div>
	<figcaption>
		{label}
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
	figcaption {
		display: flex;
		justify-content: space-between;
		margin-top: 4px;
		color: var(--text-secondary);
		font-size: var(--fs-label);
	}
	@media (max-height: 670px) {
		.preview {
			height: 28dvh;
		}
	}
</style>
