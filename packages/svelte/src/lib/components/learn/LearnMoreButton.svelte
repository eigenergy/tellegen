<script lang="ts">
	import { getAppState, getController } from '../../context.svelte.js';
	import { getPanelLayout } from '../../panels.svelte.js';
	import { getLearnMore } from '../../learn/state.svelte.js';

	/** Opens the Learn more panel. Shows nothing when there is no note for what is on
	 * screen, or when the page has no `LearnMore` panel. */
	let {
		label = 'Learn more',
		compact = false
	}: {
		label?: string;
		/** Show the mark alone, for a toolbar; the label stays as the button's name. */
		compact?: boolean;
	} = $props();

	const app = getAppState();
	const ctrl = getController();
	const layout = getPanelLayout();
	const learn = getLearnMore();

	const id = $derived(learn.noteFor(ctrl.activeSolvable?.formulation));
	const panel = $derived(layout.panels.find((candidate) => candidate.id === 'learn-more'));
	const shown = $derived(!!panel && layout.shown(panel));
</script>

{#if id && panel}
	<button
		type="button"
		class={['learn-more', { compact }]}
		title={compact ? label : undefined}
		data-tour="learn-more"
		aria-expanded={shown}
		onclick={() => {
			if (shown) layout.close(panel);
			else {
				if (app.zen) app.zen = false;
				layout.show(panel.id);
			}
		}}
	>
		<svg width="14" height="14" viewBox="0 0 16 16" aria-hidden="true">
			<path
				d="M12 3.5H4.5L9 8l-4.5 4.5H12"
				fill="none"
				stroke="currentColor"
				stroke-width="1.5"
				stroke-linecap="round"
				stroke-linejoin="round"
			/>
		</svg>
		<span class={{ 'sr-only': compact }}>{label}</span>
	</button>
{/if}

<style>
	.learn-more.compact {
		width: 32px;
		height: 32px;
		padding: 0;
		justify-content: center;
	}
	.learn-more {
		display: inline-flex;
		align-items: center;
		gap: var(--space-xs);
		padding: var(--space-2xs) var(--space-sm);
		border: 1px solid var(--border-default);
		border-radius: var(--radius-control);
		background: var(--surface-control);
		color: var(--text-primary);
		font: var(--fs-control) / var(--lh-snug) var(--font-display);
		cursor: pointer;
		transition:
			border-color var(--dur-fast) var(--ease-out),
			background-color var(--dur-fast) var(--ease-out);
	}
	.learn-more:hover {
		border-color: var(--border-strong);
	}
	.learn-more[aria-expanded='true'] {
		border-color: var(--accent);
		background: var(--accent-soft);
	}
	.learn-more:focus-visible {
		outline: 2px solid var(--focus-ring);
		outline-offset: 2px;
	}
	svg {
		color: var(--text-accent);
	}
</style>
