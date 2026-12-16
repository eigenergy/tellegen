<script lang="ts">
	import { qrPath } from './qr.js';

	let { text, label }: { text: string; label: string } = $props();

	const code = $derived(qrPath(text));
</script>

<!-- Dark modules on a white plate in either theme, so a phone camera reads it from a
     projected screen. -->
<svg
	class="qr"
	viewBox="0 0 {code.size} {code.size}"
	role="img"
	aria-label={label}
	shape-rendering="crispEdges"
>
	<rect width={code.size} height={code.size} fill="#ffffff" />
	<path d={code.d} fill="#000000" />
</svg>

<style>
	.qr {
		display: block;
		width: 100%;
		height: auto;
		border-radius: 3%;
	}
</style>
