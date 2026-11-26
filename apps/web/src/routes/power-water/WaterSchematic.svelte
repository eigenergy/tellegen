<script lang="ts">
	let {
		pressure,
		selected,
		hour
	}: { pressure: Record<string, number>; selected: string; hour: number } = $props();
	const junctions = [
		{ id: '1', x: 86, y: 69 },
		{ id: '2', x: 86, y: 168 },
		{ id: '3', x: 214, y: 168 },
		{ id: '4', x: 299, y: 168 },
		{ id: '5', x: 379, y: 168 },
		{ id: '6', x: 287, y: 69 },
		{ id: '7', x: 215, y: 69 }
	];
	const pipes = [
		'M86 69V168',
		'M86 168H214',
		'M214 168H299',
		'M86 69H152',
		'M152 69H215',
		'M215 69H287',
		'M287 69V110L230 142L214 168'
	];
	const pumps = [
		{ id: '2', x: 53, y: 69, path: 'M21 69H86' },
		{ id: '1', x: 53, y: 168, path: 'M21 168H86' },
		{ id: '5', x: 339, y: 168, path: 'M299 168H379' }
	];
	const below = (id: string) => pressure[id] < 20;
</script>

<figure>
	<svg
		viewBox="0 0 406 212"
		role="img"
		aria-label={'Municipal water network at hour ' +
			hour +
			'. Junction pressure below 20 meters is marked with a diamond.'}
	>
		{#each pipes as d (d)}<path {d} class="pipe" />{/each}
		{#each pumps as p (p.id)}
			<path d={p.path} class="pipe" />
			<g transform={'translate(' + p.x + ' ' + p.y + ')'}
				><title>Pump {p.id}</title>
				<circle r="7.5" fill="var(--water)" />
				<path d="M-2.5 -3.5L3.5 0L-2.5 3.5Z" fill="white" />
			</g>
		{/each}
		{#each [{ id: '9', y: 69 }, { id: '8', y: 168 }] as r (r.id)}
			<g transform={'translate(21 ' + r.y + ')'}
				><title>Reservoir {r.id}</title>
				<path d="M-9 -6V5H9V-6M-7 -2Q-4 -5 -1 -2T5 -2L8 -2" class="asset" />
			</g>
		{/each}
		<g transform="translate(152 69)"
			><title>Storage tank 10</title>
			<path d="M0 0V-10M-9 -23H9V-13L4 -10H-4L-9 -13Z" class="asset" />
			<text x="0" y="-31">Tank 10</text>
		</g>
		{#each junctions as j (j.id)}
			<g transform={'translate(' + j.x + ' ' + j.y + ')'}>
				<title>Junction {j.id} · {pressure[j.id]?.toFixed(1) ?? '—'} m minimum pressure</title>
				{#if selected === j.id}<circle r="16.5" class="halo" />{/if}
				{#if below(j.id)}
					<path d="M0 -11L11 0L0 11L-11 0Z" class="low" />
				{:else}
					<circle r="9" class="node" />
				{/if}
				<text class="id" y="3.7">{j.id}</text>
			</g>
		{/each}
		<text x="287" y="42" class="site">Round Rock</text>
		<text x="214" y="199" class="site">Austin</text>
		<text x="22" y="87" class="note">R9</text><text x="22" y="187" class="note">R8</text>
	</svg>
	<figcaption>
		<span><i class="normal"></i>At least 20 m</span>
		<span><i class="low-key"></i>Below 20 m</span>
		<span><i class="pump-key">▸</i>Pump</span>
	</figcaption>
</figure>

<style>
	figure {
		margin: 0;
	}
	svg {
		width: 100%;
		display: block;
		background: var(--diagram-bg);
		border: 1px solid var(--gridline);
		border-radius: 6px;
	}
	.pipe {
		stroke: var(--pipe);
		stroke-width: 3;
		fill: none;
		stroke-linejoin: round;
		stroke-linecap: round;
	}
	.asset {
		stroke: var(--water);
		stroke-width: 2.2;
		fill: var(--diagram-bg);
		stroke-linejoin: round;
	}
	text {
		text-anchor: middle;
		font: 11px var(--font-sans);
		fill: var(--muted);
	}
	.id {
		font-size: 10px;
		font-weight: 600;
		fill: var(--fore);
	}
	.site {
		font-size: 12px;
		font-weight: 600;
		fill: var(--fore);
	}
	.note {
		font-size: 10px;
	}
	.node,
	.normal {
		fill: var(--water-fill);
		stroke: var(--water);
		stroke-width: 1.6;
	}
	.low {
		fill: var(--warn-fill);
		stroke: var(--warn);
		stroke-width: 1.6;
	}
	.halo {
		fill: none;
		stroke: var(--fore);
		stroke-width: 1.5;
		stroke-dasharray: 3 2;
	}
	figcaption {
		display: flex;
		flex-wrap: wrap;
		gap: 4px 15px;
		font-size: 12px;
		color: var(--muted);
		margin: 9px 0 15px;
	}
	figcaption span {
		display: inline-flex;
		align-items: center;
		gap: 5px;
	}
	figcaption i {
		font-style: normal;
		width: 10px;
		height: 10px;
		display: inline-flex;
		align-items: center;
		justify-content: center;
	}
	.normal {
		background: var(--water-fill);
		border: 1.5px solid var(--water);
		border-radius: 50%;
	}
	.low-key {
		background: var(--warn-fill);
		border: 1.5px solid var(--warn);
		transform: rotate(45deg);
	}
	.pump-key {
		background: var(--water);
		border-radius: 50%;
		color: white;
		font-size: 9px;
	}
</style>
