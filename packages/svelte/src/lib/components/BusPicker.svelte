<script lang="ts">
	import { tick } from 'svelte';
	import { getAppState, getController } from '../context.svelte.js';

	const app = getAppState();
	const ctrl = getController();

	/** Render in the parent's flow instead of as a card floating over the map. */
	/** `inline` sits in a panel's flow. `bar` is the toolbar form: a search box
	 * with its label read to assistive technology only. */
	let { inline = false, bar = false }: { inline?: boolean; bar?: boolean } = $props();

	// A case drawn without coordinates has no map buses: its network still names every bus.
	const buses = $derived(
		app.studyView?.network.buses ??
			app.active?.network?.buses ??
			(app.activeLocal?.view?.buses.length
				? app.activeLocal.view.buses
				: (app.activeLocal?.network?.buses ?? []))
	);

	let query = $state('');
	let open = $state(false);
	let highlighted = $state(0);
	let inputEl = $state.raw<HTMLInputElement | undefined>(undefined);

	const results = $derived.by(() => {
		const term = query.trim().toLowerCase();
		if (!open || !term) return [];
		const exact: (typeof buses)[number][] = [];
		const matches: (typeof buses)[number][] = [];
		// Preserve numeric lookup, in particular bus 2 before 20 on unsorted files.
		const byId = /^\d+$/.test(term);
		for (const bus of buses) {
			const label = byId ? String(bus.id) : bus.name?.trim().toLowerCase();
			if (!label) continue;
			if (label === term) {
				exact.push(bus);
				if (exact.length === 30) break;
			} else if (matches.length < 30 && (byId ? label.startsWith(term) : label.includes(term)))
				matches.push(bus);
		}
		return exact.concat(matches.slice(0, 30 - exact.length));
	});
	const activeIndex = $derived(Math.max(0, Math.min(highlighted, results.length - 1)));

	function commit(id: number) {
		const caseId = app.activeCaseId;
		const localId = app.activeLocalId;
		if (app.studyView) {
			app.selectedBranch = null;
			app.selectedBus = id;
			void app.requestFrame({ caseId: app.studyView.caseId, busId: id });
		} else if (caseId && app.active) ctrl.selectBus(caseId, id);
		else if (localId && app.activeLocal) ctrl.selectLocalBus(localId, id);
		query = '';
		open = false;
		highlighted = 0;
		// Drop the on-screen keyboard, which otherwise covers the readout the
		// selection just produced. A keyboard user keeps focus for the next lookup.
		if (typeof window !== 'undefined' && window.matchMedia('(pointer: coarse)').matches) {
			inputEl?.blur();
		}
	}

	function onKeydown(e: KeyboardEvent) {
		if (!open) return;
		if (e.key === 'Escape' && query) {
			e.preventDefault();
			e.stopPropagation();
			query = '';
			open = false;
			return;
		}
		if (!results.length) return;
		if (e.key === 'ArrowDown') {
			e.preventDefault();
			highlighted = (activeIndex + 1) % results.length;
		} else if (e.key === 'ArrowUp') {
			e.preventDefault();
			highlighted = (activeIndex - 1 + results.length) % results.length;
		} else if (e.key === 'Enter') {
			e.preventDefault();

			commit(results[activeIndex].id);
			return;
		} else return;
		void tick().then(() =>
			document
				.getElementById('bus-lookup-opt-' + results[activeIndex]?.id)
				?.scrollIntoView({ block: 'nearest' })
		);
	}

	function onWindowKeydown(e: KeyboardEvent) {
		if (e.defaultPrevented || e.metaKey || e.ctrlKey || e.altKey || e.key !== '/') return;
		const target = e.target;
		if (
			target instanceof HTMLElement &&
			(target.isContentEditable || target.closest('input, textarea, select'))
		) {
			return;
		}
		if (!inputEl || buses.length === 0) return;
		e.preventDefault();
		open = true;
		highlighted = 0;
		inputEl.focus();
		inputEl.select();
	}
</script>

<svelte:window onkeydown={onWindowKeydown} />
{#if buses.length > 0}
	<div
		class={['bus-lookup', { inline: inline || bar, bar }]}
		data-tour="bus-lookup"
		title="Press / to focus bus lookup"
		onfocusout={(e) => {
			if (!e.currentTarget.contains(e.relatedTarget as Node | null)) open = false;
		}}
	>
		<label class={['dim', { 'sr-only': bar }]} for="bus-lookup-input">Bus lookup</label>
		<input
			id="bus-lookup-input"
			class="mono"
			type="text"
			spellcheck="false"
			autocomplete="off"
			placeholder="Bus name or ID"
			role="combobox"
			aria-keyshortcuts="/"
			aria-expanded={open && results.length > 0}
			aria-controls="bus-lookup-listbox"
			aria-activedescendant={open && results.length > 0
				? `bus-lookup-opt-${results[activeIndex].id}`
				: undefined}
			bind:this={inputEl}
			bind:value={query}
			onfocus={() => (open = true)}
			oninput={() => {
				open = true;
				highlighted = 0;
			}}
			onkeydown={onKeydown}
		/>
		{#if open && results.length > 0}
			<ul class="glass" id="bus-lookup-listbox" role="listbox" aria-label="Matching buses">
				{#each results as bus, i (bus.id)}
					<li
						id="bus-lookup-opt-{bus.id}"
						role="option"
						aria-selected={i === activeIndex}
						class={{ active: i === activeIndex }}
						onmousedown={(e) => {
							e.preventDefault();
							commit(bus.id);
						}}
					>
						<span class="mono">Bus {bus.id}</span>
						{#if bus.name && bus.name !== 'Bus ' + bus.id}<span class="name">{bus.name}</span>{/if}
					</li>
				{/each}
			</ul>
		{:else if open && query.trim() !== ''}
			<p class="dim empty" role="status">No matching bus</p>
		{/if}
	</div>
{/if}

<style>
	.bus-lookup {
		position: absolute;
		right: 72px;
		bottom: 18px;
		z-index: var(--z-chrome);
		width: 246px;
		box-sizing: border-box;
		padding: 7px 10px;
		background: var(--panel);
		border: 1px solid var(--line);
		border-radius: var(--radius-sm, 3px);
		backdrop-filter: blur(6px);
		box-shadow: var(--elev-1);
		animation: rise var(--dur-med) var(--ease-out) both;
	}

	label {
		display: block;
		font-size: 12px;
		margin-bottom: 3px;
	}

	input {
		width: 100%;
		padding: 7px 10px;
		font: inherit;
		font-size: var(--fs-body);
		background: var(--raised);
		border: 1px solid var(--border-strong);
		border-radius: var(--radius-sm, 2px);
		color: var(--ink);
	}

	input:focus-visible {
		outline: 2px solid var(--accent);
		outline-offset: 1px;
	}

	/* Safari zooms the layout viewport when a focused input is under 16px. */
	@media (hover: none), (pointer: coarse) {
		input {
			min-height: 44px;
			font-size: 16px;
			padding: 7px 10px;
		}

		li {
			display: flex;
			align-items: center;
			min-height: 44px;
			font-size: 13px;
		}
	}

	.bus-lookup.inline {
		/* relative, not static: the results list is absolute against this block */
		position: relative;
		inset: auto;
		width: auto;
		margin-top: 12px;
		padding: 0;
		background: none;
		border: 0;
		border-radius: 0;
		backdrop-filter: none;
		box-shadow: none;
		animation: none;
	}

	.bus-lookup.bar {
		width: 170px;
		margin: 0;
	}
	.bar input {
		height: 32px;
		padding: 0 10px;
		border-radius: var(--radius-control);
	}
	.bar ul,
	.bar .empty {
		min-width: 240px;
		z-index: var(--z-menu);
	}

	ul {
		position: absolute;
		z-index: var(--z-overlay);
		top: calc(100% + 2px);
		left: 0;
		right: 0;
		max-height: 180px;
		overflow-y: auto;
		margin: 0;
		padding: 4px 0;
		list-style: none;
		background: var(--panel);
		border: 1px solid var(--line);
		border-radius: var(--radius-sm, 2px);
		box-shadow: var(--elev-1);
	}

	li {
		display: flex;
		align-items: baseline;
		gap: 10px;
		padding: 6px 10px;
		font-size: 12px;
		cursor: pointer;
	}

	.name {
		margin-left: auto;
		min-width: 0;
		overflow-wrap: anywhere;
		text-align: right;
	}
	li .mono {
		flex: none;
	}
	li.active {
		background: var(--accent-soft);
		color: var(--text-accent);
	}

	.empty {
		position: absolute;
		top: calc(100% + 2px);
		left: 0;
		right: 0;
		padding: 6px 8px;
		background: var(--panel);
		border: 1px solid var(--line);
		border-radius: var(--radius-sm, 2px);
		box-shadow: var(--elev-1);
		font-size: 13px;
		margin: 4px 0 0;
	}

	@media (max-width: 760px) {
		.bus-lookup {
			top: 106px;
			left: 10px;
			right: 10px;
			bottom: auto;
			width: auto;
			padding: 8px 10px 10px;
		}
	}

	@media (max-width: 420px) {
		.bus-lookup {
			top: 106px;
		}
	}

	@media (prefers-reduced-motion: reduce) {
		.bus-lookup {
			animation: none;
		}
	}
</style>
