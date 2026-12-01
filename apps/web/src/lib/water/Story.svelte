<script lang="ts">
	import { untrack } from 'svelte';
	import { getAppState } from '@tellegen/svelte';
	import Attribution from './Attribution.svelte';
	import type { Cooling } from './datacenter.js';
	import type { SitedPlant } from './plants.js';
	import type { Scenario } from './scenario.svelte.js';

	let {
		plants,
		scenario,
		ready
	}: { plants: readonly SitedPlant[]; scenario: Scenario; ready: boolean } = $props();

	const app = getAppState();

	/** Each step is one click. `slide` is the number shown; a slide can take several steps. */
	interface Step {
		slide: number;
		kind: 'title' | 'gap' | 'map' | 'worth';
		view?: 'country' | 'city';
		cooling?: Cooling;
		caption?: string;
		detail?: string;
	}
	const steps: Step[] = [
		{ slide: 1, kind: 'title' },
		{ slide: 2, kind: 'gap' },
		{
			slide: 3,
			kind: 'map',
			view: 'country',
			caption: 'Most of the UAE’s drinking water is desalinated at these plants.',
			detail: 'Each plant is connected to the power grid, and desalination runs on electricity.'
		},
		{
			slide: 4,
			kind: 'map',
			view: 'city',
			cooling: 'evaporative',
			caption: 'A data center cooled by evaporating public water',
			detail:
				'The water is made at the plants on the blue lines, which draw power to make it. The data center draws power at its site.'
		},
		{
			slide: 4,
			kind: 'map',
			view: 'city',
			cooling: 'dry',
			caption: 'The same data center cooled by air',
			detail: 'It uses no water. It uses more electricity, all of it at the site.'
		},
		{
			slide: 4,
			kind: 'map',
			view: 'city',
			cooling: 'desalination',
			caption: 'The same data center evaporating water it desalinates itself',
			detail:
				'It uses the same water, made by a unit at the site. The public plants are left alone.'
		},
		{ slide: 5, kind: 'worth' }
	];
	const VIEW = {
		country: { center: [53.1, 23.75] as [number, number], zoom: 7.1 },
		city: { center: [53.7, 24.05] as [number, number], zoom: 7.7 }
	};

	let index = $state(0);
	const step = $derived(steps[index]);
	/** The site: the bus nearest a point inland of Abu Dhabi city that is not a water plant's. */
	const SITE = [54.62, 24.33];
	const home = $derived.by(() => {
		const taken = new Set(plants.map((p) => p.bus));
		let best: { id: number; d: number } | null = null;
		for (const bus of app.activeLocal?.network?.buses ?? []) {
			if (taken.has(bus.id)) continue;
			const d = Math.hypot(bus.lon - SITE[0], bus.lat - SITE[1]);
			if (!best || d < best.d) best = { id: bus.id, d };
		}
		return best?.id ?? null;
	});

	// Each step sets the model, and the map follows it.
	$effect(() => {
		if (!ready || home === null) return;
		const { cooling, view } = step;
		const bus = home;
		untrack(() => {
			scenario.site = cooling ? bus : null;
			if (cooling) scenario.cooling = cooling;
			app.requestCamera({ ...VIEW[view ?? 'country'], bearing: 0, pitch: 0 });
		});
	});

	function go(by: number) {
		index = Math.min(steps.length - 1, Math.max(0, index + by));
	}
	function key(event: KeyboardEvent) {
		if (event.defaultPrevented || event.metaKey || event.ctrlKey || event.altKey) return;
		if (['ArrowRight', 'PageDown', ' ', 'Enter'].includes(event.key)) go(1);
		else if (['ArrowLeft', 'PageUp', 'Backspace'].includes(event.key)) go(-1);
		else if (event.key === 'Home') index = 0;
		else if (event.key === 'End') index = steps.length - 1;
		else return;
		event.preventDefault();
	}
</script>

<svelte:window onkeydown={key} />

<div class="story" class:cover={step.kind !== 'map'}>
	{#key index}
		{#if step.kind === 'title'}
			<section class="card">
				<h2 class="title">The water and energy footprint of a data center</h2>
				<p class="who">Samuel Talkington</p>
				<p class="where">Harvard University</p>
				<p class="where">4th Abu Dhabi Water and Energy Majlis, 8 December 2026</p>
			</section>
		{:else if step.kind === 'gap'}
			<section class="card">
				<h2>We can see electricity. We cannot yet see water.</h2>
				<div class="pair">
					<p>People reached</p>
					<div class="row"><span class="bar power" style:width="64%"></span>Electricity, 92%</div>
					<div class="row">
						<span class="bar water" style:width="51.5%"></span>Safely managed drinking water, 74%
					</div>
				</div>
				<div class="pair">
					<p>Invested in 2025</p>
					<div class="row">
						<span class="bar power" style:width="64%"></span>Clean energy, $2.2 trillion
					</div>
					<div class="row">
						<span class="bar water" style:width="11.7%"></span>Water utilities, $401 billion
					</div>
				</div>
			</section>
		{:else if step.kind === 'worth'}
			<section class="card">
				<h2>When is it worth spending electricity to save water?</h2>
				<div class="sum">
					<div class="term power">Extra electricity cost of cooling by air</div>
					<div class="op">÷</div>
					<div class="term water">Water it saves</div>
					<div class="op">=</div>
					<div class="term">Break-even price of a cubic meter</div>
				</div>
				<p class="line">
					If water costs less than that, evaporating it is cheaper. If it costs more, cooling by air
					is.
				</p>
				<p class="line">
					The answer changes from site to site, because the price of electricity does. For scale,
					making a cubic meter by reverse osmosis takes about 3 kWh.
				</p>
				<p class="line">This model works it out for any point on the grid.</p>
				<a class="open" href="/water-visible/" data-sveltekit-reload>tellegen.dev/water-visible</a>
			</section>
		{:else}
			<section class="plate">
				<h2>{step.caption}</h2>
				<p>{step.detail}</p>
			</section>
		{/if}
	{/key}

	<nav aria-label="Slides">
		<Attribution />
		<button type="button" onclick={() => go(-1)} disabled={index === 0} aria-label="Previous">
			←
		</button>
		<output>{step.slide} / 5</output>
		<button
			type="button"
			onclick={() => go(1)}
			disabled={index === steps.length - 1}
			aria-label="Next"
		>
			→
		</button>
	</nav>
</div>

<style>
	.story {
		position: fixed;
		inset: 0;
		z-index: var(--z-modal);
		pointer-events: none;
		font-family: var(--font-sans);
		color: var(--ink);
		transition: background-color 0.6s;
	}
	/* A text slide dims the live map behind it. */
	.story.cover {
		background: color-mix(in srgb, var(--bg) 88%, transparent);
		pointer-events: auto;
	}
	@keyframes rise {
		from {
			opacity: 0;
			translate: 0 24px;
		}
	}
	.card {
		position: absolute;
		inset: 0;
		display: flex;
		flex-direction: column;
		justify-content: center;
		padding: 0 clamp(24px, 7vw, 140px);
		max-width: 1500px;
	}
	.card > * {
		animation: rise 0.6s both;
	}
	.card > :nth-child(2) {
		animation-delay: 0.25s;
	}
	.card > :nth-child(3) {
		animation-delay: 0.5s;
	}
	.card > :nth-child(4) {
		animation-delay: 0.75s;
	}
	.card > :nth-child(5) {
		animation-delay: 1s;
	}
	.card > :nth-child(6) {
		animation-delay: 1.25s;
	}
	h2.title {
		margin: 0 0 0.5em;
		font-size: clamp(40px, min(6.2vw, 10.85vh), 112px);
		font-weight: 600;
		line-height: 1.05;
	}
	h2 {
		margin: 0 0 0.6em;
		font-size: clamp(30px, min(4vw, 7vh), 72px);
		font-weight: 600;
		line-height: 1.1;
	}
	.who {
		margin: 0;
		font-size: clamp(22px, min(2.3vw, 4.02vh), 42px);
		font-weight: 500;
	}
	.where {
		margin: 0.2em 0 0;
		font-size: clamp(16px, min(1.6vw, 2.8vh), 30px);
		color: var(--text-secondary);
	}
	.pair {
		margin-bottom: clamp(16px, 2.6vw, 44px);
	}
	.pair p {
		margin: 0 0 0.3em;
		font-size: clamp(16px, min(1.6vw, 2.8vh), 30px);
		color: var(--text-secondary);
	}
	.row {
		display: flex;
		align-items: center;
		gap: 0.6em;
		margin-top: 8px;
		font-size: clamp(15px, min(1.6vw, 2.8vh), 30px);
		font-weight: 600;
		white-space: nowrap;
	}
	@keyframes grow {
		from {
			scale: 0 1;
		}
	}
	.bar {
		flex: none;
		height: 1.7em;
		border-radius: var(--radius-panel);
		transform-origin: left;
		animation: grow 0.9s 0.5s both cubic-bezier(0.2, 0.7, 0.2, 1);
	}
	.pair:nth-child(3) .bar {
		animation-delay: 1s;
	}
	.sum > * {
		animation: rise 0.6s both;
	}
	.sum > :nth-child(1) {
		animation-delay: 0.4s;
	}
	.sum > :nth-child(2),
	.sum > :nth-child(3) {
		animation-delay: 0.9s;
	}
	.sum > :nth-child(4),
	.sum > :nth-child(5) {
		animation-delay: 1.4s;
	}
	.bar.power,
	.term.power {
		background: #f2c14e;
		color: #0f141a;
	}
	.bar.water,
	.term.water {
		background: #5ed6f0;
		color: #0f141a;
	}
	.sum {
		display: flex;
		align-items: stretch;
		gap: clamp(8px, 1.2vw, 24px);
		margin-bottom: clamp(16px, 2.4vw, 44px);
	}
	.term {
		display: flex;
		align-items: center;
		flex: 0 1 11em;
		padding: 0.6em 0.8em;
		border: 2px solid var(--border-strong);
		border-radius: var(--radius-panel);
		font-size: clamp(17px, min(1.9vw, 3.32vh), 36px);
		font-weight: 600;
		line-height: 1.2;
	}
	.op {
		align-self: center;
		font-size: clamp(24px, min(3vw, 5.25vh), 56px);
		color: var(--text-secondary);
	}
	.line {
		margin: 0 0 0.6em;
		max-width: 34em;
		font-size: clamp(17px, min(1.8vw, 3.15vh), 34px);
		line-height: 1.35;
	}
	.open {
		margin-top: 0.4em;
		font-size: clamp(24px, min(3.2vw, 5.6vh), 60px);
		font-weight: 600;
		color: var(--text-accent);
		pointer-events: auto;
	}
	.plate {
		position: absolute;
		left: clamp(12px, 3vw, 56px);
		bottom: clamp(64px, 6vw, 96px);
		width: min(40vw, 760px);
		min-width: min(92vw, 320px);
		box-sizing: border-box;
		padding: clamp(16px, 2vw, 36px);
		background: var(--panel);
		border: 1px solid var(--line);
		border-radius: var(--radius-panel);
		box-shadow: var(--elev-1);
		animation: rise 0.6s both;
	}
	.plate h2 {
		margin: 0 0 0.35em;
		font-size: clamp(22px, min(2.6vw, 4.55vh), 50px);
	}
	.plate p {
		margin: 0;
		font-size: clamp(16px, min(1.55vw, 2.71vh), 30px);
		line-height: 1.35;
		color: var(--text-secondary);
	}
	nav {
		position: absolute;
		right: clamp(12px, 3vw, 56px);
		bottom: clamp(12px, 2vw, 32px);
		display: flex;
		align-items: center;
		gap: 10px;
		pointer-events: auto;
		font-size: 15px;
		color: var(--text-secondary);
	}
	nav button {
		width: 44px;
		height: 44px;
		border: 1px solid var(--line);
		border-radius: var(--radius-control);
		background: var(--panel);
		color: var(--ink);
		font: inherit;
		font-size: 20px;
		cursor: pointer;
	}
	nav button:disabled {
		opacity: 0.4;
		cursor: default;
	}
	nav button:focus-visible,
	.open:focus-visible {
		outline: 2px solid var(--focus-ring);
		outline-offset: 2px;
	}
	@media (prefers-reduced-motion: reduce) {
		.card > *,
		.sum > *,
		.bar,
		.plate {
			animation: none;
		}
	}
</style>
