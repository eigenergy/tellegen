<script lang="ts">
	import type { Snippet } from 'svelte';

	/** One action in a `MapActionBar`: an icon, a label, and the key that runs
	 * it, shown where a keyboard is likely. `pressed` marks a mode the action
	 * turns on and off; `pressedLabel` and `pressedShortcut` replace the label
	 * and key while it is on, in the same width, so the bar does not move. */
	let {
		label,
		shortcut,
		pressed,
		pressedLabel,
		pressedShortcut,
		ariaLabel,
		disabled = false,
		tone = 'accent',
		icon,
		onclick,
		...rest
	}: {
		label: string;
		shortcut?: string;
		pressed?: boolean;
		pressedLabel?: string;
		pressedShortcut?: string;
		/** A fuller name for assistive technology when the visible label is short. */
		ariaLabel?: string;
		disabled?: boolean;
		/** `accent` for the bar's main action, `plain` for the others. */
		tone?: 'accent' | 'plain';
		icon?: Snippet;
		onclick: () => void;
		/** Other attributes, such as `data-*` hooks for a guided tour. */
		[attribute: `data-${string}`]: string;
	} = $props();
	const on = $derived(!!pressed);
</script>

<button
	{...rest}
	type="button"
	class={['map-action', tone]}
	aria-pressed={pressed}
	aria-label={ariaLabel}
	aria-keyshortcuts={on ? (pressedShortcut ?? shortcut) : shortcut}
	{disabled}
	{onclick}
>
	{#if icon}<span class="icon" aria-hidden="true">{@render icon()}</span>{/if}
	<span class="stack">
		<span class={{ off: on && pressedLabel }}>{label}</span>
		{#if pressedLabel}<span class={{ off: !on }}>{pressedLabel}</span>{/if}
	</span>
	{#if shortcut}
		<span class="stack keys" aria-hidden="true">
			<kbd class={{ off: on && pressedShortcut }}>{shortcut}</kbd>
			{#if pressedShortcut}<kbd class={{ off: !on }}>{pressedShortcut}</kbd>{/if}
		</span>
	{/if}
</button>

<style>
	.map-action {
		display: inline-flex;
		align-items: center;
		gap: 8px;
		min-height: 44px;
		padding: 0 12px;
		border: 1px solid transparent;
		border-radius: var(--radius-control);
		font: inherit;
		font-size: var(--fs-body);
		font-weight: 600;
		white-space: nowrap;
		cursor: pointer;
		transition:
			background-color var(--dur-fast) var(--ease-out),
			border-color var(--dur-fast) var(--ease-out),
			color var(--dur-fast) var(--ease-out);
	}
	.accent {
		background: var(--accent-fill);
		color: var(--on-accent);
	}
	.accent:hover:not(:disabled, [aria-pressed='true']) {
		background: color-mix(in srgb, var(--accent-fill) 86%, var(--ink));
	}
	.accent[aria-pressed='true'] {
		background: var(--accent-soft);
		border-color: var(--accent);
		color: var(--text-accent);
	}
	.plain {
		background: transparent;
		border-color: var(--line);
		color: var(--ink);
	}
	.plain:hover:not(:disabled) {
		background: var(--surface-hover);
	}
	.map-action:disabled {
		opacity: 0.55;
		cursor: default;
	}
	.map-action:focus-visible {
		outline: 2px solid var(--focus-ring);
		outline-offset: 2px;
	}
	/* Both labels share one grid cell, so the button is as wide as the longer. */
	.stack {
		display: inline-grid;
		align-items: center;
	}
	.stack > * {
		grid-area: 1 / 1;
		text-align: center;
	}
	.off {
		visibility: hidden;
	}
	.icon {
		display: inline-grid;
		place-items: center;
		width: 18px;
		height: 18px;
	}
	.icon :global(svg) {
		width: 18px;
		height: 18px;
	}
	kbd {
		min-width: 18px;
		padding: 1px 5px;
		border: 1px solid currentColor;
		border-radius: var(--radius-sm);
		font-family: var(--font-mono);
		font-size: var(--fs-meta);
		font-weight: 500;
		line-height: 1.3;
		text-align: center;
		opacity: 0.75;
	}
	@media (pointer: coarse) {
		.keys {
			display: none;
		}
	}
</style>
