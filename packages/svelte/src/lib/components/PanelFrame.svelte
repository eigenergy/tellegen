<script lang="ts">
	import { onMount, untrack, type Snippet } from 'svelte';
	import { getPanelLayout, type PanelSide } from '../panels.svelte.js';
	let {
		id,
		title,
		side,
		order = 0,
		width = 340,
		activeWidth,
		picking,
		open = $bindable(false),
		children,
		headerActions,
		onopen,
		tab,
		badge
	}: {
		id: string;
		title: string;
		side: PanelSide;
		order?: number;
		width?: number;
		/** Extra width requested only when this panel is frontmost in the left dock. */
		activeWidth?: number;
		/** Keep a visible picker in front when the matching equipment is selected. */
		picking?: 'bus' | 'branch' | 'both';
		open?: boolean;
		children: Snippet;
		headerActions?: Snippet;
		onopen?: () => void;
		/** List the panel in the tab strip; by default only left-docking panels are. */
		tab?: boolean;
		/** A count shown beside the tab's name. */
		badge?: number;
	} = $props();
	const layout = getPanelLayout();
	onMount(() =>
		layout.register({
			id,
			title,
			side,
			order,
			width,
			activeWidth,
			picking,
			open,
			children,
			headerActions,
			onopen,
			tab,
			badge,
			setOpen: (value) => {
				open = value;
			}
		})
	);
	$effect(() => {
		const values = { id, open, title, width, badge, activeWidth, picking };
		untrack(() =>
			layout.update(
				values.id,
				values.open,
				values.title,
				values.width,
				values.badge,
				values.activeWidth,
				values.picking
			)
		);
	});
</script>
