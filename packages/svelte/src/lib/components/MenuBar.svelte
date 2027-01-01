<script lang="ts" module>
	/** One row of a menu: a rule between groups, or an action. */
	export type MenuEntry =
		| { separator: true }
		| {
				separator?: false;
				label: string;
				/** A stable name for the row, as its `data-id`, for tests and styles. */
				id?: string;
				/** The key or chord that also runs the row, shown at its right edge, and
				 * the same in `aria-keyshortcuts` form, such as `Meta+K`. */
				keys?: string;
				ariaKeys?: string;
				/** A `radio` or `checkbox` row shows a mark while `checked`. */
				kind?: 'radio' | 'checkbox';
				checked?: boolean;
				/** True, or the reason, when the row cannot run now. */
				disabled?: boolean | string;
				/** A longer description, shown when the pointer rests on the row. */
				hint?: string;
				run?: () => void;
				/** A page the row opens instead of running, in a new tab with `newTab`. */
				href?: string;
				newTab?: boolean;
				/** The rows of a submenu that opens beside this row. */
				items?: MenuEntry[];
		  };

	/** One menu of the bar. */
	export interface MenuSpec {
		id: string;
		label: string;
		items: MenuEntry[];
		/** A `data-tour` name for the menu's title, so a tour can point at it. */
		tour?: string;
	}
</script>

<script lang="ts">
	import { tick, untrack } from 'svelte';

	/** An application menu bar: a row of menu titles, each opening a list of
	 * actions below it. It follows the menu bar keyboard pattern: Left and
	 * Right move between menus, Down opens one, Up and Down move through its
	 * rows, Right opens a submenu, Escape closes, and a letter jumps to the
	 * next row that starts with it. */
	let {
		menus,
		label = 'Application',
		onopen
	}: {
		menus: MenuSpec[];
		label?: string;
		/** Called with a menu's id each time it opens. */
		onopen?: (id: string) => void;
	} = $props();

	let root = $state.raw<HTMLElement>();
	let open = $state<string | null>(null);
	let trail = $state<string[]>([]);
	let stop = $state<string | null>(null);
	const tabStop = $derived(menus.some((m) => m.id === stop) ? stop : menus[0]?.id);

	/** Index repeated labels within one list while preserving stable row ids. */
	function keyed(items: MenuEntry[]) {
		const seen = new Map<string, number>();
		return items.map((item, i) => {
			const name = item.separator ? 'rule ' + i : (item.id ?? item.label);
			const count = seen.get(name) ?? 0;
			seen.set(name, count + 1);
			return { item, key: JSON.stringify([name, count]) };
		});
	}

	const title = (i: number) => root?.querySelectorAll<HTMLElement>('.title')[i];
	const rowsOf = (list: Element) =>
		Array.from(
			list.querySelectorAll<HTMLElement>(':scope > [data-row], :scope > .sub > [data-row]')
		);

	let typed = '';
	let lastKey = 0;
	async function show(i: number, focus: 'first' | 'last' | 'title' = 'first') {
		if (!menus.length) return;
		const at = (i + menus.length) % menus.length;
		const id = menus[at].id;
		if (open !== id) onopen?.(id);
		open = stop = id;
		trail = [];
		typed = '';
		await tick();
		if (open !== id) return;
		const button = title(menus.findIndex((m) => m.id === id));
		const list = button?.nextElementSibling;
		const rows = list ? rowsOf(list) : [];
		if (focus === 'title' || !rows.length) button?.focus();
		else rows[focus === 'first' ? 0 : rows.length - 1].focus();
	}

	function close(returnFocus = false) {
		const index = menus.findIndex((m) => m.id === open);
		open = null;
		trail = [];
		if (returnFocus) title(Math.max(0, index))?.focus();
	}

	function activate(item: Extract<MenuEntry, { label: string }>) {
		if (item.disabled) return;
		close(true);
		item.run?.();
	}

	async function openSub(key: string, depth: number, row: HTMLElement) {
		trail = [...trail.slice(0, depth), key];
		typed = '';
		await tick();
		const list = row.nextElementSibling;
		if (list) rowsOf(list)[0]?.focus();
	}

	function hover(
		event: PointerEvent & { currentTarget: HTMLElement },
		depth: number,
		key?: string
	) {
		if (event.pointerType === 'touch') return;
		event.currentTarget.focus({ preventScroll: true });
		trail = key ? [...trail.slice(0, depth), key] : trail.slice(0, depth);
	}

	// A host can remove a focused command, or a solve can finish while
	// Cancel has focus. Keep Escape available and one title in the tab order.
	$effect(() => {
		void menus;
		if (untrack(() => open) === null) return;
		void tick().then(() => {
			if (open === null || !root) return;
			const current = menus.findIndex((m) => m.id === open);
			if (current < 0) close(true);
			else if (!root.contains(document.activeElement)) title(current)?.focus();
		});
	});

	function keys(event: KeyboardEvent) {
		if (event.altKey || event.ctrlKey || event.metaKey || event.isComposing) return;
		const target = event.target as HTMLElement;
		const at = Number(target.closest<HTMLElement>('.menu')?.dataset.menu);
		const handled = () => {
			event.preventDefault();
			event.stopPropagation();
		};
		if (event.key === 'Tab') {
			close();
			return;
		}
		if (target.classList.contains('title')) {
			const end = event.key === 'End';
			const left = event.key === 'ArrowLeft';
			if (left || event.key === 'ArrowRight' || end || event.key === 'Home') {
				handled();
				const next = end
					? menus.length - 1
					: event.key === 'Home'
						? 0
						: (at + (left ? -1 : 1) + menus.length) % menus.length;
				if (open === null) {
					stop = menus[next].id;
					title(next)?.focus();
				} else void show(next);
			} else if (event.key === 'ArrowDown' || event.key === 'Enter' || event.key === ' ') {
				handled();
				void show(at, 'first');
			} else if (event.key === 'ArrowUp') {
				handled();
				void show(at, 'last');
			} else if (event.key === 'Escape' && open !== null) {
				handled();
				close(true);
			}
			return;
		}
		const list = target.closest<HTMLElement>('.list');
		if (!list) return;
		const rows = rowsOf(list);
		const index = rows.indexOf(target);
		const depth = Number(list.dataset.depth);
		const move = (to: number) => {
			handled();
			trail = trail.slice(0, depth);
			rows[(to + rows.length) % rows.length]?.focus();
		};
		if (event.key.length !== 1) typed = '';
		if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
			move(index + (event.key === 'ArrowDown' ? 1 : -1));
		} else if (event.key === 'Home' || event.key === 'End') {
			move(event.key === 'Home' ? 0 : rows.length - 1);
		} else if (event.key === 'ArrowRight') {
			handled();
			if (target.getAttribute('aria-haspopup') === 'menu') target.click();
			else void show(at + 1);
		} else if (event.key === 'ArrowLeft' || event.key === 'Escape') {
			handled();
			if (depth) {
				trail = trail.slice(0, depth - 1);
				(list.previousElementSibling as HTMLElement)?.focus();
			} else if (event.key === 'Escape') close(true);
			else void show(at - 1);
		} else if (event.key.length === 1 && event.key !== ' ') {
			const letter = event.key.toLowerCase();
			const now = performance.now();
			if (now - lastKey > 700 || typed === letter) typed = '';
			lastKey = now;
			typed += letter;
			const from = typed.length > 1 ? index : index + 1;
			const next = [...rows.slice(from), ...rows.slice(0, from)].find((row) =>
				row.querySelector('.label')?.textContent?.trim().toLowerCase().startsWith(typed)
			);
			handled();
			if (next) move(rows.indexOf(next));
		} else if (event.key === ' ' && target.matches('a')) {
			handled();
			target.click();
		}
	}

	// A scrollable menu would clip an absolutely positioned submenu. Position
	// each list against the viewport and keep its trigger in view as it scrolls.
	function placeMenu(list: HTMLElement) {
		const trigger = list.previousElementSibling as HTMLElement;
		const parent = trigger.closest<HTMLElement>('.list');
		const viewport = window.visualViewport;
		const gap = 8;

		function place() {
			const left = (viewport?.offsetLeft ?? 0) + gap;
			const top = (viewport?.offsetTop ?? 0) + gap;
			const right = left + (viewport?.width ?? window.innerWidth) - 2 * gap;
			const bottom = top + (viewport?.height ?? window.innerHeight) - 2 * gap;
			const row = trigger.getBoundingClientRect();
			const bounds = parent?.getBoundingClientRect();
			if (bounds && (row.bottom <= bounds.top || row.top >= bounds.bottom)) {
				// The parent scrolled past its open row.
				if (list.contains(document.activeElement)) trigger.focus({ preventScroll: true });
				trail = trail.slice(0, Number(list.dataset.depth) - 1);
				return;
			}
			const below = row.bottom + 4;
			const above = row.top - 4;
			const flip = !bounds && above - top > bottom - below && list.scrollHeight > bottom - below;
			const room = bounds ? bottom - top : flip ? above - top : bottom - below;
			list.style.maxHeight = Math.max(0, room) + 'px';
			list.style.setProperty('--menu-room', Math.max(0, right - left) + 'px');
			const { width, height } = list.getBoundingClientRect();
			let x = row.left;
			let y = flip ? above - height : below;
			if (bounds) {
				x =
					bounds.right + width <= right || bounds.left - width < left
						? bounds.right
						: bounds.left - width;
				y = row.top - 5;
			}
			list.style.left = Math.max(left, Math.min(right - width, x)) + 'px';
			list.style.top = Math.max(top, Math.min(bottom - height, y)) + 'px';
		}

		place();
		const observer = new ResizeObserver(place);
		observer.observe(list);
		observer.observe(trigger);
		window.addEventListener('resize', place);
		window.addEventListener('scroll', place, true);
		viewport?.addEventListener('resize', place);
		viewport?.addEventListener('scroll', place);
		return {
			destroy() {
				observer.disconnect();
				window.removeEventListener('resize', place);
				window.removeEventListener('scroll', place, true);
				viewport?.removeEventListener('resize', place);
				viewport?.removeEventListener('scroll', place);
			}
		};
	}
</script>

<svelte:window
	onpointerdown={(event) => {
		if (open !== null && !root?.contains(event.target as Node)) close();
	}}
/>

{#snippet mark(item: Extract<MenuEntry, { label: string }>)}
	<span class="mark" aria-hidden="true">
		{#if item.checked}
			<svg width="12" height="12" viewBox="0 0 12 12">
				<path d="m2.5 6.5 2.5 2.5 4.5-6" fill="none" stroke="currentColor" stroke-width="1.6" />
			</svg>
		{/if}
	</span>
{/snippet}

{#snippet rows(items: MenuEntry[], depth: number)}
	{#each keyed(items) as { item, key } (key)}
		{#if item.separator}
			<div class="rule" role="separator"></div>
		{:else if item.items}
			<div class="sub">
				<button
					type="button"
					role="menuitem"
					aria-haspopup="menu"
					aria-expanded={trail[depth] === key}
					aria-disabled={item.disabled ? 'true' : undefined}
					title={typeof item.disabled === 'string' ? item.disabled : undefined}
					tabindex="-1"
					data-row
					data-id={item.id}
					onclick={(event) => {
						if (!item.disabled) void openSub(key, depth, event.currentTarget);
					}}
					onpointerenter={(event) => hover(event, depth, item.disabled ? undefined : key)}
				>
					{@render mark(item)}
					<span class="label">{item.label}</span>
					<svg class="more" width="12" height="12" viewBox="0 0 12 12" aria-hidden="true">
						<path d="m4.5 3 3 3-3 3" fill="none" stroke="currentColor" stroke-width="1.5" />
					</svg>
				</button>
				{#if trail[depth] === key}
					<div
						class={['list', 'glass', { nesting: trail.length > depth + 1 }]}
						role="menu"
						aria-label={item.label}
						data-depth={depth + 1}
						use:placeMenu
					>
						{@render rows(item.items, depth + 1)}
					</div>
				{/if}
			</div>
		{:else if item.href}
			<a
				role="menuitem"
				href={item.disabled ? undefined : item.href}
				aria-disabled={item.disabled ? 'true' : undefined}
				title={typeof item.disabled === 'string' ? item.disabled : item.hint}
				target={item.newTab ? '_blank' : undefined}
				rel={item.newTab ? 'noreferrer' : undefined}
				tabindex="-1"
				data-row
				data-id={item.id}
				onclick={(event) => {
					if (item.disabled) event.preventDefault();
					else close(true);
				}}
				onpointerenter={(event) => hover(event, depth)}
			>
				{@render mark(item)}
				<span class="label">{item.label}</span>
			</a>
		{:else}
			<button
				type="button"
				role={item.kind === 'radio'
					? 'menuitemradio'
					: item.kind === 'checkbox'
						? 'menuitemcheckbox'
						: 'menuitem'}
				aria-checked={item.kind ? !!item.checked : undefined}
				aria-keyshortcuts={item.ariaKeys}
				aria-disabled={item.disabled ? 'true' : undefined}
				title={typeof item.disabled === 'string' ? item.disabled : item.hint}
				tabindex="-1"
				data-row
				data-id={item.id}
				onclick={() => activate(item)}
				onpointerenter={(event) => hover(event, depth)}
			>
				{@render mark(item)}
				<span class="label">{item.label}</span>
				{#if item.keys}<kbd aria-hidden="true">{item.keys}</kbd>{/if}
			</button>
		{/if}
	{/each}
{/snippet}

<!-- svelte-ignore a11y_interactive_supports_focus -->
<div
	class="menubar"
	role="menubar"
	aria-label={label}
	bind:this={root}
	onkeydown={keys}
	onfocusout={(event) => {
		// Focus moved to another part of the page, as a shortcut's dialog takes it.
		const next = event.relatedTarget;
		if (open !== null && next instanceof Node && !root?.contains(next)) close();
	}}
>
	{#each menus as menu, i (menu.id)}
		<div class="menu" data-menu={i}>
			<button
				type="button"
				class="title"
				role="menuitem"
				disabled={!root}
				aria-haspopup="menu"
				aria-expanded={open === menu.id}
				tabindex={menu.id === tabStop ? 0 : -1}
				data-menu={i}
				data-tour={menu.tour}
				onclick={() => (open === menu.id ? close() : void show(i, 'title'))}
				onpointerenter={(event) => {
					// A touch enters a title as it taps it; the tap's click opens the menu.
					if (event.pointerType !== 'touch' && open !== null && open !== menu.id)
						void show(i, 'title');
				}}
			>
				{menu.label}
			</button>
			{#if open === menu.id}
				<div
					class={['list', 'glass', { nesting: trail.length > 0 }]}
					role="menu"
					aria-label={menu.label}
					data-depth={0}
					use:placeMenu
				>
					{@render rows(menu.items, 0)}
				</div>
			{/if}
		</div>
	{/each}
</div>

<style>
	.menubar {
		flex: none;
		display: flex;
		align-items: center;
		font-family: var(--font-sans);
	}
	.menu,
	.sub {
		position: relative;
	}

	button,
	a {
		font: inherit;
		color: inherit;
		cursor: default;
	}

	/* A title is plain text until the pointer or the keyboard is on it. */
	.title {
		height: 28px;
		padding: 0 9px;
		border: 0;
		border-radius: var(--radius-control);
		background: none;
		font-size: var(--fs-body);
	}
	.title:hover,
	.title[aria-expanded='true'] {
		background: var(--surface-hover);
	}
	.title:focus-visible,
	[data-row]:focus-visible {
		outline: 2px solid var(--accent);
		outline-offset: -2px;
	}

	.list {
		position: fixed;
		box-sizing: border-box;
		overflow: auto;
		overscroll-behavior: contain;
		z-index: var(--z-menu);
		min-width: min(216px, var(--menu-room));
		width: max-content;
		max-width: min(340px, var(--menu-room));
		padding: 4px;
		background: var(--raised);
		border: 1px solid var(--line);
		border-radius: var(--radius-panel);
		box-shadow: var(--elev-1);
	}

	[data-row] {
		display: flex;
		align-items: center;
		gap: 8px;
		box-sizing: border-box;
		width: 100%;
		min-height: 28px;
		padding: 4px 10px 4px 6px;
		border: 0;
		border-radius: var(--radius-control);
		background: none;
		font-size: var(--fs-body);
		text-align: left;
		text-decoration: none;
		white-space: nowrap;
	}
	/* The pointer moves focus, so pointer and keyboard share one highlight. */
	[data-row]:focus,
	[data-row][aria-expanded='true'] {
		background: var(--surface-hover);
	}
	[data-row][aria-disabled='true'] {
		color: var(--text-tertiary);
		background: none;
	}

	/* Every row keeps the same gutter, so labels line up whether or not a
	   row can be checked. */
	.mark {
		flex: none;
		display: grid;
		place-items: center;
		width: 14px;
		color: var(--accent);
	}
	/* A list with nothing to check has no gutter. */
	.list:not(:has(> [aria-checked], > .sub > [aria-checked])) > [data-row],
	.list:not(:has(> [aria-checked], > .sub > [aria-checked])) > .sub > [data-row] {
		padding-left: 10px;
	}
	.list:not(:has(> [aria-checked], > .sub > [aria-checked])) > [data-row] > .mark,
	.list:not(:has(> [aria-checked], > .sub > [aria-checked])) > .sub > [data-row] > .mark {
		display: none;
	}
	.label {
		flex: 1;
		min-width: 0;
		overflow: hidden;
		text-overflow: ellipsis;
	}
	kbd,
	.more {
		flex: none;
		margin-left: 16px;
		color: var(--text-secondary);
	}
	kbd {
		font: inherit;
		font-size: var(--fs-label);
	}

	.rule {
		margin: 4px 0;
		border-top: 1px solid var(--line);
	}

	@media (hover: none), (pointer: coarse) {
		.title {
			height: 40px;
		}
		[data-row] {
			min-height: 44px;
		}
	}
</style>
