<script lang="ts">
	import { onDestroy, tick, untrack } from 'svelte';
	import { getCommandRegistry } from '../commands.svelte.js';
	import { getAppState } from '../context.svelte.js';
	import {
		TourState,
		browserTourStorage,
		findTarget,
		noteAutoStart,
		placeCard,
		shouldAutoStart,
		type TourOutcome,
		type TourRect,
		type TourStep
	} from '../tour.svelte.js';

	let {
		id,
		steps,
		ready = true,
		autoStart = true,
		command = 'Show tour',
		delay = 700
	}: {
		/** Names the tour in storage: a visitor who finished or skipped it does not see it again. */
		id: string;
		steps: readonly TourStep[];
		/** True once the page has what the steps point at, such as an open case. The
		 * tour starts by itself only after this, and once a step's control is on screen. */
		ready?: boolean;
		/** Start on a visitor's first visit. "Show tour" works either way. */
		autoStart?: boolean;
		/** Title of the command palette and Help menu entry that replays the tour; null for none. */
		command?: string | null;
		/** Milliseconds to wait after the controls appear, so the page settles first. */
		delay?: number;
	} = $props();

	const uid = $props.id();
	const tour = new TourState(
		() => id,
		() => steps
	);

	/** A provider's context, or null when the tour is used without one. */
	const optional = <T,>(get: () => T): T | null => {
		try {
			return get();
		} catch {
			return null;
		}
	};
	// Replay from the command palette and the Help menu, where a provider is present.
	const registry = optional(getCommandRegistry);
	// It also says what the header and a phone's bottom sheet cover.
	const app = optional(getAppState);
	$effect(() => {
		if (!registry || !command) return;
		const title = command;
		// `register` reads the list it writes, so keep it out of this effect's dependencies.
		return untrack(() =>
			registry.register({
				id: 'tour:show',
				title,
				keywords: ['tour', 'help', 'guide', 'introduction', 'tutorial', 'start'],
				menu: true,
				// The palette returns focus as it closes; open after it has.
				run: () => setTimeout(open, 0)
			})
		);
	});

	// Start by itself once: after `ready`, when a step's control is on screen and the
	// page has had a moment to settle, and never over an open dialog.
	$effect(() => {
		if (!ready || !autoStart || !shouldAutoStart(id, browserTourStorage())) return;
		const until = performance.now() + 15_000;
		let timer = setTimeout(function attempt() {
			const settled =
				steps.some((step) => step.target !== undefined && findTarget(step)) &&
				!document.querySelector('[aria-modal="true"]');
			if (settled && document.visibilityState === 'visible') {
				timer = setTimeout(() => {
					if (tour.active || !shouldAutoStart(id, browserTourStorage())) return;
					noteAutoStart(id);
					open();
				}, delay);
			} else if (performance.now() < until) timer = setTimeout(attempt, 300);
		}, 300);
		return () => clearTimeout(timer);
	});

	let card = $state.raw<HTMLElement | undefined>(undefined);
	let returnTo: HTMLElement | null = null;
	let announcement = $state('');

	function open() {
		if (tour.active) return;
		const focused = document.activeElement;
		returnTo = focused instanceof HTMLElement && focused !== document.body ? focused : null;
		if (tour.start()) void focusCard();
	}
	async function focusCard() {
		await tick();
		if (card && !card.contains(document.activeElement)) card.focus({ preventScroll: true });
	}
	function end(outcome: TourOutcome) {
		const hadFocus = !!card?.contains(document.activeElement);
		tour.finish(outcome);
		announcement = '';
		if (hadFocus && returnTo?.isConnected) returnTo.focus({ preventScroll: true });
		returnTo = null;
	}
	function move(direction: 1 | -1) {
		if (direction === 1 && tour.isLast) return end('done');
		if (direction === 1) tour.next();
		else tour.back();
		const step = tour.step;
		if (step) {
			const { at, of } = tour.position;
			announcement = `${step.title}. ${step.body} Step ${at} of ${of}.`;
			void focusCard();
		}
	}
	onDestroy(() => {
		if (tour.active) tour.index = -1;
	});

	// Follow the control as the page scrolls, resizes or its panels move.
	let rect = $state.raw<TourRect | null>(null);
	let innerWidth = $state(0);
	let innerHeight = $state(0);
	let cardSize = $state({ width: 0, height: 0 });
	/** Whether the card and ring glide when they move. The card is first laid out
	 * hidden, before it has a size, at a place that can be off screen; gliding from
	 * there would show it off screen. So it appears in place, and glides only between
	 * steps, a frame after it has its real size. A resize, such as a phone turning,
	 * jumps too. */
	let glide = $state(false);
	$effect(() => {
		if (!tour.active || cardSize.height === 0) {
			glide = false;
			return;
		}
		if (glide) return;
		const frame = requestAnimationFrame(() => (glide = true));
		return () => cancelAnimationFrame(frame);
	});
	const PAD = 6;
	function padded(r: DOMRect): TourRect {
		const top = Math.max(r.top - PAD, 2);
		const left = Math.max(r.left - PAD, 2);
		return {
			top,
			left,
			width: Math.min(r.right + PAD, window.innerWidth - 2) - left,
			height: Math.min(r.bottom + PAD, window.innerHeight - 2) - top
		};
	}
	$effect(() => {
		const step = tour.step;
		if (!step) return;
		let first = true;
		const measure = () => {
			const target = findTarget(step);
			if (target && first) target.scrollIntoView({ block: 'nearest', inline: 'nearest' });
			first = false;
			const r = target?.getBoundingClientRect();
			// Pad the control, but keep the ring inside the window.
			const next = r ? padded(r) : null;
			// Read without tracking: a move must not restart this effect.
			const last = untrack(() => rect);
			if (
				next?.top !== last?.top ||
				next?.left !== last?.left ||
				next?.width !== last?.width ||
				next?.height !== last?.height
			)
				rect = next;
		};
		measure();
		const interval = setInterval(measure, 250);
		window.addEventListener('scroll', measure, { capture: true, passive: true });
		window.addEventListener('resize', measure);
		return () => {
			clearInterval(interval);
			window.removeEventListener('scroll', measure, { capture: true });
			window.removeEventListener('resize', measure);
		};
	});
	const place = $derived(
		placeCard(rect, cardSize, { width: innerWidth, height: innerHeight }, tour.step?.placement, {
			top: app?.headerInset ?? 0,
			bottom: app?.sheetInset ?? 0
		})
	);

	function onkeydown(event: KeyboardEvent) {
		if (!tour.active || event.defaultPrevented) return;
		if (event.key === 'Escape') {
			event.preventDefault();
			end('skipped');
			return;
		}
		const focused = document.activeElement;
		const ours = !!card?.contains(focused) || focused === document.body;
		if (!ours || event.altKey || event.metaKey || event.ctrlKey) return;
		if (event.key === 'ArrowRight' || event.key === 'ArrowLeft') {
			event.preventDefault();
			move(event.key === 'ArrowRight' ? 1 : -1);
		}
	}
</script>

<svelte:window {onkeydown} onresize={() => (glide = false)} bind:innerWidth bind:innerHeight />

<div class="sr-only" aria-live="polite">{announcement}</div>
{#if tour.step}
	{@const step = tour.step}
	{@const position = tour.position}
	<div class="tour">
		{#if rect && place.side !== 'over'}
			<div
				class={['spot', { glide }]}
				aria-hidden="true"
				style:top="{rect.top}px"
				style:left="{rect.left}px"
				style:width="{rect.width}px"
				style:height="{rect.height}px"
			></div>
		{:else if !rect}
			<div class="dim" aria-hidden="true"></div>
		{/if}
		<div
			class={['card', { glide }]}
			role="dialog"
			aria-modal="false"
			aria-labelledby="{uid}-title"
			aria-describedby="{uid}-body {uid}-count"
			tabindex="-1"
			bind:this={card}
			bind:offsetWidth={cardSize.width}
			bind:offsetHeight={cardSize.height}
			style:top="{place.top}px"
			style:left="{place.left}px"
			style:visibility={cardSize.height ? null : 'hidden'}
		>
			<h2 id="{uid}-title">{step.title}</h2>
			<p id="{uid}-body">{step.body}</p>
			<div class="actions">
				<button type="button" class="skip" onclick={() => end('skipped')}>Skip</button>
				<span class="count" id="{uid}-count">{position.at} of {position.of}</span>
				{#if position.at > 1}
					<button type="button" onclick={() => move(-1)}>Back</button>
				{/if}
				<button type="button" class="primary" onclick={() => move(1)}>
					{tour.isLast ? 'Done' : 'Next'}
				</button>
			</div>
		</div>
	</div>
{/if}

<style>
	.tour {
		/* Light enough to read the page through; a dark map needs a deeper scrim to show. */
		--tour-dim: rgb(12 18 28 / 0.26);
		position: fixed;
		inset: 0;
		z-index: var(--z-tour);
		pointer-events: none;
	}
	:global(.tellegen[data-theme='dark']) .tour {
		--tour-dim: rgb(0 0 0 / 0.45);
	}
	.spot {
		position: fixed;
		border-radius: 8px;
		box-shadow:
			0 0 0 2px rgb(var(--accent-rgb) / 0.75),
			0 0 0 9999px var(--tour-dim);
		animation: fade-in var(--dur-med) var(--ease-out);
	}
	.dim {
		position: fixed;
		inset: 0;
		background: var(--tour-dim);
		animation: fade-in var(--dur-med) var(--ease-out);
	}
	.card {
		position: fixed;
		box-sizing: border-box;
		width: min(320px, calc(100vw - 24px));
		padding: var(--space-lg) var(--space-xl) var(--space-md);
		border: 1px solid var(--border-default);
		border-radius: var(--radius-panel);
		background: var(--surface-panel);
		box-shadow: var(--elev-menu);
		color: var(--text-primary);
		pointer-events: auto;
		animation: rise-in var(--dur-med) var(--ease-out);
	}
	.spot.glide {
		transition-property: top, left, width, height;
		transition-duration: var(--dur-slow);
		transition-timing-function: var(--ease-in-out);
	}
	.card.glide {
		transition-property: top, left;
		transition-duration: var(--dur-slow);
		transition-timing-function: var(--ease-in-out);
	}
	.card:focus {
		outline: none;
	}
	.card:focus-visible {
		border-color: var(--focus-ring);
	}
	h2 {
		margin: 0 0 var(--space-2xs);
		font-size: var(--fs-title);
		font-weight: 600;
		line-height: var(--lh-snug);
	}
	p {
		margin: 0;
		font-size: var(--fs-body);
		line-height: var(--lh-normal);
		color: var(--text-secondary);
	}
	.actions {
		display: flex;
		align-items: center;
		gap: var(--space-xs);
		margin-top: var(--space-lg);
	}
	.count {
		margin-right: auto;
		margin-left: var(--space-xs);
		font-size: var(--fs-meta);
		color: var(--text-tertiary);
	}
	button {
		min-height: 32px;
		padding: 5px 12px;
		border: 1px solid var(--border-default);
		border-radius: var(--radius-control);
		background: transparent;
		color: var(--text-primary);
		font: inherit;
		font-size: var(--fs-control);
		cursor: pointer;
	}
	button:hover {
		background: var(--surface-hover);
	}
	button.primary {
		border-color: var(--accent-fill);
		background: var(--accent-fill);
		color: var(--on-accent);
	}
	button.skip {
		padding-inline: 4px;
		border-color: transparent;
		color: var(--text-secondary);
	}
	button:focus-visible {
		outline: 2px solid var(--focus-ring);
		outline-offset: 2px;
	}
	@keyframes fade-in {
		from {
			opacity: 0;
		}
	}
	@keyframes rise-in {
		from {
			opacity: 0;
			translate: 0 4px;
		}
	}
</style>
