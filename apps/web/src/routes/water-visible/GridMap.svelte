<script lang="ts">
	import { onMount } from 'svelte';
	import type { PowerWaterHour } from '@tellegen/engine/power-water';
	import { loadNetwork, regions } from '#lib/studies/water-visible.js';
	import {
		indexGeometry,
		northing,
		priceColor,
		priceColors,
		signed,
		type MapContext
	} from './cartography';
	const { gridLabel, contextFile, sites, pumpBuses } = regions['abu-dhabi'];
	let {
		siteId,
		onSite,
		prices,
		dispatchFailure,
		baseline,
		busIds,
		hour
	}: {
		siteId: string;
		onSite: (id: string) => void;
		prices: Float64Array | null | undefined;
		dispatchFailure?: PowerWaterHour['dispatchFailure'];
		baseline: Float64Array | undefined;
		busIds: readonly number[];
		hour: number;
	} = $props();
	let network = $state.raw<Awaited<ReturnType<typeof loadNetwork>> | null>(null);
	let selectedBus = $state<number | null>(null);
	let networkError = $state('');
	let layer = $state.raw<MapContext | null>(null),
		contextError = $state('');
	let canvas = $state<HTMLCanvasElement>(),
		width = $state(800),
		height = $state(420);
	const regionExtent = { x: 54.14, y: northing(24.3), zoom: 1 };
	let camera = $state({ ...regionExtent }),
		search = $state(''),
		searchError = $state('');
	const grid = $derived(network ? indexGeometry(network) : null);
	const lookup = $derived(new Map(busIds.map((id, i) => [id, i])));
	const span = [4.95, 3.95];
	const factor = $derived(Math.min((width - 22) / span[0], (height - 27) / span[1]) * camera.zoom);
	const px = (x: number) => width / 2 + (x - camera.x) * factor;
	const py = (y: number) => height / 2 - (y - camera.y) * factor;
	const inspected = $derived(
		grid?.byId.get(selectedBus ?? sites.find((s) => s.id === siteId)?.bus ?? -1)
	);
	const index = $derived(inspected ? lookup.get(inspected.id) : undefined);
	const before = $derived(index === undefined ? undefined : baseline?.[index]);
	const after = $derived(index === undefined ? undefined : prices?.[index]);
	const geometrySites = $derived(
		sites.flatMap((site) => {
			const b = grid?.byId.get(site.bus);
			return b ? [{ ...site, x: px(b.x), y: py(b.y) }] : [];
		})
	);
	const movement = $derived.by(() => {
		if (!prices || !baseline) return null;
		const changes = Array.from(prices, (p, i) => p - baseline[i]);
		const magnitudes = changes.map(Math.abs).sort((a, b) => a - b);
		const scale = Math.max(0.001, magnitudes[Math.floor((magnitudes.length - 1) * 0.95)] ?? 0);
		const rising = changes.filter((v) => v > 0.001).length,
			falling = changes.filter((v) => v < -0.001).length;
		return {
			scale,
			rising,
			falling,
			min: Math.min(...changes),
			max: Math.max(...changes),
			stable: changes.length - rising - falling
		};
	});
	const scale = $derived(movement?.scale ?? 0);
	const pumpIds = $derived(new Set(Object.values(pumpBuses)));
	onMount(() => {
		const ctl = new AbortController();
		loadNetwork('abu-dhabi', ctl.signal)
			.then((n) => {
				if (!ctl.signal.aborted) network = n;
			})
			.catch((e) => {
				if (!ctl.signal.aborted) networkError = e instanceof Error ? e.message : String(e);
			});
		fetch('/examples/water-visible/' + contextFile, { signal: ctl.signal })
			.then(async (r) => {
				if (!r.ok) throw Error('Map boundaries unavailable');
				layer = await r.json();
			})
			.catch((e) => {
				if (!ctl.signal.aborted) contextError = String(e);
			});
		return () => ctl.abort();
	});
	function draw() {
		if (!canvas || !width || !height) return;
		const ratio = Math.min(2, window.devicePixelRatio || 1);
		canvas.width = Math.round(width * ratio);
		canvas.height = Math.round(height * ratio);
		const ctx = canvas.getContext('2d');
		if (!ctx) return;
		ctx.scale(ratio, ratio);
		ctx.fillStyle = '#d5e7e9';
		ctx.fillRect(0, 0, width, height);
		function path(points: ReadonlyArray<ReadonlyArray<number>>, project: boolean) {
			points.forEach((p, i) => {
				const x = px(p[0]),
					y = py(project ? northing(p[1]) : p[1]);
				if (i === 0) ctx!.moveTo(x, y);
				else ctx!.lineTo(x, y);
			});
		}
		if (layer) {
			for (const f of layer.land) {
				ctx.beginPath();
				for (const r of f.rings) {
					path(r, true);
					ctx.closePath();
				}
				ctx.fillStyle = /United Arab Emirates|Abu Dhabi/i.test(f.name) ? '#f3f1e6' : '#e5e8dc';
				ctx.fill();
				ctx.strokeStyle = '#a2af9d';
				ctx.lineWidth = 1;
				ctx.stroke();
			}
			ctx.beginPath();
			for (const r of layer.rivers) path(r, true);
			ctx.strokeStyle = '#a4caca';
			ctx.lineWidth = 0.8;
			ctx.stroke();
		}
		const label = (
			s: string,
			x: number,
			y: number,
			size: number,
			color: string,
			weight = '400'
		) => {
			ctx.font = weight + ' ' + size + 'px "IBM Plex Sans Variable",sans-serif';
			ctx.textAlign = 'center';
			ctx.lineWidth = 3;
			ctx.strokeStyle = '#f2f0e0';
			ctx.strokeText(s, x, y);
			ctx.fillStyle = color;
			ctx.fillText(s, x, y);
		};
		if (camera.zoom < 2.8) {
			for (const [s, x, y] of [
				['Arabian Gulf', 53.85, 24.9],
				['UNITED ARAB EMIRATES', 54.7, 23.75]
			] as const)
				label(s, px(x), py(northing(y)), 11, '#76867c', '500');
		}
		if (grid) {
			ctx.beginPath();
			for (const r of grid.paths) path(r, false);
			ctx.lineWidth = camera.zoom < 2 ? 1.35 : 2;
			ctx.strokeStyle = camera.zoom < 3 ? '#657b806e' : '#5c727e9c';
			ctx.stroke();
			for (const b of grid.buses) {
				const x = px(b.x),
					y = py(b.y);
				if (x < 0 || y < 0 || x > width || y > height) continue;
				const i = lookup.get(b.id);
				ctx.fillStyle =
					i === undefined || !baseline || !prices || scale === 0
						? '#829194'
						: priceColor(prices[i] - baseline[i], scale);
				const r = camera.zoom < 2 ? 2.3 : 3.5;
				ctx.fillRect(x - r, y - r, 2 * r, 2 * r);
			}
			if (camera.zoom >= 4)
				for (const id of pumpIds) {
					const b = grid.byId.get(id);
					if (b) {
						const x = px(b.x),
							y = py(b.y);
						ctx.fillStyle = '#007667';
						ctx.fillRect(x - 3, y - 3, 6, 6);
						ctx.strokeStyle = '#fff';
						ctx.lineWidth = 1;
						ctx.strokeRect(x - 3, y - 3, 6, 6);
					}
				}
		}
		if (inspected) {
			const x = px(inspected.x),
				y = py(inspected.y);
			ctx.beginPath();
			ctx.arc(x, y, 6, 0, Math.PI * 2);
			ctx.strokeStyle = 'white';
			ctx.lineWidth = 4;
			ctx.stroke();
			ctx.strokeStyle = '#1f393e';
			ctx.lineWidth = 1.65;
			ctx.stroke();
		}
	}
	$effect(draw);
	function zoom(mult: number, x = width / 2, y = height / 2) {
		const next = Math.min(140, Math.max(0.65, camera.zoom * mult)),
			f = (factor * next) / camera.zoom;
		camera = {
			zoom: next,
			x: camera.x + (x - width / 2) * (1 / factor - 1 / f),
			y: camera.y - (y - height / 2) * (1 / factor - 1 / f)
		};
	}
	function focusSite() {
		const nodes = sites.map((s) => grid?.byId.get(s.bus)).filter((b) => b !== undefined);
		if (!nodes.length) return;
		const xs = nodes.map((b) => b.x),
			ys = nodes.map((b) => b.y);
		const x = (Math.min(...xs) + Math.max(...xs)) / 2,
			y = (Math.min(...ys) + Math.max(...ys)) / 2;
		const minW = Math.max(0.8, Math.max(...xs) - Math.min(...xs) + 0.62),
			minH = Math.max(0.66, Math.max(...ys) - Math.min(...ys) + 0.45);
		camera = {
			x,
			y,
			zoom: Math.max(
				2,
				Math.min(55, Math.min(width / minW, height / minH) / (factor / camera.zoom))
			)
		};
	}
	function selectAt(x: number, y: number) {
		if (!grid) return;
		let nearest = null,
			dist = 22 * 22;
		for (const b of grid.buses) {
			const d = (px(b.x) - x) ** 2 + (py(b.y) - y) ** 2;
			if (d < dist) {
				nearest = b.id;
				dist = d;
			}
		}
		if (nearest !== null) {
			searchError = '';
			selectedBus = nearest;
		}
	}
	export function inspectBus(id: number) {
		const b = grid?.byId.get(id);
		if (!b) {
			searchError = 'Bus ID not found';
			return;
		}
		searchError = '';
		selectedBus = id;
		camera = { x: b.x, y: b.y, zoom: Math.max(10, camera.zoom) };
	}
	function findBus() {
		inspectBus(Number(search));
	}
	function interaction(node: HTMLCanvasElement) {
		let drag: { x: number; y: number; startX: number; startY: number; moved: boolean } | null =
			null;
		const wheel = (e: WheelEvent) => {
			e.preventDefault();
			const rect = node.getBoundingClientRect();
			zoom(Math.exp(-Math.sign(e.deltaY) * 0.25), e.clientX - rect.left, e.clientY - rect.top);
		};
		const down = (e: PointerEvent) => {
			if (e.button !== 0) return;
			node.setPointerCapture(e.pointerId);
			drag = { x: e.clientX, y: e.clientY, startX: e.clientX, startY: e.clientY, moved: false };
		};
		const move = (e: PointerEvent) => {
			if (!drag) return;
			drag.moved ||= Math.hypot(e.clientX - drag.startX, e.clientY - drag.startY) > 3;
			if (drag.moved)
				camera = {
					...camera,
					x: camera.x - (e.clientX - drag.x) / factor,
					y: camera.y + (e.clientY - drag.y) / factor
				};
			drag.x = e.clientX;
			drag.y = e.clientY;
		};
		const up = (e: PointerEvent) => {
			if (drag && !drag.moved) {
				const rect = node.getBoundingClientRect();
				selectAt(e.clientX - rect.left, e.clientY - rect.top);
			}
			drag = null;
		};
		const cancel = () => {
			drag = null;
		};
		node.addEventListener('wheel', wheel, { passive: false });
		node.addEventListener('pointerdown', down);
		node.addEventListener('pointermove', move);
		node.addEventListener('pointerup', up);
		node.addEventListener('pointercancel', cancel);
		return () => {
			node.removeEventListener('wheel', wheel);
			node.removeEventListener('pointerdown', down);
			node.removeEventListener('pointermove', move);
			node.removeEventListener('pointerup', up);
			node.removeEventListener('pointercancel', cancel);
		};
	}
</script>

<div class="map-shell" data-testid="network-map">
	<div class="cartography" bind:clientWidth={width} bind:clientHeight={height}>
		<canvas
			bind:this={canvas}
			{@attach interaction}
			aria-label={gridLabel + ' geographic transmission map. Inspect a bus with its ID below.'}
		></canvas>
		<div class="map-title">
			<strong>{gridLabel}</strong>
			<small>
				{grid ? grid.buses.length.toLocaleString() : '—'} buses · {network
					? network.branches.length.toLocaleString()
					: '—'} branches
			</small>
		</div>
		<div class="nav">
			<button type="button" title="Zoom in" aria-label="Zoom in" onclick={() => zoom(1.6)}>
				+
			</button><button
				type="button"
				aria-label="Zoom out"
				title="Zoom out"
				onclick={() => zoom(1 / 1.6)}
			>
				−
			</button>
		</div>
		{#each geometrySites as site (site.id)}
			{#if site.x >= 2 && site.x <= width - 2 && site.y >= 2 && site.y <= height - 2}
				<button
					type="button"
					class={[
						'pin',
						site.id === sites[0]?.id ? 'south' : 'north',
						{ active: site.id === siteId }
					]}
					style:left={site.x + 'px'}
					style:top={site.y + 'px'}
					aria-label={'Place data center at ' + site.name}
					aria-pressed={site.id === siteId}
					onclick={() => {
						onSite(site.id);
						selectedBus = site.bus;
					}}
				>
					<i></i><span>{site.name}</span>
				</button>
			{/if}
		{/each}
		<div class="extent">
			<button type="button" onclick={() => (camera = { ...regionExtent })}>UAE grid</button><button
				type="button"
				disabled={!grid}
				onclick={focusSite}
			>
				Abu Dhabi city area
			</button>
		</div>
		<span class="credit">
			<a href="https://www.openstreetmap.org/copyright">© OpenStreetMap contributors</a> ·
			<a href="https://maptogrid.com/">MapToGrid</a>
			· <a href="https://www.naturalearthdata.com/">Natural Earth</a>
		</span>
	</div>
	{#if networkError}<p class="network-error" role="alert">
			{gridLabel} map unavailable · {networkError}
		</p>{/if}
	<div class="map-legend">
		<b>Bus ΔLMP <small>$/MWh</small></b>
		{#if scale}<div
				class="ramp"
				title="Color saturates at the 95th percentile of absolute bus price changes for this hour"
			>
				<span>{'≤ ' + signed(-scale)}</span><i
					style:background={'linear-gradient(90deg,' + priceColors.join(',') + ')'}
				></i><span>{'≥ ' + signed(scale)}</span>
			</div>
			<small>0 at center</small>
		{:else}<span>
				{prices === null
					? dispatchFailure === 'nonconvergence'
						? 'Grid solver did not converge · no modeled price for this hour'
						: 'Grid infeasible · no site or bus LMP available'
					: 'Awaiting prices'}
			</span>{/if}
		<span class="line-key">Transmission branch</span>
		{#if movement}<span class="counts" data-testid="grid-changes">
				↑ {movement.rising.toLocaleString()} buses · ↓ {movement.falling.toLocaleString()} · {movement.stable.toLocaleString()}
				within ±0.001 <small>$/MWh</small>
				<span> · Range {signed(movement.min)} to {signed(movement.max)} $/MWh</span>
			</span>{/if}
	</div>
	<div class="inspect">
		<form
			onsubmit={(e) => {
				e.preventDefault();
				findBus();
			}}
		>
			<label for="bus-search">Inspect bus</label><input
				id="bus-search"
				type="search"
				inputmode="numeric"
				bind:value={search}
				placeholder={String(inspected?.id ?? 'Bus ID')}
			/><button type="submit" title="Find bus" aria-label="Find bus">↗</button>
		</form>
		{#if searchError}<span role="alert">{searchError}</span>{:else if inspected}<span
				data-testid="map-bus"
			>
				<b>Model bus {inspected.id}</b>
				{#if !baseline && prices === null}<span>
						{dispatchFailure === 'nonconvergence'
							? 'Baseline solver did not converge'
							: 'Baseline dispatch infeasible'}
					</span>{:else}{before !== undefined ? before.toFixed(3) : '—'} → {after !== undefined
						? after.toFixed(3)
						: '—'}
					<small>
						$/MWh{before !== undefined && after !== undefined
							? ' · Δ ' + signed(after - before)
							: ''} at
						{String(hour).padStart(2, '0')}:00
					</small>{/if}
			</span>{/if}
	</div>
	{#if contextError}<small>{contextError}</small>{/if}
</div>

<style>
	.map-shell {
		min-width: 0;
		overflow: hidden;
		background: #fff;
		border: 1px solid #bdc7c5;
		border-radius: 7px;
	}
	.cartography {
		position: relative;
		height: clamp(340px, 48vh, 505px);
		overflow: hidden;
		background: #e8ece2;
	}
	canvas {
		width: 100%;
		height: 100%;
		display: block;
		cursor: grab;
		touch-action: none;
	}
	canvas:active {
		cursor: grabbing;
	}
	button,
	input {
		font-family: inherit;
	}
	.map-title,
	.extent,
	.nav,
	.credit,
	.pin {
		position: absolute;
	}
	.map-title {
		top: 10px;
		left: 11px;
		background: #fffffff0;
		border: 1px solid #c8cfc6;
		border-radius: 4px;
		padding: 5px 8px;
		display: flex;
		align-items: baseline;
		gap: 7px;
		pointer-events: none;
	}
	.map-title strong {
		font-size: 16px;
		color: #263e3f;
		letter-spacing: -0.04em;
	}
	.map-title small {
		font-size: 11px;
		color: #54645d;
	}
	.nav {
		top: 10px;
		right: 10px;
		display: grid;
		border: 1px solid #a9b8b5;
		border-radius: 4px;
		overflow: hidden;
	}
	.nav button,
	.extent button,
	.inspect button {
		background: #fffffff5;
		color: #18383a;
		border: 0;
		cursor: pointer;
		font-size: 14px;
		font-weight: 600;
	}
	.nav button {
		width: 28px;
		height: 25px;
		font-size: 17px;
	}
	.nav button + button {
		border-top: 1px solid #cad4cf;
	}
	.extent {
		left: 10px;
		bottom: 8px;
		display: flex;
		border: 1px solid #acb8b3;
		border-radius: 4px;
		overflow: hidden;
	}
	.extent button {
		font-size: 11px;
		padding: 5px 8px;
	}
	.extent button + button {
		border-left: 1px solid #bec8c1;
	}
	.credit {
		bottom: 3px;
		right: 5px;
		font-size: 9px;
		background: #f4f7eade;
		color: #465c58;
		text-decoration: none;
	}
	.credit a {
		color: inherit;
		text-decoration: underline;
	}
	.pin {
		margin-left: 12px;
		display: block;
		padding: 2px 5px;
		background: #f8fbf5;
		border: 1px solid #7b9994;
		color: #173f3c;
		border-radius: 2px;
		font: 600 11px/1.15 var(--font-sans);
		white-space: nowrap;
		cursor: pointer;
		z-index: 2;
	}
	.pin.south {
		transform: translateY(6px);
	}
	.pin.north {
		transform: translateY(calc(-100% - 8px));
	}
	.pin.active {
		background: #174d49;
		color: white;
		border-color: #174d49;
	}
	.pin::before {
		content: '';
		position: absolute;
		left: -13px;
		width: 14px;
		height: 1px;
		background: #365958;
		transform-origin: 0 0;
	}
	.pin.south::before {
		top: -7px;
		transform: rotate(36deg);
	}
	.pin.north::before {
		bottom: -10px;
		transform: rotate(-39deg);
	}
	.pin i {
		position: absolute;
		left: -16px;
		width: 7px;
		height: 7px;
		background: white;
		border-radius: 50%;
		border: 1.5px solid #173e39;
	}
	.pin.south i {
		top: -10px;
	}
	.pin.north i {
		bottom: -12px;
	}
	.pin.active i {
		background: #18423a;
		box-shadow: 0 0 0 1px #fff;
	}

	.map-legend,
	.inspect {
		display: flex;
		gap: 10px;
		align-items: center;
		flex-wrap: wrap;
		padding: 8px 12px;
		border-top: 1px solid #d9e0dc;
		color: #526466;
		font-size: 11px;
		line-height: 1.25;
	}
	.map-legend b,
	.inspect b {
		color: #203b40;
	}
	.map-legend small,
	.inspect small {
		font-size: 10px;
		font-weight: 400;
	}
	.ramp {
		display: flex;
		align-items: center;
		gap: 4px;
	}
	.ramp i {
		width: 85px;
		height: 7px;
		border-radius: 2px;
	}
	.counts {
		flex-basis: 100%;
		color: #244039;
		font-size: 11px;
	}
	.counts span {
		color: #596d62;
	}
	.line-key {
		margin-left: auto;
	}
	.line-key::before {
		content: '';
		width: 15px;
		height: 1px;
		display: inline-block;
		margin-right: 4px;
		vertical-align: middle;
		background: #657b80;
	}
	.inspect form {
		display: flex;
		align-items: center;
		gap: 4px;
	}
	.inspect label {
		font-weight: 600;
	}
	.inspect input {
		width: 75px;
		border: 1px solid #b4c0bf;
		border-radius: 3px;
		padding: 3px 4px;
		background: white;
		color: #1b3437;
	}
	.inspect button {
		font-size: 14px;
		padding: 0 2px;
	}
	.inspect b {
		margin-right: 4px;
	}
	@media (max-width: 600px) {
		.extent {
			bottom: 20px;
		}
		.credit {
			font-size: 9px;
		}
		.cartography {
			height: 330px;
		}
		.map-legend,
		.inspect {
			gap: 4px 8px;
			padding: 6px 8px;
		}
		.line-key {
			margin-left: 0;
		}
		.ramp i {
			width: 66px;
		}
		.map-title small {
			font-size: 10px;
		}
	}
	.network-error {
		margin: 0;
		background: #fae8d6;
		color: #843b23;
		padding: 8px 12px;
		font-size: 13px;
	}
</style>
