<script lang="ts">
	import type { WaterTip } from '../water-style.js';
	let { tooltip }: { tooltip: WaterTip & { x: number; y: number; translate: string } } = $props();
</script>

<div
	class="water-tooltip"
	role="tooltip"
	style:left="{tooltip.x}px"
	style:top="{tooltip.y}px"
	style:translate={tooltip.translate}
>
	<b>{tooltip.title}</b><br />{tooltip.lines.join('\n')}
</div>

<style>
	.water-tooltip {
		position: absolute;
		z-index: 1;
		pointer-events: none;
		width: max-content;
		max-width: min(260px, 45vw);
		white-space: pre-line;
		overflow-wrap: anywhere;
		padding: 8px 10px;
		background: var(--panel);
		color: var(--ink);
		border: 1px solid var(--line);
		box-shadow: var(--elev-tooltip);
		font-size: 12px;
		line-height: 1.5;
		border-radius: var(--radius-control);
	}
</style>
