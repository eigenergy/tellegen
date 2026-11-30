<script lang="ts">
	import type { PowerWaterResult } from '@tellegen/engine/power-water';
	import { cubic, amount } from './format';
	let {
		result,
		sourceLabel,
		siteName,
		optionLabel
	}: {
		result: PowerWaterResult;
		sourceLabel: string;
		siteName: string;
		optionLabel: string;
	} = $props();
	const flow = $derived.by(() => {
		const sum = (fn: (h: PowerWaterResult['hours'][number]) => number) =>
			result.hours.reduce((n, h) => n + fn(h), 0);
		return {
			reservoir: sum((h) => h.scenario.reservoirSupplyM3),
			tank: sum((h) => h.scenario.storageChangeM3),
			customers: sum((h) => h.scenario.municipalDeliveredM3),
			municipal: sum((h) => h.scenario.deliveredCoolingM3),
			dedicated: sum((h) => h.dedicatedM3),
			unmet: sum((h) => Math.max(0, h.scenario.requestedCoolingM3 - h.scenario.deliveredCoolingM3))
		};
	});
	const received = $derived(flow.municipal + flow.dedicated);
	const tankFills = $derived(flow.tank > 0);
	const label = $derived(
		'Water flow over 24 hours. Municipal production ' +
			cubic(flow.reservoir) +
			' cubic metres, tank ' +
			(tankFills ? 'refill ' : 'release ') +
			cubic(Math.abs(flow.tank)) +
			', existing customers receive ' +
			cubic(flow.customers) +
			', municipal cooling ' +
			cubic(flow.municipal) +
			', dedicated cooling ' +
			cubic(flow.dedicated) +
			', unmet cooling ' +
			cubic(flow.unmet) +
			'.'
	);
</script>

<section class="water-flow" data-testid="water-flow" aria-labelledby="flow-heading">
	<header>
		<div>
			<span class="eyebrow">24-hour water balance</span>
			<h2 id="flow-heading">Where the water goes</h2>
		</div>
		<span class="units">m³ per day</span>
	</header>
	<svg viewBox="0 0 730 220" role="img" aria-label={label}>
		<defs>
			<marker
				id="flow-arrow"
				markerWidth="7"
				markerHeight="7"
				refX="5"
				refY="3"
				orient="auto"
				markerUnits="userSpaceOnUse"
			>
				<path d="M0 0L6 3L0 6" fill="none" stroke="#0d766e" stroke-width="1.4" />
			</marker>
			<marker
				id="supply-arrow"
				markerWidth="7"
				markerHeight="7"
				refX="5"
				refY="3"
				orient="auto"
				markerUnits="userSpaceOnUse"
			>
				<path d="M0 0L6 3L0 6" fill="none" stroke="#455d9e" stroke-width="1.4" />
			</marker>
			<pattern id="flow-dots" width="14" height="14" patternUnits="userSpaceOnUse">
				<circle cx="7" cy="7" r=".8" fill="#cadaD0" />
			</pattern>
		</defs>
		<rect x="154" y="0" width="427" height="205" rx="14" fill="url(#flow-dots)" />
		<g class="pipes" marker-end="url(#flow-arrow)">
			<path d="M141 58H208Q227 58 227 78V86Q227 99 246 99H280" />
			{#if tankFills}<path d="M280 115H249Q229 115 229 132V145Q229 163 209 163H143" />{:else}<path
					d="M141 163H209Q229 163 229 145V132Q229 115 249 115H280"
				/>{/if}
			<path d="M431 98H458Q475 98 475 80V70Q475 57 494 57H559" />
			<path
				class={{ inactive: flow.municipal < 0.001 }}
				d="M431 115H453Q475 115 475 136V145Q475 160 495 160H559"
			/>
		</g>
		<path
			class={['dedicated', { inactive: flow.dedicated < 0.001 }]}
			d="M419 200H505Q525 200 525 184V177Q525 171 533 171H559"
			marker-end="url(#supply-arrow)"
		/>
		<g class="source">
			<text x="8" y="34">Municipal supply</text><text class="volume" x="8" y="64">
				{cubic(flow.reservoir)}
			</text>
			<text x="8" y="139">Tank {tankFills ? 'refill' : 'release'}</text><text
				class="volume"
				x="8"
				y="169"
			>
				{cubic(Math.abs(flow.tank))}
			</text>
		</g>
		<rect x="286" y="77" width="140" height="63" rx="10" fill="#d4ece3" stroke="#8bbcb1" />
		<g class="hub">
			<path d="M345 99q5-5 10 0t10 0m-20 5q5-5 10 0t10 0" /><text
				x="356"
				y="125"
				text-anchor="middle"
			>
				Municipal network
			</text>
		</g>
		<text class="supply-text" x="407" y="188" text-anchor="end">{sourceLabel}</text><text
			class="supply-value"
			x="407"
			y="209"
			text-anchor="end"
		>
			{cubic(flow.dedicated)} m³
		</text>
		<g class="sink">
			<text x="575" y="34">Existing customers</text><text class="volume" x="575" y="64">
				{cubic(flow.customers)}
			</text>
			<text x="575" y="139">Data center</text><text class="volume" x="575" y="169">
				{cubic(received)}
			</text><text class="minor" x="575" y="189">{cubic(flow.municipal)} municipal</text>
		</g>
	</svg>
	<div class="mobile-flow" aria-label="Water flow over 24 hours">
		<div><span>Municipal supply</span><b>{cubic(flow.reservoir)} m³</b></div>
		<div>
			<span>Tank {tankFills ? 'refill' : 'release'}</span><b>{cubic(Math.abs(flow.tank))} m³</b>
		</div>
		<div class="delivered"><span>→ Existing customers</span><b>{cubic(flow.customers)} m³</b></div>
		<div class="delivered"><span>→ Municipal cooling</span><b>{cubic(flow.municipal)} m³</b></div>
		<div class="supplement">
			<span>{sourceLabel} → cooling</span><b>{cubic(flow.dedicated)} m³</b>
		</div>
	</div>
	<footer>
		<span class="dot"></span><span>
			<b>{siteName}</b> receives <b>{cubic(received)} m³</b> for {optionLabel.toLowerCase()}.{#if flow.unmet > 0.05}
				<strong>{amount(flow.unmet, 1)} m³ of cooling water goes unmet.</strong>{/if}
		</span>
	</footer>
</section>

<style>
	.water-flow {
		min-width: 0;
		background: #fff;
		border: 1px solid var(--edge);
		border-radius: 13px;
		display: flex;
		flex-direction: column;
		overflow: hidden;
	}
	header {
		display: flex;
		align-items: start;
		justify-content: space-between;
		padding: 18px 22px 3px;
		gap: 8px;
	}
	.eyebrow {
		font-size: 11px;
		font-weight: 650;
		text-transform: uppercase;
		letter-spacing: 0.12em;
		color: #27675e;
	}
	h2 {
		font-size: clamp(22px, 2vw, 29px);
		font-weight: 550;
		letter-spacing: -0.045em;
		line-height: 1.15;
		margin: 3px 0 0;
		color: #163a37;
	}
	.units {
		font-size: 12px;
		color: #536962;
		padding: 4px 8px;
		background: #eef3ee;
		border-radius: 6px;
		white-space: nowrap;
	}
	svg {
		width: 100%;
		flex: 1;
		min-height: 150px;
		padding: 4px 14px;
		box-sizing: border-box;
		display: block;
	}
	svg text {
		font: 550 16px var(--font-sans);
		fill: #274a44;
	}
	.volume {
		font-size: 26px;
		font-weight: 620;
		letter-spacing: -0.04em;
	}
	.minor {
		font-size: 13px;
		font-weight: 450;
		fill: #52665d;
	}
	.pipes {
		fill: none;
		stroke: #0d766e;
		stroke-width: 3;
		stroke-linecap: round;
		stroke-linejoin: round;
	}
	.dedicated {
		fill: none;
		stroke: #455d9e;
		stroke-width: 2.8;
	}
	.inactive {
		opacity: 0.42;
		stroke-dasharray: 4 5;
		stroke-width: 1.5;
	}
	.hub path {
		fill: none;
		stroke: #18645d;
		stroke-width: 2;
	}
	.hub text {
		font-size: 14px;
		font-weight: 650;
		fill: #194b44;
	}
	.supply-text {
		fill: #435884;
		font-size: 15px;
	}
	.supply-value {
		fill: #435884;
		font-size: 17px;
		font-weight: 620;
	}
	footer {
		display: flex;
		align-items: flex-start;
		gap: 8px;
		font-size: 13px;
		color: #465d55;
		background: #f0f6f1;
		border-top: 1px solid #dae9df;
		padding: 9px 20px;
	}
	.dot {
		flex: none;
		margin-top: 6px;
		width: 7px;
		height: 7px;
		background: #0b786d;
		border-radius: 100%;
	}
	footer b {
		color: #154d44;
	}
	footer strong {
		color: #873b20;
	}
	.mobile-flow {
		display: none;
	}
	@media (max-width: 620px) {
		svg {
			display: none;
		}
		.mobile-flow {
			margin: 12px 16px;
			display: grid;
			gap: 4px;
		}
		.mobile-flow > div {
			display: flex;
			justify-content: space-between;
			gap: 7px;
			font-size: 14px;
			padding: 3px 5px;
			border-bottom: 1px solid #e2ebe5;
		}
		.mobile-flow b {
			white-space: nowrap;
		}
		.delivered {
			color: #166458;
		}
		.supplement {
			color: #465c94;
		}
		header {
			padding: 14px 16px 0;
		}
		footer {
			padding: 9px 14px;
		}
	}
</style>
