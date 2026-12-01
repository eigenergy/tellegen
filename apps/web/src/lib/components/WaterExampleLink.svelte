<script lang="ts">
	/** `/?example=<id>` opens one of the bundled water networks (the layout's
	 * `waterExamples`) once the default cases have loaded, so a demo link
	 * lands on it. Without the water engine, or with Experimental features
	 * off, it says so instead. */
	import { getAppState, getController } from '@tellegen/svelte';

	const app = getAppState();
	const ctrl = getController();
	const id =
		typeof window === 'undefined'
			? null
			: new URL(window.location.href).searchParams.get('example');
	const example = id ? (ctrl.waterExamples.find((e) => e.id === id) ?? null) : null;
	let handled = false;

	$effect(() => {
		if (!example || handled || !ctrl.casesLoaded) return;
		handled = true;
		if (app.waterEnabled) void ctrl.water.openExample(example);
		else
			app.error = app.waterConfigured
				? `${example.label} is a water network: turn on Experimental features in Settings, then open it from the case menu.`
				: `${example.label} is a water network, and this build has no water engine.`;
	});
</script>
