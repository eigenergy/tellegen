<script lang="ts">
	import type { Snippet } from 'svelte';

	// Stands in for one part of a panel in a render test: a marker with the part's name and
	// the props it was given turned off, then any lead or children the panel handed it.
	let {
		part,
		lead,
		children,
		...props
	}: { part: string; lead?: Snippet; children?: Snippet; [prop: string]: unknown } = $props();
	const off = $derived(
		Object.keys(props)
			.filter((key) => props[key] === false)
			.join(' ')
	);
</script>

<i data-part={part} data-off={off || undefined}></i>{@render lead?.()}{@render children?.()}
