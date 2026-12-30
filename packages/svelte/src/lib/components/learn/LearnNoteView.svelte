<script lang="ts">
	// KaTeX's stylesheet and fonts, bundled with the page: nothing loads from elsewhere.
	import 'katex/dist/katex.min.css';
	import { noteTerms, proseParts } from '../../learn/note.js';
	import type { LearnNote } from '../../learn/types.js';

	let { note }: { note: LearnNote } = $props();

	const terms = $derived(noteTerms(note));
	const popoverId = $props.id();
	// The HTML below is KaTeX output made at build time from the note's own TeX
	// (`typesetMath` in learn-math.ts), never text a viewer supplies.

	/** The symbol in focus: what it is, where to show it, and what put it there. Only the
	 * pointer leaving clears a hovered symbol, and only focus leaving a focused one; a
	 * click or tap holds it until the next click, tap or Escape. */
	let active = $state<{
		id: string;
		anchor: HTMLElement;
		via: 'pointer' | 'focus' | 'click';
	} | null>(null);
	let article = $state<HTMLElement>();
	let popoverWidth = $state(0);

	const term = $derived(active ? terms.get(active.id) : undefined);
	/** The lists already say what a symbol means; only a symbol elsewhere gets a popover. */
	const popover = $derived(active && term && !active.anchor.closest('.terms') ? active : null);
	const position = $derived.by(() => {
		if (!popover || !article) return null;
		const box = article.getBoundingClientRect();
		const at = popover.anchor.getBoundingClientRect();
		// Kept inside the note's margins.
		const left = Math.max(12, Math.min(at.left - box.left, box.width - popoverWidth - 12));
		return { top: at.bottom - box.top + 6, left };
	});

	// Every occurrence of the symbol in focus is marked, in the equations and the text.
	$effect(() => {
		if (!article || !active) return;
		const marked = article.querySelectorAll<HTMLElement>(`[data-sym="${CSS.escape(active.id)}"]`);
		for (const element of marked) element.dataset.active = '';
		return () => {
			for (const element of marked) delete element.dataset.active;
		};
	});

	const symbolAt = (target: EventTarget | null) =>
		target instanceof Element ? target.closest<HTMLElement>('[data-sym]') : null;

	function point(event: PointerEvent) {
		// A tap is a click; only a pointer that hovers shows a symbol on its way past.
		if (event.pointerType === 'touch' || active?.via === 'click') return;
		const anchor = symbolAt(event.target);
		if (anchor) active = { id: anchor.dataset.sym!, anchor, via: 'pointer' };
	}
	function leave(event: PointerEvent) {
		if (active?.via !== 'pointer' || event.pointerType === 'touch') return;
		if (symbolAt(event.relatedTarget) !== active?.anchor) active = null;
	}
	function focus(event: FocusEvent) {
		const anchor = symbolAt(event.target);
		if (anchor) active = { id: anchor.dataset.sym!, anchor, via: 'focus' };
	}
	function blur(event: FocusEvent) {
		if (active?.via === 'focus' && !symbolAt(event.relatedTarget)) active = null;
	}
	function click(event: MouseEvent) {
		const anchor = symbolAt(event.target);
		if (!anchor) {
			active = null;
			return;
		}
		const id = anchor.dataset.sym!;
		active = active?.via === 'click' && active.id === id ? null : { id, anchor, via: 'click' };
	}
	// Escape lets go of the symbol in focus, wherever focus is: a tapped symbol in an
	// equation does not take focus.
	function key(event: KeyboardEvent) {
		if (event.key === 'Escape' && active && !event.defaultPrevented) {
			active = null;
			event.preventDefault();
		}
	}
</script>

{#snippet inline(id: string)}
	{@const found = terms.get(id)}
	{#if found}{@html note.math.inline[found.tex] ?? ''}{/if}
{/snippet}

{#snippet termList(title: string, list: typeof note.symbols)}
	<section class="terms" aria-label={title}>
		<h3>{title}</h3>
		<ul>
			{#each list as item (item.id)}
				<li>
					<button type="button" class="symbol" data-sym={item.id}>{@render inline(item.id)}</button>
					<span class="meaning">
						{item.meaning}{#if item.unit}<span class="unit">{item.unit}</span>{/if}
					</span>
				</li>
			{/each}
		</ul>
	</section>
{/snippet}

<svelte:window onkeydown={key} />

<!-- Pointer, focus and click are watched on the whole note, since the symbols inside
     the typeset equations are static HTML. -->
<!-- svelte-ignore a11y_no_noninteractive_element_interactions, a11y_click_events_have_key_events -->
<article
	class="learn"
	bind:this={article}
	onpointerover={point}
	onpointerout={leave}
	onfocusin={focus}
	onfocusout={blur}
	onclick={click}
>
	<h2>{note.title}</h2>
	<p class="summary">{note.summary}</p>

	{#each note.sections as section, n (section.heading)}
		<section>
			<h3><span class="number" aria-hidden="true">{n + 1}</span>{section.heading}</h3>
			<p>
				{#each proseParts(section.text) as part, i (i)}
					{#if part.kind === 'text'}{part.text}{:else}<button
							type="button"
							class="ref"
							data-sym={part.id}
							aria-describedby={popover?.id === part.id ? popoverId : undefined}
						>
							{@render inline(part.id)}
						</button>{/if}
				{/each}
			</p>
			{#each section.equations as tex, k (tex)}
				<div class="equation">
					<div class="math">{@html note.math.display[tex] ?? ''}</div>
					<span class="tag" aria-label="Equation {n + 1}.{k + 1}">({n + 1}.{k + 1})</span>
				</div>
			{/each}
		</section>
	{/each}

	{@render termList('Symbols', note.symbols)}
	{#if note.sensitivities.length}{@render termList('Sensitivities', note.sensitivities)}{/if}

	{#if popover && term && position}
		<div
			class="popover glass"
			id={popoverId}
			role="tooltip"
			style:top="{position.top}px"
			style:left="{position.left}px"
			bind:offsetWidth={popoverWidth}
		>
			<span class="popover-symbol">{@html note.math.inline[term.tex] ?? ''}</span>
			<span>{term.meaning}</span>
			{#if term.unit}<span class="unit">{term.unit}</span>{/if}
		</div>
	{/if}
</article>

<style>
	.learn {
		position: relative;
		padding: var(--space-xl) var(--space-xl) var(--space-3xl);
		color: var(--ink);
		font: var(--fs-body) / var(--lh-normal) var(--font-sans);
	}
	/* Set like a clause of a technical standard: the title on the rating plate's wide
	   letters, numbered sections and numbered equations, Computer Modern for the math. */
	h2 {
		margin: 0 0 var(--space-xs);
		font: 600 var(--fs-display) / var(--lh-tight) var(--font-wide);
		letter-spacing: -0.005em;
	}
	.summary {
		margin: 0 0 var(--space-3xl);
		color: var(--text-secondary);
	}
	section + section {
		margin-top: var(--space-3xl);
	}
	h3 {
		display: flex;
		align-items: baseline;
		gap: var(--space-md);
		margin: 0 0 var(--space-xs);
		font: 600 var(--fs-heading) / var(--lh-snug) var(--font-wide);
	}
	.number {
		min-width: 1.1em;
		color: var(--text-tertiary);
		font-variant-numeric: tabular-nums lining-nums;
	}
	/* The term lists are reference matter: smaller, unnumbered. */
	.terms h3 {
		font: 600 var(--fs-label) / var(--lh-snug) var(--font-sans);
		letter-spacing: 0.06em;
		text-transform: uppercase;
		color: var(--text-secondary);
	}
	p {
		margin: 0;
	}
	.equation {
		display: grid;
		grid-template-columns: minmax(0, 1fr) auto;
		align-items: center;
		gap: var(--space-lg);
		margin-top: var(--space-lg);
		padding: var(--space-md) var(--space-lg);
		border-radius: var(--radius-panel);
		background: var(--raised);
	}
	.math {
		/* A wide equation scrolls inside its own box, never the panel. */
		overflow-x: auto;
		overflow-y: hidden;
		overscroll-behavior-x: contain;
	}
	.tag {
		color: var(--text-tertiary);
		font-size: var(--fs-label);
		font-variant-numeric: tabular-nums lining-nums;
		white-space: nowrap;
	}
	.equation :global(.katex-display) {
		margin: 0;
	}
	.equation :global(.katex) {
		font-size: 1.12em;
	}
	/* The typeset symbols: pointing at one shows what it means. */
	.learn :global([data-sym]) {
		border-radius: var(--radius-sm);
		transition:
			background-color var(--dur-fast) var(--ease-out),
			color var(--dur-fast) var(--ease-out);
	}
	.equation :global([data-sym]) {
		cursor: help;
	}
	.equation :global([data-sym]:hover),
	.learn :global([data-sym][data-active]) {
		background: var(--accent-soft);
	}
	.learn :global([data-sym][data-active]) {
		color: var(--text-accent);
		box-shadow: 0 0 0 2px var(--accent-soft);
	}
	button {
		font: inherit;
		color: inherit;
		background: none;
		border: 0;
		padding: 0 var(--space-3xs);
		margin: 0;
		cursor: pointer;
	}
	button:focus-visible {
		outline: 2px solid var(--accent);
		outline-offset: 1px;
	}
	.ref {
		border-bottom: 1px dotted var(--border-strong);
		border-radius: var(--radius-sm) var(--radius-sm) 0 0;
	}
	/* One symbol column for the whole list, as wide as its widest symbol. */
	.terms ul {
		display: grid;
		grid-template-columns: minmax(3.5em, max-content) 1fr;
		column-gap: var(--space-lg);
		list-style: none;
		margin: var(--space-sm) 0 0;
		padding: 0;
	}
	.terms li {
		display: grid;
		grid-column: 1 / -1;
		grid-template-columns: subgrid;
		align-items: baseline;
		padding: var(--space-xs) 0;
		border-top: 1px solid var(--line);
	}
	.symbol {
		justify-self: start;
		padding: var(--space-3xs) var(--space-2xs);
	}
	.meaning {
		color: var(--ink);
	}
	.unit {
		display: block;
		color: var(--text-tertiary);
		font-size: var(--fs-label);
	}
	.popover {
		position: absolute;
		z-index: 1;
		display: grid;
		gap: var(--space-3xs);
		/* The measured width sets the left inset. Keep it independent of that
		   inset so a symbol near the right edge cannot trigger a resize loop. */
		box-sizing: border-box;
		width: max-content;
		max-width: min(280px, calc(100% - 24px));
		padding: var(--space-sm) var(--space-md);
		border: 1px solid var(--line);
		border-radius: var(--radius-panel);
		background: var(--raised);
		box-shadow: var(--elev-1);
		font-size: var(--fs-label);
		line-height: var(--lh-snug);
		pointer-events: none;
	}
	.popover-symbol {
		font-size: var(--fs-body);
	}
</style>
