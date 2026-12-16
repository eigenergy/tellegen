<script lang="ts">
	import { onMount } from 'svelte';
	import { PANEL_COMPACT_QUERY } from '../panels.svelte.js';
	import { getAppState, getController } from '../context.svelte.js';

	// Keep file drop support, compact layout, and viewport height in sync with the browser.
	// Include this component in custom shells built on PanelHost.

	// Show the drop target when a fine pointer can hover, including on a touchscreen
	// laptop with a mouse. The header file picker works on every device.
	const FILE_DROP_QUERY = '(any-hover: hover) and (any-pointer: fine)';

	const app = getAppState();
	const ctrl = getController();

	onMount(() => {
		const query = window.matchMedia(FILE_DROP_QUERY);
		const syncFileDropUi = () => {
			ctrl.showFileDropUi = query.matches;
			if (!ctrl.showFileDropUi) app.dragOver = false;
		};
		syncFileDropUi();
		query.addEventListener('change', syncFileDropUi);

		const compact = window.matchMedia(PANEL_COMPACT_QUERY);
		const syncCompact = () => {
			app.compactLayout = compact.matches;
			if (!compact.matches) app.sheetInset = 0;
		};
		syncCompact();
		compact.addEventListener('change', syncCompact);

		// Shared viewport measurements keep panel and map framing dimensions aligned.
		const syncViewport = () => (app.viewportHeight = window.innerHeight);
		syncViewport();
		window.addEventListener('resize', syncViewport);
		window.addEventListener('orientationchange', syncViewport);

		return () => {
			query.removeEventListener('change', syncFileDropUi);
			compact.removeEventListener('change', syncCompact);
			window.removeEventListener('resize', syncViewport);
			window.removeEventListener('orientationchange', syncViewport);
		};
	});
</script>
