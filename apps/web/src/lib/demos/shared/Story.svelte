<script lang="ts">
	import { WATER_CHECK } from './water.js';
	import { onMount, untrack } from 'svelte';
	import { replaceState } from '$app/navigation';
	import { page } from '$app/state';
	import { getAppState, lineLoadingKey } from '@tellegen/svelte';
	import Attribution from './Attribution.svelte';
	import CoolingFlow from './CoolingFlow.svelte';
	import QrCode from './QrCode.svelte';
	import { breakEven, footprint, type Cooling, type Footprint } from './datacenter.js';
	import { money, mw, whole, decimals } from './numbers.js';
	import { waterMw, type SitedPlant } from './plants.js';
	import { DEMO_URL } from './qr.js';
	import { fitCamera, type Bounds } from './camera.js';
	import type { Region } from './region.js';
	import type { Scenario } from './scenario.svelte.js';

	/** One region in the slides. */
	interface Demo {
		region: Region;
		scenario: Scenario;
		plants: readonly SitedPlant[];
		/** Its case is open. */
		ready: boolean;
	}
	let {
		demos,
		active,
		ready,
		onregion,
		event = null
	}: {
		demos: readonly Demo[];
		/** The region on the map. */
		active: Region['id'];
		/** The active region's case is on the map. */
		ready: boolean;
		onregion: (id: Region['id']) => void;
		/** Where and when the talk is given, under the title; none for a deck on its own. */
		event?: string | null;
	} = $props();

	const app = getAppState();

	type Kind =
		| 'title'
		| 'grid'
		| 'network'
		| 'plants'
		| 'cooling'
		| 'elsewhere'
		| 'tradeoff'
		| 'where'
		| 'end';
	type View = 'grid' | 'network' | 'country' | 'supply' | 'corridor';
	/** Each step is one click; a slide can take several (the cooling figures appear one
	 * at a time). `site` is where the data center stands on the map, if anywhere. */
	interface Step {
		slide: number;
		region: Region['id'];
		kind: Kind;
		view: View;
		site?: 'home' | 'dubai';
		cooling?: Cooling;
		/** How many cooling figures show. */
		reveal?: number;
	}
	const has = (id: Region['id']) => demos.some((d) => d.region.id === id);
	/** Texas first, then the UAE. */
	const steps = $derived.by((): Step[] => {
		const list: Omit<Step, 'slide'>[] = [];
		const first = demos[0]?.region.id ?? 'uae';
		list.push({ region: first, kind: 'title', view: first === 'texas' ? 'grid' : 'country' });
		const cooling = (region: Region['id'], view: View) =>
			(demos.find((d) => d.region.id === region)?.region.choices ?? []).map((_, i) => ({
				region,
				kind: 'cooling' as const,
				view,
				site: 'home' as const,
				cooling: 'evaporative' as const,
				reveal: i + 1
			}));
		if (has('texas')) {
			list.push({ region: 'texas', kind: 'grid', view: 'grid' });
			if (demos.find((d) => d.region.id === 'texas')?.scenario.water)
				list.push({
					region: 'texas',
					kind: 'network',
					view: 'network',
					site: 'home',
					cooling: 'evaporative'
				});
			if (demos.find((d) => d.region.id === 'texas')?.scenario.water)
				list.push({ region: 'texas', kind: 'plants', view: 'network' });
			list.push(...cooling('texas', 'grid'));
			list.push({
				region: 'texas',
				kind: 'elsewhere',
				view: 'network',
				site: 'home',
				cooling: 'evaporative'
			});
			list.push({
				region: 'texas',
				kind: 'tradeoff',
				view: 'network',
				site: 'home',
				cooling: 'dry'
			});
		}
		if (has('uae')) {
			list.push({ region: 'uae', kind: 'plants', view: 'supply' });
			list.push(...cooling('uae', 'country'));
			list.push({
				region: 'uae',
				kind: 'elsewhere',
				view: 'supply',
				site: 'home',
				cooling: 'evaporative'
			});
			list.push({ region: 'uae', kind: 'tradeoff', view: 'supply', site: 'home', cooling: 'dry' });
			list.push({
				region: 'uae',
				kind: 'where',
				view: 'corridor',
				site: 'dubai',
				cooling: 'evaporative'
			});
		}
		const last = list.at(-1)!.region;
		list.push({ region: last, kind: 'end', view: last === 'texas' ? 'grid' : 'country' });
		// Steps of one slide share its number: the cooling figures appear one at a time.
		let slide = 0;
		return list.map((s, i) => {
			const prev = list[i - 1];
			if (!(s.kind === 'cooling' && prev?.kind === 'cooling' && prev.region === s.region)) slide++;
			return { ...s, slide };
		});
	});
	const SLIDES = $derived(steps.at(-1)!.slide);
	/** Slides that caption the live map rather than cover it. */
	const MAP_SLIDES = new Set<Kind>(['grid', 'network', 'plants', 'elsewhere', 'where']);
	/** What the UAE views frame, in the part of the map the slide leaves clear. */
	const UAE_VIEW: Record<'country' | 'supply' | 'corridor', Bounds> = {
		country: [51.6, 22.6, 56.4, 26.1],
		// Every water plant and the Abu Dhabi site.
		supply: [52.45, 24.0, 56.45, 25.4],
		// Abu Dhabi to Dubai, and the lines between them.
		corridor: [54.2, 24.3, 55.5, 25.35]
	};
	/** Dubai's centre; the Dubai site is the substation nearest it. */
	const DUBAI = [55.271, 25.205];

	// The step is kept in the address, so a reload during a talk comes back to it.
	let index = $state(0);
	function readHash() {
		const n = Number(location.hash.slice(1));
		if (Number.isInteger(n) && n >= 1 && n <= steps.length) index = n - 1;
	}
	onMount(readHash);
	const step = $derived(steps[Math.min(index, steps.length - 1)]);
	const demo = $derived(demos.find((d) => d.region.id === step.region) ?? demos[0]);
	const scenario = $derived(demo.scenario);
	const region = $derived(demo.region);
	const plants = $derived(demo.plants);
	/** The computing load every slide speaks of, MW. */
	const IT_MW = $derived(region.center.itMw);

	const uae = $derived(demos.find((d) => d.region.id === 'uae'));
	const dubai = $derived.by(() => {
		if (!uae?.ready) return null;
		const taken = new Set(uae.plants.map((p) => p.bus));
		const local = app.localCases.find((c) => c.label === uae.region.name);
		let best: { id: number; d: number } | null = null;
		for (const bus of local?.network?.buses ?? []) {
			if (taken.has(bus.id)) continue;
			const d = Math.hypot((bus.lon - DUBAI[0]) * 0.91, bus.lat - DUBAI[1]);
			if (!best || d < best.d) best = { id: bus.id, d };
		}
		return best?.id ?? null;
	});

	/** Every bus of the active case, as bounds. */
	const gridBounds = $derived.by((): Bounds | null => {
		const buses = app.activeLocal?.network?.buses ?? [];
		if (!buses.length) return null;
		let [w, s, e, n] = [Infinity, Infinity, -Infinity, -Infinity];
		for (const bus of buses) {
			w = Math.min(w, bus.lon);
			s = Math.min(s, bus.lat);
			e = Math.max(e, bus.lon);
			n = Math.max(n, bus.lat);
		}
		return [w, s, e, n];
	});
	/** The water network and the data center beside it. */
	const networkBounds = $derived.by((): Bounds | null => {
		const features = scenario.water?.features ?? [];
		let [w, s, e, n] = [Infinity, Infinity, -Infinity, -Infinity];
		const add = ([x, y]: [number, number]) => {
			w = Math.min(w, x);
			s = Math.min(s, y);
			e = Math.max(e, x);
			n = Math.max(n, y);
		};
		for (const f of features)
			if (f.geometry.type === 'Point') add(f.geometry.coordinates);
			else f.geometry.coordinates.forEach(add);
		const site = app.activeLocal?.network?.buses.find((b) => b.id === region.center.bus);
		if (site) add([site.lon, site.lat]);
		return Number.isFinite(w) ? [w, s, e, n] : null;
	});
	/** The plants' view widened to every bus, so no part of the grid sits under a caption. */
	const supplyBounds = $derived.by((): Bounds => {
		const [w, s, e, n] = UAE_VIEW.supply;
		const g = gridBounds ?? UAE_VIEW.supply;
		return [Math.min(w, g[0]), Math.min(s, g[1]), Math.max(e, g[2]), Math.max(n, g[3])];
	});
	function bounds(view: View): Bounds {
		if (view === 'grid') return gridBounds ?? UAE_VIEW.country;
		if (view === 'network') return networkBounds ?? gridBounds ?? UAE_VIEW.country;
		if (view === 'supply') return supplyBounds;
		return UAE_VIEW[view];
	}

	let story = $state<HTMLElement>();
	/** Point the camera at the step's view, in the part of the map its text leaves clear:
	 * right of a caption or a slide's text on a wide screen, above a caption on a phone. */
	function frame() {
		const map = document.querySelector('.maplibregl-map')?.getBoundingClientRect();
		const whole = map ?? { left: 0, top: 0, right: innerWidth, bottom: innerHeight };
		const wide = whole.right - whole.left > 700;
		const pad = wide ? 48 : 16;
		const box = {
			left: whole.left + pad,
			top: whole.top + pad,
			right: whole.right - pad,
			bottom: whole.bottom - pad
		};
		const plate = story?.querySelector('.plate')?.getBoundingClientRect();
		if (plate && wide) box.left = plate.right + pad;
		else if (plate) box.bottom = plate.top - pad;
		// Right of the slide's text, where the dimming lightens, so no map label shows
		// through the text.
		else if (wide) box.left = whole.left + 0.72 * (whole.right - whole.left);
		// The credits and the slide controls keep the bottom of the screen.
		const footer = story?.querySelector('footer')?.getBoundingClientRect();
		if (footer) box.bottom = Math.min(box.bottom, footer.top - pad);
		app.requestCamera({ ...fitCamera(bounds(step.view), box, whole), bearing: 0, pitch: 0 });
	}

	// Each step puts its region on the map, sets the model, and the map follows it.
	$effect(() => {
		const { cooling, site } = step;
		if (step.region !== active) {
			if (demo.ready) untrack(() => onregion(step.region));
			return;
		}
		if (!ready) return;
		const bus = site === 'dubai' ? dubai : site === 'home' ? region.center.bus : null;
		untrack(() => {
			scenario.only(bus ?? null, cooling);
			frame();
		});
	});

	// The figures, from the model as the page has it.
	const supplied = $derived(plants.filter((p) => p.bus !== null && p.capacity_m3_day));
	const capacity = $derived(supplied.reduce((sum, p) => sum + (p.capacity_m3_day ?? 0), 0));
	const capacityMw = $derived(
		supplied.reduce(
			(sum, p) =>
				sum +
				waterMw(p.capacity_m3_day ?? 0, scenario.assumptions.kwhPerM3Treatment ?? p.kwh_per_m3),
			0
		)
	);
	const choicesOf = (d: Demo): Footprint[] =>
		d.ready
			? d.region.choices.map(({ id }) =>
					footprint(
						id,
						d.region.center.bus,
						d.region.center.itMw,
						d.scenario.assumptions,
						d.plants,
						d.scenario.supply
					)
				)
			: [];
	const choices = $derived(choicesOf(demo));
	const choice = (id: Cooling) => choices.find((c) => c.cooling === id);
	/** The electricity to make and deliver the cooling water, at the plants, the pumps or the
	 * site. */
	const waterMwOf = (f: Footprint) => f.plantMw + f.siteMw - f.facilityMw;
	const maxMw = $derived(Math.max(0, ...choices.map((f) => f.siteMw + f.plantMw)));
	const maxM3 = $derived(Math.max(0, ...choices.map((f) => f.waterM3Day)));

	/** The grid and its day, for the grid slide. */
	const gridFigures = $derived.by(() => {
		const local = app.localCases.find((c) => c.label === region.name);
		const network = local?.network;
		const day = scenario.day;
		const peak = day?.busMw
			? Math.max(...day.busMw.mw.map((h) => h.reduce((a, b) => a + b, 0)))
			: null;
		return {
			buses: network?.buses.length ?? null,
			lines: network?.branches.length ?? null,
			peakGw: peak == null ? null : peak / 1000
		};
	});
	/** The water network's day, for the network slide. */
	const networkFigures = $derived.by(() => {
		const net = scenario.water;
		if (!net) return null;
		const total = (v: readonly number[]) => v.reduce((a, b) => a + b, 0);
		return {
			deliveredM3: total(net.deliveredM3),
			pumpingMwh: total(net.pumpingMwh),
			todayMw:
				net.loadMwByBus.reduce((a, h) => a + total(Object.values(h)), 0) /
				Math.max(1, net.loadMwByBus.length)
		};
	});

	/** Each region's choices' added cost a day at its site, and for the UAE public water at
	 * the Dubai site: each data center alone on the grid, over the day once the case is in.
	 * The first region first. */
	let costs = $state<
		Partial<Record<Region['id'], Partial<Record<Cooling | 'dubai', number | null>>>>
	>({});
	const readyIds = $derived(
		demos
			.filter((d) => d.ready)
			.map((d) => d.region.id)
			.join()
	);
	$effect(() => {
		void readyIds;
		const far = dubai;
		let live = true;
		// These costs describe fixed sites. The map's selected data center can change on every slide.
		void untrack(async () => {
			for (const d of demos) {
				if (!d.ready) continue;
				const home = d.region.center.bus;
				const it = d.region.center.itMw;
				// Public water and air first, for the trade-off; the far site after them.
				const ids = d.region.choices.map((c) => c.id);
				const first = (['evaporative', 'dry'] as Cooling[]).filter((c) => ids.includes(c));
				const order: [Cooling | 'dubai', number | null, Cooling][] = [
					...first.map((c): [Cooling, number, Cooling] => [c, home, c]),
					...(d.region.id === 'uae'
						? [['dubai', far, 'evaporative'] as [Cooling | 'dubai', number | null, Cooling]]
						: []),
					...ids
						.filter((c) => !first.includes(c))
						.map((c): [Cooling, number, Cooling] => [c, home, c])
				];
				for (const [key, bus, cooling] of order) {
					if (bus === null) continue;
					if (costs[d.region.id]?.[key] !== undefined) continue;
					const cost = await d.scenario.dayCost(bus, cooling, it).catch(() => null);
					if (!live) return;
					costs[d.region.id] = { ...costs[d.region.id], [key]: cost };
				}
			}
		});
		return () => (live = false);
	});
	const here = $derived(costs[region.id] ?? {});
	const maxCost = $derived(Math.max(1, ...region.choices.map(({ id }) => here[id] ?? 0)));
	const breakEvenPrice = $derived.by(() => {
		const wet = choice('evaporative');
		const dry = choice('dry');
		const a = here.evaporative;
		const b = here.dry;
		if (!wet || !dry || a == null || b == null) return null;
		return breakEven({ ...wet, costPerDay: a }, { ...dry, costPerDay: b });
	});
	const atLimit = lineLoadingKey('dcopf').find((s) => s.key === 'at-limit')!;
	const nearLimit = lineLoadingKey('dcopf').find((s) => s.key === 'near-limit')!;
	const rgb = (c: readonly number[]) => `rgb(${c.slice(0, 3).join(' ')})`;
	/** Where the region's data center stands, in a few words. */
	const homeName = $derived.by(() => {
		const local = app.localCases.find((c) => c.label === region.name);
		const b = local?.network?.buses.find((x) => x.id === region.center.bus);
		return (b && region.placeName(b.lon, b.lat)) ?? region.name;
	});
	const COUNT: Record<number, string> = { 2: 'Two', 3: 'Three', 4: 'Four', 5: 'Five' };
	/** The day the costs are over. */
	const dayName = $derived(region.id === 'texas' ? '15 July 2020' : 'an August day');

	/** The cooling figures' one line each. */
	function line(f: Footprint): string {
		if (f.cooling === 'dry') return `No water, ${mw(f.siteMw)} MW at the site`;
		const water = `${whole(f.waterM3Day)} m³ a day`;
		if (f.cooling === 'evaporative') return `${water} ${region.words.publicFrom}`;
		if (f.cooling === 'desalination') return `${water} made at the site`;
		return `${water} ${region.words.recycledFrom}`;
	}

	function show(next: number) {
		index = Math.min(steps.length - 1, Math.max(0, next));
		replaceState(`#${index + 1}`, page.state);
	}
	const go = (by: number) => show(index + by);
	function key(event: KeyboardEvent) {
		if (event.defaultPrevented || event.metaKey || event.ctrlKey || event.altKey) return;
		if (['ArrowRight', 'ArrowDown', 'PageDown', ' ', 'Enter'].includes(event.key)) go(1);
		else if (['ArrowLeft', 'ArrowUp', 'PageUp', 'Backspace'].includes(event.key)) go(-1);
		else if (event.key === 'Home') show(0);
		else if (event.key === 'End') show(steps.length - 1);
		else return;
		event.preventDefault();
	}

	// On a phone, a sideways swipe turns the page.
	let touch: { x: number; y: number } | null = null;
	function touchstart(event: TouchEvent) {
		const t = event.touches[0];
		touch = event.touches.length === 1 ? { x: t.clientX, y: t.clientY } : null;
	}
	function touchend(event: TouchEvent) {
		if (!touch) return;
		const t = event.changedTouches[0];
		const dx = t.clientX - touch.x;
		const dy = t.clientY - touch.y;
		touch = null;
		if (Math.abs(dx) > 48 && Math.abs(dx) > 1.5 * Math.abs(dy)) go(dx < 0 ? 1 : -1);
		else if (Math.hypot(dx, dy) < 10) tapMapControl(event, t.clientX, t.clientY);
	}
	/** The slides take every touch on a phone; a tap on one of the map's own controls under
	 * them, such as its attribution button, still reaches it. */
	function tapMapControl(event: TouchEvent, x: number, y: number) {
		const target = event.target as Element | null;
		if (target?.closest('button, a, input, label')) return;
		const control = document
			.elementsFromPoint(x, y)
			.map((e) =>
				e.closest<HTMLElement>(
					'.maplibregl-ctrl button, .maplibregl-ctrl summary, .maplibregl-ctrl a'
				)
			)
			.find((e) => e !== null);
		if (!control) return;
		control.click();
	}
	/** The footer's height, so captions stay above it whatever the credit line's length. */
	let footerHeight = $state(0);
</script>

<svelte:window
	onkeydown={key}
	ontouchstart={touchstart}
	ontouchend={touchend}
	onresize={() => ready && frame()}
	onhashchange={readHash}
/>

<div
	bind:this={story}
	class="story"
	class:cover={!MAP_SLIDES.has(step.kind)}
	style:--footer="{footerHeight}px"
>
	{#key step.slide}
		{#if step.kind === 'title'}
			<section class="card title">
				<h2>The water and energy footprint of a data center</h2>
				<div class="byline">
					<p class="who">Samuel Talkington</p>
					<p>Harvard University</p>
					{#if event}<p>{event}</p>{/if}
				</div>
			</section>
		{:else if step.kind === 'grid'}
			<section class="plate">
				<h2>A synthetic grid of Texas</h2>
				<p>Texas7k, from Texas A&amp;M, with each hour's demand on 15 July 2020.</p>
				<dl class="figures small">
					<div>
						<dt>Substations</dt>
						<dd>{whole(gridFigures.buses)}</dd>
					</div>
					<div>
						<dt>Lines</dt>
						<dd>{whole(gridFigures.lines)}</dd>
					</div>
					<div>
						<dt>GW at the peak hour</dt>
						<dd class="power">
							{gridFigures.peakGw == null ? '—' : decimals(gridFigures.peakGw, 1)}
						</dd>
					</div>
				</dl>
				<p class="lines" aria-label="Line colours">
					<span><i style:background={rgb(atLimit.color)}></i>{atLimit.label}</span>
					<span><i style:background={rgb(nearLimit.color)}></i>{nearLimit.label}</span>
				</p>
			</section>
		{:else if step.kind === 'network'}
			<section class="plate">
				<h2>Pumps move the water, on the same grid</h2>
				<p>Austin's pressure zones, fed from the Highland Lakes, solved hour by hour.</p>
				{#if networkFigures}
					<dl class="figures small">
						<div>
							<dt>m³ delivered a day</dt>
							<dd class="water">{whole(networkFigures.deliveredM3)}</dd>
						</div>
						<div>
							<dt>MWh of pumping a day</dt>
							<dd class="power">{whole(networkFigures.pumpingMwh)}</dd>
						</div>
						<div>
							<dt>MW today, already in demand</dt>
							<dd class="power">{mw(networkFigures.todayMw)}</dd>
						</div>
					</dl>
					<p class="source">{WATER_CHECK}</p>
				{/if}
			</section>
		{:else if step.kind === 'plants'}
			<section class="plate">
				{#if region.id === 'texas'}
					<h2>Three plants treat water from the Highland Lakes</h2>
					<p>Lake Austin and Lake Travis feed them, on the same grid as everything else.</p>
				{:else}
					<h2>These plants turn sea water into drinking water</h2>
					<p>They run on electricity from the same grid as everything else.</p>
				{/if}
				<dl class="figures small">
					<div>
						<dt>Plants</dt>
						<dd>{supplied.length}</dd>
					</div>
					<div>
						<dt>Million m³ of water a day</dt>
						<dd class="water">{decimals(capacity / 1e6, 1)}</dd>
					</div>
					<div>
						<dt>MW of electricity to {region.id === 'texas' ? 'treat' : 'make'} it</dt>
						<dd class="power">
							{region.id === 'texas'
								? decimals(capacityMw, 0)
								: whole(Math.round(capacityMw / 10) * 10)}
						</dd>
					</div>
				</dl>
			</section>
		{:else if step.kind === 'cooling'}
			<section class="card cooling">
				<h2>{COUNT[region.choices.length] ?? region.choices.length} ways to cool a data center</h2>
				<p class="lede">Each one for {IT_MW} MW of computing, in {homeName}.</p>
				<ol class="flows" class:three={region.choices.length === 3}>
					{#each region.choices as option, i (option.id)}
						{@const f = choice(option.id)}
						<li class:shown={i < (step.reveal ?? 0)} aria-hidden={i >= (step.reveal ?? 0)}>
							<div class="art">
								{#if f}
									<CoolingFlow
										cooling={option.id}
										siteMw={f.facilityMw}
										waterMw={waterMwOf(f)}
										waterM3Day={f.waterM3Day}
										{maxMw}
										maxM3Day={maxM3}
										labels
										words={region.words}
									/>
								{/if}
							</div>
							<p class="name">{option.label}</p>
							<p class="note">{f ? line(f) : ''}</p>
						</li>
					{/each}
				</ol>
				<p class="key" aria-hidden="true">
					<span><i class="power"></i>Electricity</span>
					<span><i class="water"></i>Water</span>
				</p>
			</section>
		{:else if step.kind === 'elsewhere'}
			{@const f = choice('evaporative')}
			<section class="plate">
				{#if region.id === 'texas'}
					<h2>Its water is treated and pumped with electricity across the city</h2>
					<p>City water draws power at the treatment plants and the pumps on its way.</p>
				{:else}
					<h2>Desalination and pumping add demand across the grid</h2>
					<p>The blue link connects the data center to its water delivery point.</p>
				{/if}
				<dl class="figures small">
					<div>
						<dt>MW at the site</dt>
						<dd class="power">{mw(f?.facilityMw)}</dd>
					</div>
					<div>
						<dt>
							{region.id === 'texas'
								? 'MW to treat and pump it'
								: 'MW for desalination and pumping'}
						</dt>
						<dd class="power">{mw(f?.plantMw)}</dd>
					</div>
					<div>
						<dt>m³ of water a day</dt>
						<dd class="water">{whole(f?.waterM3Day)}</dd>
					</div>
				</dl>
			</section>
		{:else if step.kind === 'tradeoff'}
			<section class="card">
				<h2>Air saves water, and costs more</h2>
				<table class="costs">
					<caption>Added to the cost of running the grid, hour by hour over {dayName}</caption>
					<thead>
						<tr>
							<th scope="col"><span class="hidden">Cooling</span></th>
							<th scope="col">Cost a day</th>
							<th scope="col">Water a day</th>
						</tr>
					</thead>
					<tbody>
						{#each region.choices as option, i (option.id)}
							{@const cost = here[option.id]}
							{@const f = choice(option.id)}
							<tr style:--delay="{0.15 + 0.12 * i}s">
								<th scope="row">{option.label}</th>
								<td class="bar">
									<span class="fill" style:width="{cost == null ? 0 : (11 * cost) / maxCost}em"
									></span>
									<span class="value">
										{cost === undefined ? 'Solving' : cost === null ? 'Not served' : money(cost)}
									</span>
								</td>
								<td class="water-cell" class:none={!f || f.waterM3Day === 0}>
									{f && f.waterM3Day > 0 ? `${whole(f.waterM3Day)} m³` : 'No water'}
								</td>
							</tr>
						{/each}
					</tbody>
				</table>
				<p class="answer">
					{#if breakEvenPrice !== null}
						Air is cheaper only when water costs more than <strong>
							${decimals(breakEvenPrice, 2)}
						</strong> a cubic meter.
					{:else}
						&nbsp;
					{/if}
				</p>
			</section>
		{:else if step.kind === 'where'}
			{@const near = here.evaporative}
			{@const far = here.dubai}
			<section class="plate">
				<h2>Where it is built matters</h2>
				<p>The lines between Abu Dhabi and Dubai are full, so power for Dubai costs more.</p>
				<dl class="figures small">
					<div>
						<dt>A day in Abu Dhabi</dt>
						<dd>{money(near)}</dd>
					</div>
					<div>
						<dt>A day in Dubai</dt>
						<dd>{money(far)}</dd>
					</div>
					<div>
						<dt>More in Dubai</dt>
						<dd>
							{near != null && far != null
								? money(Math.round((far - near) / 100) * 100)
								: money(null)}
						</dd>
					</div>
				</dl>
				<p class="lines" aria-label="Line colours">
					<span><i style:background={rgb(atLimit.color)}></i>{atLimit.label}</span>
					<span><i style:background={rgb(nearLimit.color)}></i>{nearLimit.label}</span>
				</p>
			</section>
		{:else}
			<section class="card end">
				<div class="end-text">
					<h2>Try it yourself</h2>
					<p class="lede">Place a data center anywhere on the grid and choose how to cool it.</p>
					<a class="url" href="/water-visible/" data-sveltekit-reload>
						{DEMO_URL.replace('https://', '')}
					</a>
				</div>
				<div class="code">
					<QrCode text={DEMO_URL} label="QR code that opens {DEMO_URL}" />
				</div>
			</section>
		{/if}
	{/key}

	<footer bind:clientHeight={footerHeight}>
		<div class="credits">
			{#if step.kind === 'title' || step.kind === 'end'}
				<p>Water network solver: Frederik Geth</p>
			{/if}
			<Attribution {region} />
		</div>
		<nav aria-label="Slides">
			<ol class="progress" aria-hidden="true">
				{#each { length: SLIDES }, i (i)}
					<li class:done={i + 1 < step.slide} class:now={i + 1 === step.slide}></li>
				{/each}
			</ol>
			<output>{step.slide} / {SLIDES}</output>
			<button type="button" onclick={() => go(-1)} disabled={index === 0} aria-label="Previous">
				<svg viewBox="0 0 20 20" aria-hidden="true"><path d="M12.5 4.5 7 10l5.5 5.5" /></svg>
			</button>
			<button
				type="button"
				onclick={() => go(1)}
				disabled={index === steps.length - 1}
				aria-label="Next"
			>
				<svg viewBox="0 0 20 20" aria-hidden="true"><path d="M7.5 4.5 13 10l-5.5 5.5" /></svg>
			</button>
		</nav>
	</footer>
</div>

<style>
	/* Sizes follow the screen's height, so a 1920 by 1080 projector and a 1280 by 720 one
	   show the same slide; at 1080 the smallest running text is 28 px. Narrow screens
	   follow the width instead. */
	.story {
		--s-hero: clamp(34px, min(8.6vh, 6.2vw), 140px);
		--s-title: clamp(26px, min(6.2vh, 4.6vw), 100px);
		--s-figure: clamp(28px, min(6.4vh, 4.4vw), 104px);
		--s-body: clamp(16px, min(2.7vh, 2vw), 44px);
		--s-small: clamp(12px, min(1.9vh, 1.5vw), 30px);
		--gutter: clamp(20px, 6.5vw, 150px);
		--footer-bottom: clamp(14px, 3.4vh, 52px);
		--power: #a87400;
		--water: #007a99;
		position: fixed;
		inset: 0;
		z-index: var(--z-modal);
		pointer-events: none;
		font-family: var(--font-sans);
		color: var(--ink);
		transition: background-color 0.6s;
	}
	:global([data-theme='dark']) .story {
		--power: #f2c14e;
		--water: #5ed6f0;
	}
	/* A slide of its own dims the live map behind it. */
	.story.cover {
		background: linear-gradient(
			90deg,
			color-mix(in srgb, var(--bg) 95%, transparent) 0 72%,
			color-mix(in srgb, var(--bg) 80%, transparent)
		);
		pointer-events: auto;
	}
	/* On a touch screen the slides take every touch, so a swipe turns the page. */
	@media (pointer: coarse) {
		.story {
			pointer-events: auto;
			touch-action: pan-y;
		}
	}

	@keyframes rise {
		from {
			opacity: 0;
			translate: 0 0.6em;
		}
	}
	.card {
		position: absolute;
		inset: 0 0 calc(var(--s-small) * 4) 0;
		display: flex;
		flex-direction: column;
		justify-content: center;
		padding: 0 var(--gutter);
	}
	.card > * {
		animation: rise 0.7s both cubic-bezier(0.2, 0.7, 0.2, 1);
	}
	.card > :nth-child(2) {
		animation-delay: 0.15s;
	}
	.card > :nth-child(3) {
		animation-delay: 0.3s;
	}
	.card > :nth-child(4) {
		animation-delay: 0.45s;
	}
	h2 {
		margin: 0 0 0.35em;
		max-width: 20em;
		font-size: var(--s-title);
		font-weight: 600;
		line-height: 1.06;
		letter-spacing: -0.015em;
		text-wrap: balance;
	}
	.lede {
		margin: 0 0 1.4em;
		max-width: 36em;
		font-size: var(--s-body);
		line-height: 1.3;
		color: var(--text-secondary);
	}

	/* Title */
	.title h2 {
		max-width: 13em;
		margin-bottom: 0.55em;
		font-size: var(--s-hero);
		line-height: 1.02;
		letter-spacing: -0.025em;
	}
	.byline p {
		margin: 0.15em 0 0;
		font-size: var(--s-body);
		color: var(--text-secondary);
	}
	.byline .who {
		font-size: calc(var(--s-body) * 1.25);
		font-weight: 600;
		color: var(--ink);
	}
	.title::before {
		/* Electricity and water, the deck's two colours, as one rule above the title. */
		content: '';
		width: calc(var(--s-hero) * 2.4);
		height: calc(var(--s-hero) * 0.09);
		margin-bottom: calc(var(--s-hero) * 0.45);
		border-radius: 99px;
		background: linear-gradient(90deg, var(--power) 0 50%, var(--water) 50% 100%);
		animation: rise 0.7s both;
	}

	/* Labelled figures */
	.figures {
		display: flex;
		flex-wrap: wrap;
		gap: 0.6em 2.2em;
		margin: 0;
		font-size: var(--s-figure);
	}
	/* The number above its label, the numbers of a row level at the top. */
	.figures div {
		display: flex;
		flex-direction: column-reverse;
		justify-content: flex-end;
	}
	.figures dt {
		margin-top: 0.3em;
		font-size: calc(var(--s-body) * 0.95);
		color: var(--text-secondary);
	}
	.figures dd {
		margin: 0;
		font-weight: 600;
		line-height: 1;
		letter-spacing: -0.02em;
		font-variant-numeric: tabular-nums;
	}
	.figures dd.power {
		color: var(--power);
	}
	.figures dd.water {
		color: var(--water);
	}
	.figures.small {
		gap: 0.5em 0.9em;
		font-size: calc(var(--s-figure) * 0.72);
	}
	.figures.small {
		flex-wrap: nowrap;
	}
	.figures.small div {
		flex: 1 1 auto;
		min-width: 0;
	}
	.figures.small dt {
		font-size: calc(var(--s-body) * 0.85);
		line-height: 1.2;
	}

	/* Four ways to cool: two by two, each figure appearing in turn. */
	.cooling h2 {
		margin-bottom: 0.15em;
	}
	.cooling .lede {
		margin-bottom: 0.9em;
	}
	.flows {
		display: grid;
		grid-template-columns: repeat(2, minmax(0, 1fr));
		gap: calc(var(--s-body) * 0.6) calc(var(--s-body) * 2);
		width: min(100%, calc(58vh * 2.1));
		margin: 0;
		padding: 0;
		list-style: none;
		/* The figures' node names, in drawing units: about 26 px at 1080. */
		--flow-label-size: 16px;
	}
	/* Three figures sit in one row on a wide screen. */
	@media (min-width: 701px) {
		.flows.three {
			grid-template-columns: repeat(3, minmax(0, 1fr));
			width: min(100%, calc(58vh * 3));
		}
	}
	.flows li {
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		visibility: hidden;
		opacity: 0;
		translate: 0 0.4em;
		transition:
			opacity 0.6s cubic-bezier(0.2, 0.7, 0.2, 1),
			translate 0.6s cubic-bezier(0.2, 0.7, 0.2, 1),
			visibility 0.6s;
	}
	.flows li.shown {
		visibility: visible;
		opacity: 1;
		translate: 0 0;
		transition-property: opacity, translate;
	}
	.art {
		height: 23vh;
		display: flex;
		justify-content: center;
	}
	.art :global(svg) {
		width: auto;
		height: 100%;
	}
	.flows .name {
		margin: 0.25em 0 0;
		font-size: calc(var(--s-body) * 1.1);
		font-weight: 600;
		text-align: center;
	}
	.flows .note {
		margin: 0.05em 0 0;
		font-size: var(--s-body);
		color: var(--text-secondary);
		text-align: center;
		font-variant-numeric: tabular-nums;
	}
	.key {
		display: flex;
		gap: 1.5em;
		margin: 0.9em 0 0;
		font-size: var(--s-small);
		color: var(--text-secondary);
	}
	.key span,
	.lines span {
		display: inline-flex;
		align-items: center;
		gap: 0.45em;
	}
	.key i {
		width: 0.7em;
		height: 0.7em;
		border-radius: 50%;
	}
	.key i.power {
		background: var(--power);
	}
	.key i.water {
		background: var(--water);
	}

	/* The cost of each choice: a bar in the electricity colour, since the cost is the
	   grid's, and the water beside it. */
	.costs {
		align-self: flex-start;
		border-collapse: collapse;
		font-size: var(--s-body);
		font-variant-numeric: tabular-nums;
	}
	.costs caption {
		caption-side: bottom;
		padding-top: 0.9em;
		text-align: left;
		font-size: calc(var(--s-body) * 0.85);
		color: var(--text-secondary);
	}
	.costs thead th {
		padding-bottom: 0.4em;
		font-size: calc(var(--s-body) * 0.85);
		font-weight: 500;
		text-align: left;
		color: var(--text-secondary);
	}
	.costs thead th:last-child {
		text-align: right;
	}
	.costs tbody th {
		padding: 0.35em 1em 0.35em 0;
		font-weight: 600;
		text-align: left;
		white-space: nowrap;
	}
	.costs td {
		padding: 0.35em 0;
	}
	.bar {
		min-width: 17em;
		white-space: nowrap;
	}
	@keyframes grow {
		from {
			scale: 0 1;
		}
	}
	.fill {
		display: inline-block;
		height: 0.8em;
		margin-right: 0.45em;
		vertical-align: -0.05em;
		border-radius: 0 5px 5px 0;
		background: var(--power);
		transform-origin: left;
		animation: grow 0.9s var(--delay) both cubic-bezier(0.2, 0.7, 0.2, 1);
		transition: width 0.6s cubic-bezier(0.2, 0.7, 0.2, 1);
	}
	.value {
		font-weight: 600;
	}
	.water-cell {
		padding-left: 1.4em !important;
		white-space: nowrap;
		color: var(--water);
		font-weight: 600;
		text-align: right;
	}
	.water-cell.none {
		color: var(--text-secondary);
		font-weight: 500;
	}
	.answer {
		margin: 1.1em 0 0;
		max-width: 22em;
		font-size: calc(var(--s-body) * 1.35);
		font-weight: 500;
		line-height: 1.25;
	}
	.answer strong {
		font-weight: 700;
		color: var(--water);
	}
	.hidden {
		position: absolute;
		width: 1px;
		height: 1px;
		overflow: hidden;
		clip-path: inset(50%);
	}

	/* Captions over the live map */
	.plate {
		position: absolute;
		left: var(--gutter);
		/* Above the footer, whose credit line is longer in some regions. */
		bottom: calc(var(--footer-bottom) + max(var(--footer), calc(var(--s-small) * 3)) + 16px);
		width: min(42vw, 34em);
		max-width: calc(100vw - 2 * var(--gutter));
		box-sizing: border-box;
		padding: calc(var(--s-body) * 1.05) calc(var(--s-body) * 1.2);
		background: color-mix(in srgb, var(--panel) 94%, transparent);
		border: 1px solid var(--line);
		border-radius: 12px;
		box-shadow: var(--elev-1);
		font-size: var(--s-body);
		animation: rise 0.7s both cubic-bezier(0.2, 0.7, 0.2, 1);
	}
	.plate h2 {
		font-size: calc(var(--s-title) * 0.78);
	}
	.plate > p {
		margin: 0 0 1em;
		line-height: 1.3;
		text-wrap: pretty;
		color: var(--text-secondary);
	}
	.plate .lines {
		display: flex;
		gap: 1.4em;
		margin: 1em 0 0;
		font-size: var(--s-small);
		color: var(--text-secondary);
	}
	.lines i {
		width: 1.4em;
		height: 0.25em;
		border-radius: 2px;
	}

	/* Closing: the address, large, and the code beside it. */
	.end {
		flex-direction: row;
		align-items: center;
		justify-content: space-between;
		gap: var(--gutter);
	}
	.end-text {
		min-width: 0;
	}
	.end h2 {
		font-size: var(--s-hero);
	}
	.url {
		display: inline-block;
		font-size: calc(var(--s-title) * 0.92);
		font-weight: 600;
		letter-spacing: -0.01em;
		color: var(--text-accent);
		text-decoration-thickness: 0.06em;
		text-underline-offset: 0.18em;
		overflow-wrap: anywhere;
	}
	.code {
		flex: none;
		width: min(56vh, 40vw);
		padding: calc(var(--s-body) * 0.5);
		border-radius: 16px;
		background: #ffffff;
		box-shadow: var(--elev-1);
	}

	/* Credits and slide controls along the bottom */
	footer {
		position: absolute;
		left: var(--gutter);
		right: clamp(12px, 2.5vw, 48px);
		bottom: var(--footer-bottom);
		display: flex;
		align-items: flex-end;
		justify-content: space-between;
		gap: 16px;
		pointer-events: none;
	}
	/* A band behind the credits and controls, so map labels and lines never run
	   through them. */
	footer::before {
		content: '';
		position: absolute;
		z-index: -1;
		left: calc(-1 * var(--gutter));
		right: calc(-1 * clamp(12px, 2.5vw, 48px));
		top: -24px;
		/* Short of the screen's edge: the map's own attribution sits below. */
		bottom: -6px;
		background: linear-gradient(
			to top,
			color-mix(in srgb, var(--bg) 94%, transparent) calc(100% - 12px),
			transparent
		);
	}
	.credits {
		pointer-events: auto;
		/* A halo keeps the credits legible over the map's lines. */
		text-shadow:
			0 0 3px var(--bg),
			0 0 6px var(--bg);
		font-size: var(--s-small);
		color: var(--text-secondary);
	}
	.credits p {
		margin: 0 0 0.2em;
	}
	.credits :global(.attribution) {
		font-size: var(--s-small);
	}
	nav {
		display: flex;
		align-items: center;
		gap: 10px;
		flex: none;
		pointer-events: auto;
		font-size: var(--s-small);
		color: var(--text-secondary);
		font-variant-numeric: tabular-nums;
	}
	.progress {
		display: flex;
		gap: 5px;
		margin: 0 6px 0 0;
		padding: 0;
		list-style: none;
	}
	.progress li {
		width: clamp(14px, 1.6vw, 32px);
		height: 4px;
		border-radius: 2px;
		background: var(--line);
		transition: background-color 0.4s;
	}
	.progress li.done {
		background: var(--text-secondary);
	}
	.progress li.now {
		background: var(--ink);
	}
	output {
		min-width: 3.2em;
		text-align: right;
	}
	nav button {
		display: grid;
		place-items: center;
		width: 44px;
		height: 44px;
		border: 1px solid var(--border-strong);
		border-radius: 50%;
		background: var(--panel);
		color: var(--ink);
		cursor: pointer;
	}
	nav button svg {
		width: 20px;
		height: 20px;
		fill: none;
		stroke: currentColor;
		stroke-width: 2;
		stroke-linecap: round;
		stroke-linejoin: round;
	}
	nav button:disabled {
		opacity: 0.35;
		cursor: default;
	}
	nav button:focus-visible,
	.url:focus-visible {
		outline: 2px solid var(--accent);
		outline-offset: 2px;
	}

	/* A phone: one column, the code above the address, the controls on their own row. */
	@media (max-width: 700px) {
		.story {
			/* Leave a full row for attribution, including its expanded links. */
			--footer-bottom: max(60px, calc(env(safe-area-inset-bottom, 0px) + 48px));
			--s-title: clamp(24px, 7.4vw, 40px);
			--s-hero: clamp(30px, 9vw, 48px);
			--s-figure: clamp(26px, 8vw, 40px);
			--s-body: clamp(15px, 4.4vw, 19px);
			--s-small: 12px;
		}
		.story.cover {
			background: color-mix(in srgb, var(--bg) 95%, transparent);
		}
		.card {
			inset: 0 0 170px 0;
			justify-content: flex-start;
			padding-top: 12vh;
			overflow-y: auto;
		}
		.flows {
			gap: 12px;
			--flow-label-size: 17px;
		}
		.art {
			height: auto;
		}
		.art :global(svg) {
			width: 100%;
			height: auto;
		}
		.flows .note {
			font-size: var(--s-small);
		}
		.end {
			flex-direction: column-reverse;
			align-items: flex-start;
			justify-content: flex-start;
			gap: 24px;
		}
		/* Whoever reads this on a phone is already here; the address stays. */
		.code {
			display: none;
		}
		.plate {
			left: 12px;
			right: 12px;
			width: auto;
			max-width: none;
		}
		footer {
			left: 12px;
			right: 12px;
			flex-direction: column-reverse;
			align-items: stretch;
			gap: 8px;
		}
		footer::before {
			left: -12px;
			right: -12px;
		}
		nav {
			justify-content: flex-end;
		}
	}

	@media (prefers-reduced-motion: reduce) {
		.card > *,
		.title::before,
		.plate,
		.fill {
			animation: none;
		}
		.flows li,
		.fill {
			transition: none;
		}
	}

	.source {
		margin: var(--space-sm) 0 0;
		color: var(--text-secondary);
		font-size: 0.75rem;
	}
</style>
