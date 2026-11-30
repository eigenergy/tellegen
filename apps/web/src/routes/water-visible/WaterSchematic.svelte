<script lang="ts">
	import { signed } from './cartography';
	let {
		pressure,
		basePressure,
		selected,
		siteName,
		siteBus,
		sites,
		hour,
		pumpBuses,
		pumpKwh,
		basePumpKwh,
		onPump
	}: {
		pressure: Record<string, number>;
		basePressure: Record<string, number>;
		selected: string;
		siteName: string;
		siteBus: number;
		sites: ReadonlyArray<{ name: string; junction: string }>;
		hour: number;
		pumpBuses: Readonly<Record<string, number>>;
		pumpKwh: Record<string, number>;
		basePumpKwh: Record<string, number>;
		onPump: (bus: number) => void;
	} = $props();
	const junctions = [
		{ id: '1', x: 85, y: 67 },
		{ id: '2', x: 85, y: 159 },
		{ id: '3', x: 211, y: 159 },
		{ id: '4', x: 295, y: 159 },
		{ id: '5', x: 384, y: 159 },
		{ id: '6', x: 291, y: 67 },
		{ id: '7', x: 213, y: 67 }
	];
	const pipes = [
		'M85 67V159',
		'M85 159H211',
		'M211 159H295',
		'M85 67H147',
		'M147 67H213',
		'M213 67H291',
		'M291 67V105L229 133L211 159'
	];
	const pumps = [
		{ id: '2', x: 50, y: 67, path: 'M18 67H85' },
		{ id: '1', x: 50, y: 159, path: 'M18 159H85' },
		{ id: '5', x: 339, y: 159, path: 'M295 159H384' }
	];
	let quantity = $state<'change' | 'pressure'>('change');
	const changes = $derived(
		Object.fromEntries(
			junctions
				.filter((j) => Number.isFinite(pressure[j.id]))
				.map((j) => [j.id, pressure[j.id] - basePressure[j.id]])
		)
	);
	const magnitude = $derived(Math.max(0.1, ...Object.values(changes).map(Math.abs)));
	function nodeColor(id: string) {
		if (!Number.isFinite(pressure[id])) return '#e2e9e7';
		const change = changes[id] ?? 0;
		if (quantity === 'pressure') {
			const fraction = Math.max(0, Math.min(1, pressure[id] / 60));
			return (
				'hsl(' + Math.round(12 + fraction * 166) + ' 44% ' + Math.round(82 - fraction * 34) + '%)'
			);
		}
		const t = Math.min(1, Math.abs(change) / magnitude);
		return 'hsl(' + (change < 0 ? 19 : 175) + ' ' + (18 + 53 * t) + '% ' + (89 - 44 * t) + '%)';
	}
</script>

<section class="hydraulic" data-testid="water-schematic">
	<header>
		<div>
			<small>Water distribution</small>
			<h2>Municipal network</h2>
		</div>
		<label>
			<span class="sr">Water map layer</span><select bind:value={quantity}>
				<option value="change">Pressure change</option><option value="pressure">
					Pressure head
				</option>
			</select>
		</label>
	</header>
	<div class="connection">
		<b>{siteName}</b><span>Grid bus {siteBus} → water junction {selected}</span>
	</div>
	<svg
		viewBox="0 0 414 208"
		role="img"
		aria-label={'Municipal network pressure at hour ' + hour + '; selected junction ' + selected}
	>
		<defs>
			<pattern id="water-paper" width="12" height="12" patternUnits="userSpaceOnUse">
				<circle cx="6" cy="6" r=".7" fill="#c5d7ce" />
			</pattern>
		</defs>
		<rect width="414" height="208" fill="url(#water-paper)" />
		{#each pipes as d (d)}<path {d} class="pipe" />{/each}
		{#each pumps as p (p.id)}
			<path d={p.path} class="pipe" /><g transform={'translate(' + p.x + ' ' + p.y + ')'}>
				<title>Pump {p.id} · transmission bus {pumpBuses[p.id]}</title><circle
					r="7"
					fill="#167065"
				/><path d="M-2 -3L3 0L-2 3Z" fill="white" /><text y="20">P{p.id}</text>
			</g>
		{/each}
		{#each [{ id: '9', y: 67 }, { id: '8', y: 159 }] as r (r.id)}<g
				transform={'translate(18 ' + r.y + ')'}
			>
				<title>Reservoir {r.id}</title><path
					class="asset"
					d="M-8 -6V5H8V-6M-6 -2Q-3 -4 0 -2T6 -2"
				/><text y="19">R{r.id}</text>
			</g>{/each}
		<g transform="translate(147 67)">
			<title>Tank 10</title><path d="M0 0V-9M-10 -21H10V-12L5 -9H-5L-10 -12Z" class="asset" /><text
				y="-28"
			>
				Tank 10
			</text>
		</g>
		{#each junctions as j (j.id)}
			<g transform={'translate(' + j.x + ' ' + j.y + ')'}>
				<title>
					Junction {j.id} · minimum {pressure[j.id]?.toFixed(2) ?? '—'} m · change {Number.isFinite(
						changes[j.id]
					)
						? signed(changes[j.id])
						: '—'} m
				</title>
				{#if selected === j.id}<circle
						r="16"
						stroke="#124a44"
						stroke-width="1.7"
						fill="none"
						stroke-dasharray="3 2"
					/>{/if}
				{#if pressure[j.id] < 20}<path
						d="M0 -11L11 0L0 11L-11 0Z"
						class="low"
						fill={nodeColor(j.id)}
					/>{:else}<circle r="9" stroke="#486059" stroke-width="1" fill={nodeColor(j.id)} />{/if}
				<text class="id" y="3.6">{j.id}</text>
				<text class="reading" y={j.id === '3' || j.id === '6' ? 25 : -14}>
					{Number.isFinite(pressure[j.id])
						? quantity === 'pressure'
							? pressure[j.id].toFixed(1)
							: Math.abs(changes[j.id]) < 0.05
								? '0.0'
								: (changes[j.id] > 0 ? '+' : '') + changes[j.id].toFixed(1)
						: '—'}
				</text>
			</g>
		{/each}
		<text x="292" y="37" class="city">{sites.find((s) => s.junction === '6')?.name}</text><text
			x="211"
			y="198"
			class="city"
		>
			{sites.find((s) => s.junction === '3')?.name}
		</text>
	</svg>
	<div class="water-legend">
		<span>{quantity === 'change' ? '−' + magnitude.toFixed(1) : '0'}</span><i class={quantity}
		></i><span>
			{quantity === 'change' ? '+' : ''}{quantity === 'change' ? magnitude.toFixed(1) : '60'} m
		</span><b>◇ Below 20 m</b>
	</div>
	<div class="pump-list">
		<strong>Pump → grid bus</strong><span>Change in hourly kWh</span>
		{#each Object.entries(pumpBuses) as [pump, bus] (pump)}
			<button
				type="button"
				onclick={() => onPump(bus)}
				aria-label={'Inspect pump ' + pump + ' bus ' + bus}
			>
				P{pump} → {bus} <i>↗</i>
			</button><b>
				{Number.isFinite(pumpKwh[pump]) ? signed(pumpKwh[pump] - basePumpKwh[pump]) : '—'}
			</b>
		{/each}
	</div>
	<p>Hypothetical municipal connections · LANL/Zamzam schematic</p>
</section>

<style>
	.hydraulic {
		border: 1px solid #bdc7c5;
		border-radius: 7px;
		background: #fff;
		overflow: hidden;
		min-width: 0;
	}
	header {
		display: flex;
		justify-content: space-between;
		align-items: center;
		gap: 6px;
		padding: 11px 13px 7px;
	}
	header small {
		font-size: 10px;
		letter-spacing: 0.09em;
		text-transform: uppercase;
		color: #266a61;
		font-weight: 650;
	}
	h2 {
		font-size: 19px;
		margin: 0;
		color: #1c383a;
		font-weight: 580;
		letter-spacing: -0.035em;
	}
	select {
		font: inherit;
		font-size: 11px;
		border: 1px solid #bdcbc6;
		border-radius: 3px;
		color: #263e3e;
		background: #fff;
		padding: 4px;
		max-width: 135px;
	}
	.connection {
		display: flex;
		gap: 6px 9px;
		align-items: baseline;
		flex-wrap: wrap;
		padding: 0 13px 9px;
		font-size: 11px;
		color: #526869;
	}
	.connection b {
		color: #174e47;
		font-size: 13px;
	}
	svg {
		display: block;
		width: 100%;
		background: #f1f6ef;
		border-block: 1px solid #d9e4db;
		max-height: 240px;
	}
	.pipe {
		stroke: #87aaa1;
		stroke-width: 2.8;
		fill: none;
		stroke-linejoin: round;
		stroke-linecap: round;
	}
	.asset {
		stroke: #1c6a61;
		stroke-width: 2;
		fill: #eff5ee;
	}
	text {
		text-anchor: middle;
		font: 10px var(--font-sans);
		fill: #50665d;
	}
	.id,
	.city {
		font-weight: 650;
		fill: #162f2c;
	}
	.city {
		font-size: 11px;
	}
	.reading {
		font-weight: 550;
		fill: #314642;
	}
	.low {
		stroke: #8e331d;
		stroke-width: 2;
	}
	.water-legend {
		display: flex;
		align-items: center;
		gap: 4px;
		flex-wrap: wrap;
		padding: 7px 12px;
		font-size: 10px;
		color: #425956;
	}
	.water-legend i {
		width: 68px;
		height: 6px;
		border-radius: 2px;
		background: linear-gradient(90deg, #c25b26, #e4e7e2, #248b7e);
	}
	.water-legend i.pressure {
		background: linear-gradient(90deg, #e5c1b9, #b4bc75, #46968b);
	}
	.water-legend b {
		margin-left: auto;
		color: #873f24;
		font-weight: 500;
	}
	.pump-list {
		margin: 0 12px;
		display: grid;
		grid-template-columns: auto auto;
		align-items: center;
		color: #4c6461;
		border-top: 1px solid #d9e2dc;
		font-size: 11px;
	}
	.pump-list strong,
	.pump-list span {
		padding: 6px 0 2px;
		font-size: 10px;
	}
	.pump-list span,
	.pump-list b {
		text-align: right;
	}
	.pump-list button {
		width: fit-content;
		padding: 2px 0;
		background: none;
		border: 0;
		color: #22564e;
		cursor: pointer;
		font: inherit;
	}
	.pump-list i {
		font-style: normal;
		color: #67847b;
	}
	.pump-list b {
		font-weight: 500;
	}
	p {
		padding: 6px 12px;
		margin: 0;
		color: #5a7069;
		font-size: 10px;
	}
	.sr {
		position: absolute;
		width: 1px;
		height: 1px;
		clip-path: inset(50%);
		overflow: hidden;
	}
</style>
