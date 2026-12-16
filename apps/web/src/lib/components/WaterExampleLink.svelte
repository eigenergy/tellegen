<script lang="ts">
	import { onMount, tick } from 'svelte';
	import { getAppState, getController } from '@tellegen/svelte';

	const app = getAppState();
	const ctrl = getController();

	onMount(() => {
		const params = new URL(location.href).searchParams;
		if (params.has('study') || params.has('case') || params.has('examples')) return;
		const example = ctrl.waterExamples.find((item) => item.id === params.get('example'));
		if (!example) return;
		// Let the provider restore the experimental preference first.
		let active = true;
		void tick().then(() => {
			if (!active) return;
			if (app.waterEnabled) void ctrl.water.openExample(example);
			else
				app.log.notify({
					stage: 'Open',
					severity: 'note',
					message: app.waterConfigured
						? `To open ${example.label}, enable Experimental features in Settings and choose ${example.label} in the case menu.`
						: `This build needs the water engine to open ${example.label}.`
				});
		});
		return () => {
			active = false;
		};
	});
</script>
