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
	/** The open menu, by its place in the bar. */
	let open = $state<number | null>(null);
	/** The row of the open menu whose submenu is open, by its key. */
	let sub = $state<string | null>(null);
	/** The title that holds the bar's one tab stop. */
	let stop = $state(0);

	/** Rows with a key that stays with the row when others come and go, so a
	 * menu that changes while it is open keeps its focus and its open submenu. */
	function keyed(items: MenuEntry[]) {
		const seen = new Map<string, number>();
		return items.map((item, i) => {
			const name = item.separator ? `rule ${i}` : (item.id ?? item.label);
			const count = seen.get(name) ?? 0;
			seen.set(name, count + 1);
			return { item, key: count ? `${name} ${count}` : name };
		});
	}

	const title = (i: number) => root?.querySelector<HTMLElement>(`.title[data-menu="${i}"]`);
	const rowsOf = (list: Element) =>
		[...list.children].flatMap((child) =>
			child.matches('[data-row]')
				? [child as HTMLElement]
				: child.matches('.sub')
					? [child.querySelector<HTMLElement>(':scope > [data-row]')!]
					: []
		);

	async function show(i: number, focus: 'first' | 'last' | 'title' = 'first') {
		const at = (i + menus.length) % menus.length;
		if (open !== at) onopen?.(menus[at].id);
		open = stop = at;
		sub = null;
		await tick();
		const list = root?.querySelector(`.menu[data-menu="${at}"] > .list`);
		const rows = list ? rowsOf(list) : [];
		if (focus === 'title' || !rows.length) title(at)?.focus();
		else rows[focus === 'first' ? 0 : rows.length - 1].focus();
	}
	function close(returnFocus = false) {
		const was = open;
		open = sub = null;
		if (returnFocus && was !== null) title(was)?.focus();
	}
	function activate(item: Extract<MenuEntry, { label: string }>) {
		if (item.disabled) return;
		close(true);
		item.run?.();
	}
	async function openSub(key: string, row: HTMLElement) {
		sub = key;
		await tick();
		const list = row.parentElement?.querySelector(':scope > .list');
		if (list) rowsOf(list)[0]?.focus();
	}

	// A row can leave while it has focus, as Cancel does when a solve ends. The
	// open menu then takes focus back, so Escape still closes it.
	$effect(() => {
		void menus;
		if (untrack(() => open) === null) return;
		void tick().then(() => {
			if (open !== null && root && !root.contains(document.activeElement)) title(open)?.focus();
		});
	});

	function keys(event: KeyboardEvent) {
		if (event.altKey || event.ctrlKey || event.metaKey) return;
		const target = event.target as HTMLElement;
		const at = Number(target.closest<HTMLElement>('.menu')?.dataset.menu ?? stop);
		const handled = () => {
			event.preventDefault();
			event.stopPropagation();
		};
		if (target.classList.contains('title')) {
			if (event.key === 'ArrowRight' || event.key === 'ArrowLeft') {
				handled();
				const next = at + (event.key === 'ArrowRight' ? 1 : -1);
				if (open === null) {
					stop = (next + menus.length) % menus.length;
					title(stop)?.focus();
				} else void show(next);
			} else if (event.key === 'Home' || event.key === 'End') {
				handled();
				stop = event.key === 'Home' ? 0 : menus.length - 1;
				title(stop)?.focus();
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
		const nested = list.classList.contains('nested');
		const parentRow = () => list.parentElement?.querySelector<HTMLElement>(':scope > [data-row]');
		if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
			handled();
			const step = event.key === 'ArrowDown' ? 1 : -1;
			rows[(index + step + rows.length) % rows.length]?.focus();
		} else if (event.key === 'Home' || event.key === 'End') {
			handled();
			rows[event.key === 'Home' ? 0 : rows.length - 1]?.focus();
		} else if (event.key === 'ArrowRight') {
			handled();
			if (target.getAttribute('aria-haspopup') === 'menu') target.click();
			else void show(at + 1);
		} else if (event.key === 'ArrowLeft') {
			handled();
			if (nested) {
				const row = parentRow();
				sub = null;
				row?.focus();
			} else void show(at - 1);
		} else if (event.key === 'Escape') {
			handled();
			if (nested) {
				const row = parentRow();
				sub = null;
				row?.focus();
			} else close(true);
		} else if (event.key === 'Tab') {
			close();
		} else if (event.key.length === 1 && event.key !== ' ') {
			// A letter moves to the next row that starts with it.
			const letter = event.key.toLowerCase();
			const from = index + 1;
			const next = [...rows.slice(from), ...rows.slice(0, from)].find((row) =>
				row.textContent?.trim().toLowerCase().startsWith(letter)
			);
			if (next) {
				handled();
				next.focus();
			}
		}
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

{#snippet rows(items: MenuEntry[], nested: boolean)}
	{#each keyed(items) as { item, key } (key)}
		{#if item.separator}
			<div class="rule" role="separator"></div>
		{:else if item.items}
			<div class="sub">
				<button
					type="button"
					role="menuitem"
					aria-haspopup="menu"
					aria-expanded={sub === key}
					aria-disabled={item.disabled ? 'true' : undefined}
					title={typeof item.disabled === 'string' ? item.disabled : undefined}
					tabindex="-1"
					data-row
					data-id={item.id}
					onclick={(event) => {
						if (!item.disabled) void openSub(key, event.currentTarget);
					}}
					onpointerenter={(event) => {
						event.currentTarget.focus({ preventScroll: true });
						if (!item.disabled) sub = key;
					}}
				>
					{@render mark(item)}
					<span class="label">{item.label}</span>
					<svg class="more" width="12" height="12" viewBox="0 0 12 12" aria-hidden="true">
						<path d="m4.5 3 3 3-3 3" fill="none" stroke="currentColor" stroke-width="1.5" />
					</svg>
				</button>
				{#if sub === key}
					<div class="list nested" role="menu" aria-label={item.label}>
						{@render rows(item.items, true)}
					</div>
				{/if}
			</div>
		{:else if item.href}
			<a
				role="menuitem"
				href={item.href}
				target={item.newTab ? '_blank' : undefined}
				rel={item.newTab ? 'noreferrer' : undefined}
				tabindex="-1"
				data-row
				data-id={item.id}
				onclick={() => close()}
				onpointerenter={(event) => {
					event.currentTarget.focus({ preventScroll: true });
					if (!nested) sub = null;
				}}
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
				onpointerenter={(event) => {
					event.currentTarget.focus({ preventScroll: true });
					if (!nested) sub = null;
				}}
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
				aria-expanded={open === i}
				tabindex={i === stop ? 0 : -1}
				data-menu={i}
				data-tour={menu.tour}
				onclick={() => (open === i ? close() : void show(i, 'title'))}
				onpointerenter={(event) => {
					// A touch enters a title as it taps it; the tap's click opens the menu.
					if (event.pointerType !== 'touch' && open !== null && open !== i) void show(i, 'title');
				}}
			>
				{menu.label}
			</button>
			{#if open === i}
				<div class="list" role="menu" aria-label={menu.label}>
					{@render rows(menu.items, false)}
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
		position: absolute;
		top: calc(100% + 4px);
		left: 0;
		z-index: var(--z-menu);
		min-width: 216px;
		width: max-content;
		max-width: min(340px, calc(100vw - 24px));
		padding: 4px;
		background: var(--surface-menu);
		border: 1px solid var(--line);
		border-radius: var(--radius-panel);
		box-shadow: var(--elev-menu);
	}
	.list.nested {
		top: -5px;
		left: calc(100% + 2px);
	}

	[data-row] {
		display: flex;
		align-items: center;
		gap: 8px;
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
		color: var(--text-accent);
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
			height: 36px;
		}
		[data-row] {
			min-height: 40px;
		}
	}
</style>
