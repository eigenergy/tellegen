<script lang="ts">
	// A switch changes the connectivity of this illustration only. Nothing is
	// fetched or solved until the visitor opens, generates or selects a case.
	let closed = $state(true);
</script>

<button
	type="button"
	class={{ closed }}
	aria-label={(closed ? 'Open' : 'Close') + ' switch in the example diagram'}
	aria-describedby="path-count"
	onclick={() => (closed = !closed)}
>
	<svg viewBox="0 0 500 248" aria-hidden="true" fill="none" stroke="currentColor" stroke-width="2">
		<!-- Generator, parallel lines, step-down transformer and load. -->
		<circle cx="35" cy="129" r="22" />
		<path
			class="connected"
			d="M21 129Q28 108 35 129T49 129M57 129H106M362 129H389M434 129H467V157"
		/>
		<path class="connected" d="M106 157H146L199 210H269L322 157H362" />
		<g class="upper">
			<path d="M106 101H146L199 48H216M252 48H269L322 101H362" />
			<path class="blade" d="M216 48H252" />
			<circle cx="216" cy="48" r="5" />
			<circle cx="252" cy="48" r="5" />
		</g>
		<path d="M106 84V174M362 84V174" stroke-width="5" />
		<circle cx="403" cy="129" r="14" />
		<circle cx="420" cy="129" r="14" />
		<g fill="var(--accent)" stroke="none">
			<circle cx="106" cy="129" r="6" />
			<circle cx="362" cy="129" r="6" />
			<path d="M455 156H479L467 177Z" />
		</g>
		<g stroke="none" text-anchor="middle" font-size="14" fill="var(--text-secondary)">
			<text x="35" y="177">Source</text>
			<text x="467" y="200">Load</text>
		</g>
	</svg>
	<span>
		<span id="path-count">{closed ? 'Two paths' : 'One path'} connected</span> ·
		<strong>{closed ? 'Open' : 'Close'} switch</strong>
	</span>
</button>

<style>
	button {
		grid-row: 1;
		grid-column: 2;
		display: grid;
		place-items: center;
		gap: 6px;
		margin: 0;
		padding: 0;
		border: none;
		cursor: pointer;
		color: var(--ink);
		background: none;
		font: var(--fs-body) var(--font-sans);
	}
	svg {
		display: block;
		width: 100%;
		background: radial-gradient(circle, rgb(var(--ink-rgb) / 0.15) 0.85px, transparent 1px) center /
			18px 18px;
	}
	.connected,
	.upper {
		stroke: var(--accent);
		stroke-width: 3;
	}
	.upper circle {
		fill: var(--panel);
	}
	.blade {
		transform-origin: 216px 48px;
		transition: transform var(--dur-med) var(--ease-out);
	}
	button:not(.closed) .blade {
		transform: rotate(-32deg);
	}
	button:not(.closed) .upper {
		stroke: var(--ink-dim);
		stroke-width: 2;
	}
	span {
		color: var(--text-secondary);
	}
	strong {
		color: var(--text-accent);
		font-weight: 500;
	}
	button:is(:hover, :focus-visible) strong {
		text-decoration: underline;
		text-underline-offset: 3px;
	}
	@container (max-width:790px) {
		button {
			grid-column: 1;
			grid-row: 1;
			width: min(100%, 30dvh, 310px);
			justify-self: center;
		}
		text {
			display: none;
		}
	}
	@media (max-height: 670px) and (min-width: 961px) {
		svg {
			max-height: 30dvh;
		}
	}
	@media (max-height: 670px) and (max-width: 960px), (max-height: 460px) {
		button {
			display: none;
		}
	}
</style>
