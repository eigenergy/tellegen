<script lang="ts">
	import {
		borders,
		cities,
		lakes,
		region,
		transfers,
		type Generated,
		type View
	} from './geography.js';

	let { view, report }: { view: View; report: Generated['report'] } = $props();

	// North-up Web Mercator, with the same extent and aspect as the map.
	const [west, south, east, north] = region;
	const radians = Math.PI / 180;
	const mercator = (lat: number) => Math.asinh(Math.tan(lat * radians)) / radians;
	const scale = 500 / (east - west);
	const x = (lon: number) => (lon - west) * scale;
	const y = (lat: number) => (mercator(north) - mercator(lat)) * scale;
	const points = (path: [number, number][]) =>
		path.map(([lon, lat]) => [x(lon), y(lat)].join(',')).join(' ');
	const links = $derived(transfers(view, report));
</script>

<figure>
	<svg
		viewBox={`0 0 500 ${y(south)}`}
		aria-label="Geographic preview of the fictional grid in southern Michigan, north up"
		role="img"
	>
		{#each borders as path (path)}
			<polyline class="border" points={points(path)} />
		{/each}
		{#each lakes as path (path)}
			<polygon class="lake" points={points(path)} />
		{/each}
		<text class="region" x={x(-84.6)} y={y(43.54)}>MICHIGAN</text>
		<text class="water" transform="translate(31 139) rotate(-82)">Lake Michigan</text>
		<text class="water" x={x(-82.8)} y={y(41.82)}>Lake Erie</text>
		{#each view.branches as branch (branch.id)}
			<polyline class="branch" points={points(branch.path)} />
		{/each}
		{#each view.buses as bus (bus.id)}
			<circle cx={x(bus.lon)} cy={y(bus.lat)} r="3.4" />
		{/each}
		{#each links as path (path)}
			<polyline class="transfer" points={points(path)} />
		{/each}
		{#each cities as place (place.name)}
			<text class="city" x={x(place.lon) + place.dx} y={y(place.lat) + place.dy}>{place.name}</text>
		{/each}
		<g transform="translate(469 30)" fill="var(--ink)">
			<text>N</text>
			<path d="M0 4 7 24 0 20 -7 24Z" />
		</g>
	</svg>
	<figcaption>
		<span>Geographic<span class="suffix">&nbsp;view</span></span>
		{#if links.length}<span class="link">
				{links.length} planned HVDC {links.length === 1 ? 'link' : 'links'}
			</span>{/if}
		<a href="/credits/#geography" target="_blank" rel="noreferrer" aria-label="Map credits">
			Credits
		</a>
	</figcaption>
</figure>

<style>
	figure {
		margin: 10px 0;
		--dc: color-mix(in srgb, var(--ink) 20%, #e6781b);
	}
	svg {
		--land: color-mix(in srgb, var(--panel) 84%, #8ca978);
		--water: color-mix(in srgb, var(--panel) 44%, #549ed1);
		display: block;
		width: 100%;
		max-height: 38dvh;
		@media (max-height: 670px) {
			max-height: 28dvh;
		}
		@media (min-width: 560px) and (max-height: 540px) {
			max-height: 60dvh;
		}
		background: var(--land);
		border: 1px solid var(--line);
		border-radius: var(--radius-control);
	}
	polyline {
		fill: none;
	}
	.border {
		stroke: var(--ink-dim);
		stroke-dasharray: 4 3;
	}
	.lake {
		fill: var(--water);
		stroke: color-mix(in srgb, var(--water) 75%, var(--ink));
	}
	.region {
		fill: var(--ink-dim);
		letter-spacing: 3px;
	}
	.branch {
		stroke: color-mix(in srgb, var(--ink) 80%, var(--accent));
		stroke-width: 1.6;
	}
	.transfer {
		stroke: var(--dc);
		stroke-width: 3.5;
		stroke-linecap: round;
	}
	circle {
		fill: var(--accent);
		stroke: var(--panel);
		stroke-width: 0.9;
	}
	text {
		font: 600 16px var(--font-sans);
		text-anchor: middle;
		fill: var(--ink);
	}
	.city {
		stroke: var(--land);
		stroke-width: 4;
		paint-order: stroke;
	}
	.water {
		font-weight: 400;
		font-style: italic;
	}
	figcaption {
		display: flex;
		align-items: center;
		flex-wrap: wrap;
		gap: 2px 8px;
		font-size: 12px;
		color: var(--text-secondary);
	}
	.link::before {
		content: '';
		display: inline-block;
		vertical-align: middle;
		width: 13px;
		border-bottom: 3px solid var(--dc);
		margin-right: 4px;
	}
	a {
		margin-left: auto;
		padding-block: 6px;
		color: var(--text-accent);
	}
	@media (max-width: 360px), (max-width: 620px) and (max-height: 540px) {
		figure {
			margin-block: 4px;
		}
		.suffix {
			display: none;
		}
	}
</style>
