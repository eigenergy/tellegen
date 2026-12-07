<script lang="ts" module>
	type Point = readonly [number, number];
	/** A cubic Bézier from the first point to the last. */
	type Curve = readonly [Point, Point, Point, Point];

	/** The drawing is 240 by 128: grid top left, public water plant bottom left, data center
	 * right, its own desalination unit right under it, and a recycled water works bottom
	 * centre. */
	const W = 240;
	const H = 128;
	const GRID: Point = [25, 25];
	const PLANT: Point = [25, 103];
	const SITE: Point = [206, 50];
	const UNIT: Point = [206, 111];
	const WORKS: Point = [118, 108];
	const R = 21;
	const R_SITE = 27;

	const line = (a: Point, b: Point): Curve => [a, a, b, b];
	const CURVES = {
		/** Grid to data center. */
		site: [
			[GRID[0] + R, GRID[1]],
			[118, GRID[1]],
			[134, SITE[1]],
			[SITE[0] - R_SITE, SITE[1]]
		],
		/** Grid down to the water plant. */
		plant: line([GRID[0], GRID[1] + R], [PLANT[0], PLANT[1] - R]),
		/** Water plant to data center. */
		water: [
			[PLANT[0] + R, PLANT[1]],
			[118, PLANT[1]],
			[134, SITE[1]],
			[SITE[0] - R_SITE, SITE[1]]
		],
		/** The site's own unit up to the data center. */
		unit: line([UNIT[0], UNIT[1] - 12], [UNIT[0], SITE[1] + R_SITE]),
		/** The recycled water works across to the data center. */
		works: [
			[WORKS[0] + 24, WORKS[1]],
			[168, WORKS[1]],
			[184, 92],
			[SITE[0] - 17, SITE[1] + 21]
		]
	} satisfies Record<string, Curve>;

	const d = ([a, b, c, e]: Curve) => `M${a} C${b} ${c} ${e}`;
	/** The point a fraction `t` along a curve. */
	function at([a, b, c, e]: Curve, t: number): Point {
		const u = 1 - t;
		const w = [u * u * u, 3 * u * u * t, 3 * u * t * t, t * t * t];
		return [
			w[0] * a[0] + w[1] * b[0] + w[2] * c[0] + w[3] * e[0],
			w[0] * a[1] + w[1] * b[1] + w[2] * c[1] + w[3] * e[1]
		];
	}
</script>

<script lang="ts">
	import { prefersReducedMotion } from 'svelte/motion';
	import type { Cooling } from './datacenter.js';
	import type { Region } from './region.js';

	let {
		cooling,
		siteMw,
		waterMw,
		waterM3Day,
		maxMw,
		maxM3Day,
		labels = false,
		words
	}: {
		cooling: Cooling;
		/** Electricity drawn at the site for computing and cooling, MW. */
		siteMw: number;
		/** Electricity to make the cooling water, MW: at the public plants, or at the site's own unit. */
		waterMw: number;
		/** Cooling water, m³/day. */
		waterM3Day: number;
		/** The largest electricity and water of the choices shown side by side, so their
		 * lines and dots compare. */
		maxMw: number;
		maxM3Day: number;
		/** Name the grid, the water plant and the data center, for a large figure. */
		labels?: boolean;
		/** The region's names for the plant and the treated wastewater. */
		words?: Pick<Region['words'], 'plant' | 'recycled'>;
	} = $props();

	const share = (value: number, max: number) => (max > 0 ? Math.min(1, value / max) : 0);
	/** A flow drawn along `curve`: line weight, dot size, count and speed grow with its share
	 * of the largest flow. Nothing flows at zero. */
	interface Flow {
		key: string;
		curve: Curve;
		kind: 'power' | 'water';
		share: number;
	}
	const flows = $derived.by((): Flow[] => {
		const power = share(siteMw, maxMw);
		const water = share(waterM3Day, maxM3Day);
		const list: Flow[] = [{ key: 'site', curve: CURVES.site, kind: 'power', share: power }];
		if (cooling === 'evaporative') {
			list.push({ key: 'plant', curve: CURVES.plant, kind: 'power', share: share(waterMw, maxMw) });
			list.push({ key: 'water', curve: CURVES.water, kind: 'water', share: water });
		}
		if (cooling === 'desalination')
			list.push({ key: 'unit', curve: CURVES.unit, kind: 'water', share: water });
		if (cooling === 'recycled')
			list.push({ key: 'works', curve: CURVES.works, kind: 'water', share: water });
		return list.filter((f) => f.share > 0);
	});
	const stroke = (f: Flow) => 2.5 + 6.5 * f.share;
	const radius = (f: Flow) => 3.5 + 3.5 * f.share;
	const dots = (f: Flow) => Math.max(1, Math.round(5 * f.share ** 2));
	/** Seconds for a dot to cross: a larger flow moves faster. */
	const duration = (f: Flow) => +(3.4 - 1.4 * f.share).toFixed(1);
	const off = $derived(cooling !== 'evaporative');
	const name = (t: string) => (labels ? t : '');
</script>

<svg
	viewBox={labels ? `-34 -34 ${W + 50} ${H + 58}` : `0 0 ${W} ${H}`}
	class="flow"
	class:labels
	aria-hidden="true"
>
	<!-- The lines, under the nodes. -->
	{#each flows as f (f.key)}
		<path class="path {f.kind}" d={d(f.curve)} stroke-width={stroke(f)} />
	{/each}
	{#each flows as f (f.key)}
		{@const n = dots(f)}
		{#if prefersReducedMotion.current}
			{#each { length: n }, i (i)}
				{@const [x, y] = at(f.curve, (i + 0.5) / n)}
				<circle class="dot {f.kind}" cx={x} cy={y} r={radius(f)} />
			{/each}
		{:else}
			{#key `${n}-${duration(f)}`}
				{#each { length: n }, i (i)}
					<circle class="dot {f.kind}" r={radius(f)}>
						<animateMotion
							path={d(f.curve)}
							dur="{duration(f)}s"
							begin="{(-i * duration(f)) / n}s"
							repeatCount="indefinite"
						/>
					</circle>
				{/each}
			{/key}
		{/if}
	{/each}

	<!-- Grid: a pylon. -->
	<g transform="translate({GRID[0]} {GRID[1]})">
		<circle class="node" r={R} />
		<path
			class="glyph"
			transform="scale(1.4)"
			d="M-6 9 L0 -9 L6 9 M-8 -3 H8 M-6 2 H6 M-3 9 L3 -1 M3 9 L-3 -1"
		/>
		{#if labels}<text y={-R - 8}>{name('Grid')}</text>{/if}
	</g>
	<!-- Public water plant: a drop. Out of use unless the site cools with public water. -->
	<g transform="translate({PLANT[0]} {PLANT[1]})" class:off>
		<circle class="node" r={R} />
		<path
			class="glyph"
			transform="scale(1.4)"
			d="M0 -9 C5 -3 8 1 8 4 A8 8 0 0 1 -8 4 C-8 1 -5 -3 0 -9 Z"
		/>
		{#if labels}<text y={R + 18}>{name(words?.plant ?? 'Water plant')}</text>{/if}
	</g>
	<!-- Data center: racks. -->
	<g transform="translate({SITE[0]} {SITE[1]})">
		<circle class="node site" r={R_SITE} />
		<g transform="scale(1.4)">
			<path class="glyph" d="M-9 -10 H9 V10 H-9 Z M-9 -3.5 H9 M-9 3.5 H9" />
			<circle class="led" cx="5" cy="-6.7" r="1.2" />
			<circle class="led" cx="5" cy="0" r="1.2" />
			<circle class="led" cx="5" cy="6.7" r="1.2" />
		</g>
		{#if labels}<text y={-R_SITE - 8}>{name('Data center')}</text>{/if}
	</g>
	{#if cooling === 'desalination'}
		<!-- The site's own desalination unit. -->
		<g transform="translate({UNIT[0]} {UNIT[1]})">
			<rect class="node unit" x="-12" y="-12" width="24" height="24" rx="4" />
			<path class="glyph" d="M0 -7 C3.5 -3 6 0 6 2.5 A6 6 0 0 1 -6 2.5 C-6 0 -3.5 -3 0 -7 Z" />
			{#if labels}<text class="end" x="-20" y="5">{name('Own desalination')}</text>{/if}
		</g>
	{:else if cooling === 'recycled'}
		<!-- A wastewater works away from the site, its treated water piped across: a wide
		     tank with two arrows turning in a loop. -->
		<g transform="translate({WORKS[0]} {WORKS[1]})">
			<rect class="node works" x="-24" y="-14" width="48" height="28" rx="14" />
			<path
				class="glyph"
				transform="scale(1.15)"
				d="M-6 -1 A6 6 0 0 1 4.5 -4 M4.5 -4 L5 -8 M4.5 -4 L0.8 -5.2 M6 1 A6 6 0 0 1 -4.5 4 M-4.5 4 L-5 8 M-4.5 4 L-0.8 5.2"
			/>
			{#if labels}<text y="-22">{name(words?.recycled ?? 'Recycled water')}</text>{/if}
		</g>
	{/if}
</svg>

<style>
	.flow {
		/* Electricity a warm yellow, water the map's water blue; both read on the panel in
		   either theme. */
		--power: #a87400;
		--water: #007a99;
		display: block;
		width: 100%;
		height: auto;
		overflow: visible;
	}
	:global([data-theme='dark']) .flow {
		--power: #f2c14e;
		--water: #5ed6f0;
	}
	.path {
		fill: none;
		stroke-linecap: round;
		opacity: 0.55;
		transition: stroke-width var(--dur-slow) var(--ease-out);
	}
	.power {
		stroke: var(--power);
		fill: var(--power);
	}
	.water {
		stroke: var(--water);
		fill: var(--water);
	}
	.dot {
		stroke: none;
	}
	.node {
		fill: var(--surface-control);
		stroke: var(--border-strong);
		stroke-width: 1.5;
	}
	.site {
		stroke: var(--text-primary);
		stroke-width: 2;
	}
	/* The site's own unit and the recycled water works hold water: outlined in its blue. */
	.unit,
	.works {
		stroke: var(--water);
		stroke-width: 2;
	}
	.glyph {
		fill: none;
		stroke: var(--text-secondary);
		stroke-width: 1.6;
		stroke-linecap: round;
		stroke-linejoin: round;
	}
	.led {
		fill: var(--text-secondary);
	}
	.off {
		opacity: 0.35;
	}
	.off .node {
		stroke-dasharray: 3 3;
	}
	text {
		fill: var(--text-secondary);
		/* A host showing the figure large can set its own, in drawing units. */
		font-size: var(--flow-label-size, 12px);
		text-anchor: middle;
	}
	text.end {
		text-anchor: end;
	}
</style>
