<script lang="ts">
	import { Tween, prefersReducedMotion } from 'svelte/motion';
	import { cubicOut } from 'svelte/easing';

	/** A number that moves briefly to each new value, or jumps there when motion is reduced. */
	let { value, format }: { value: number; format: (n: number) => string } = $props();

	const tween = Tween.of(() => value, {
		duration: () => (prefersReducedMotion.current ? 0 : 450),
		easing: cubicOut
	});
</script>

{format(tween.current)}
