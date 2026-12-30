<script lang="ts">
	import WaterToolAccess from './WaterToolAccess.svelte';
	/** The active water case (experimental): summary, placement, and the
	 * selected node or link. */
	import { getAppState, getController } from '../context.svelte.js';
	import { MISSING, quantity, type QuantityUnit } from '../format.js';
	import {
		durationLabel,
		elapsedLabel,
		looksProjected,
		waterHead,
		type WaterCase
	} from '../water.svelte.js';
	import {
		rememberedCrs,
		scheduleControlNote,
		scheduleOptions,
		sameOptions,
		scheduleError
	} from '../controller/water-actions.svelte.js';

	/** Codes offered in the coordinate system field; any code the engine
	 * converts may be typed. */
	const CRS_SUGGESTIONS: [string, string][] = [
		['EPSG:7855', 'GDA2020 / MGA zone 55'],
		['EPSG:7856', 'GDA2020 / MGA zone 56'],
		['EPSG:28355', 'GDA94 / MGA zone 55'],
		['EPSG:28356', 'GDA94 / MGA zone 56'],
		['EPSG:2193', 'NZGD2000 / NZTM2000'],
		['EPSG:32633', 'WGS 84 / UTM zone 33N'],
		['EPSG:25832', 'ETRS89 / UTM zone 32N'],
		['EPSG:26915', 'NAD83 / UTM zone 15N'],
		['EPSG:3006', 'SWEREF99 TM'],
		['EPSG:3857', 'WGS 84 / Pseudo-Mercator'],
		['EPSG:4326', 'WGS 84 longitude and latitude']
	];
	let crsInput = $state(rememberedCrs() ?? '');
	let crsError = $state<string | null>(null);
	// Counts in one pass per network, not per render: the panel re-renders at
	// every instant of a run.
	const summary = $derived.by(() => {
		const counts: Record<string, number> = {
			junction: 0,
			reservoir: 0,
			tank: 0,
			pipe: 0,
			pump: 0,
			valve: 0
		};
		let demand = 0;
		const net = app.activeWater?.network;
		for (const x of net?.nodes ?? []) {
			counts[x.kind] = (counts[x.kind] ?? 0) + 1;
			demand += Math.max(x.demand, 0);
		}
		for (const x of net?.links ?? []) counts[x.kind] = (counts[x.kind] ?? 0) + 1;
		return { ...counts, demand } as Record<
			'junction' | 'reservoir' | 'tank' | 'pipe' | 'pump' | 'valve' | 'demand',
			number
		>;
	});
	// Each case shows its own coordinate system, else the one last named.
	$effect(() => {
		const crs = app.activeWater?.network.crs?.code;
		void app.activeWater?.id;
		crsInput = crs ?? rememberedCrs() ?? '';
		crsError = null;
	});

	const app = getAppState();
	const ctrl = getController();

	/** The conversion running, and for which case: switching cases mid-way
	 * leaves the other case's panel alone. */
	let busy = $state<{ id: string; what: 'crs' | 'geo' } | null>(null);
	const crsBusy = $derived(busy?.what === 'crs' && busy.id === app.activeWater?.id);
	const geoBusy = $derived(busy?.what === 'geo' && busy.id === app.activeWater?.id);
	/** Run a conversion of `c`; its error shows only if `c` is still shown. */
	async function convert(c: WaterCase, what: 'crs' | 'geo', work: () => Promise<string | null>) {
		busy = { id: c.id, what };
		try {
			const error = await work();
			if (app.activeWater === c) crsError = error;
		} finally {
			if (busy?.id === c.id) busy = null;
		}
	}

	/** The bound and how far above it the cost is, relative to the cost. A
	 * bound at or below zero says nothing about a positive cost. */
	function boundLabel(cost: number, bound: number, prices: 'Unit' | 'Network'): string {
		const unit = prices === 'Unit' ? ' kWh' : '';
		const shown = bound.toLocaleString('en-US', { maximumFractionDigits: 3 }) + unit;
		if (bound > cost + 1e-7 * Math.max(1, Math.abs(cost)))
			return shown + ' (exceeds this schedule, check solver tolerances)';
		if (Math.abs(cost) < 1e-9) return shown;
		const gap = Math.max(0, (cost - bound) / Math.abs(cost));
		return (
			shown +
			' (gap of ' +
			(100 * gap).toLocaleString('en-US', { maximumFractionDigits: gap < 0.01 ? 2 : 1 }) +
			'% of the schedule ' +
			(prices === 'Unit' ? 'energy' : 'cost') +
			')'
		);
	}

	/** Keep the trace independent of the current step. Scrubbing only moves
	 * the cursor. Missing heads split the line and do not set its range. */
	function series(c: WaterCase, kind: 'node' | 'link', id: string, scale = 1, offset = 0) {
		const run = c.run;
		const i = kind === 'node' ? c.runIndex?.nodes.get(id) : c.runIndex?.links.get(id);
		if (!run || i === undefined || !run.steps.length) return null;
		let lo = Infinity;
		let hi = -Infinity;
		let gaps = false;
		const values = run.steps.map((s) => {
			const value = kind === 'node' ? waterHead(s, i) : s.flows[i];
			if (value == null || !Number.isFinite(value)) {
				gaps = true;
				return null;
			}
			const v = value * scale - offset;
			lo = Math.min(lo, v);
			hi = Math.max(hi, v);
			return v;
		});
		if (lo === Infinity) return null;
		const w = 240;
		const h = 44;
		const x = (t: number) => (run.duration ? 2 + ((w - 4) * t) / run.duration : w / 2);
		const y = (v: number) => (hi > lo ? h - 3 - ((h - 6) * (v - lo)) / (hi - lo) : h / 2);
		let d = '';
		values.forEach((v, k) => {
			if (v === null) return;
			const start = run.steps[k]!.time;
			// Hold until the next event, including the start of a gap. A
			// schedule's last period lasts through the end of the horizon.
			const end = run.steps[k + 1]?.time ?? (run.kind === 'schedule' ? run.duration : start);
			d += values[k - 1] == null ? `M${x(start)},${y(v)}` : `V${y(v)}`;
			d += `H${x(end)}`;
		});
		return { d, w, h, x, lo, hi, gaps };
	}

	const num = (v: number | null, unit: QuantityUnit, scale = 1) =>
		v === null ? MISSING : quantity(v * scale, unit);

	const solverNames = { Gga: 'GGA', Content: 'the content model', Nc: 'NC' } as const;
	/** Which methods solved a simulation's instants, e.g. "Solved by GGA". */
	function solverSummary(steps: { solver: keyof typeof solverNames }[]): string {
		const counts = new Map<keyof typeof solverNames, number>();
		for (const s of steps) counts.set(s.solver, (counts.get(s.solver) ?? 0) + 1);
		const parts = [...counts].map(([k, n]) =>
			counts.size === 1 ? solverNames[k] : `${solverNames[k]} (${n})`
		);
		return parts.length ? `Solved by ${parts.join(', ')}.` : '';
	}
</script>

{#snippet trace(
	g: NonNullable<ReturnType<typeof series>>,
	c: WaterCase,
	label: string,
	unit: QuantityUnit
)}
	{@const now = g.x(c.step?.time ?? 0)}
	<figure class="spark">
		<svg viewBox="0 0 {g.w} {g.h}" role="img" aria-label="{label} over the {c.shown}">
			<path d={g.d} />
			<line class="now" x1={now} x2={now} y1="0" y2={g.h} />
		</svg>
		<figcaption class="footnote">
			{label}
			{quantity(g.lo, unit)} – {quantity(g.hi, unit)}{#if g.gaps}. Gaps indicate undefined values{/if}
		</figcaption>
	</figure>
{/snippet}

{#if app.activeWater}
	{@const c = app.activeWater}
	{@const n = c.network}
	<h2>{c.label}</h2>
	<p class="footnote">Water network (experimental)</p>
	<details class="case-details">
		<summary>
			{n.nodes.length.toLocaleString('en-US')} nodes, {n.links.length.toLocaleString('en-US')}
			{n.links.length === 1 ? 'link' : 'links'}
		</summary>
		<dl>
			<div>
				<dt>Junctions / reservoirs / tanks</dt>
				<dd class="mono">
					{summary.junction} / {summary.reservoir} / {summary.tank}
				</dd>
			</div>
			<div>
				<dt>Pipes / pumps / valves</dt>
				<dd class="mono">{summary.pipe} / {summary.pump} / {summary.valve}</dd>
			</div>
			<div>
				<dt>Demand at the start</dt>
				<dd class="mono">
					{quantity(summary.demand * 1000, 'L/s')}
				</dd>
			</div>
			<div>
				<dt>Duration / hydraulic step</dt>
				<dd class="mono">{durationLabel(n.duration)} / {durationLabel(n.hydraulic_step)}</dd>
			</div>
			<div>
				<dt>Headloss / flow units</dt>
				<dd class="mono">{n.headloss} / {n.flow_units}</dd>
			</div>
			<div>
				<dt>Controls</dt>
				<dd class="mono">{n.controls}{n.rules ? ' (rules not applied)' : ''}</dd>
			</div>
			<div>
				<dt>File</dt>
				<dd class="mono">{c.fileName}</dd>
			</div>
		</dl>
	</details>
	<dl>
		<div>
			<dt>Coordinates</dt>
			<dd data-testid="water-coordinates">
				{#if n.crs}{n.crs.name} ({n.crs.code}){n.crs.source === 'file'
						? ', named in the file'
						: ''}{:else if c.coordsKind === 'geographic'}Longitude and latitude{:else if c.coordsKind === 'planar'}{n.map_units ===
					'meters'
						? 'Projected, metres'
						: n.map_units === 'feet'
							? 'Projected, feet'
							: 'Drawing'}{:else}Generated layout{/if}
			</dd>
		</div>
	</dl>
	{#if c.geo}
		<div class="geo-source" data-testid="water-geo">
			<p class="footnote">
				Positions from {c.geo.names.join(' + ')}{n.geo
					? `: ${n.geo.matched_nodes} nodes, ${n.geo.matched_links} links`
					: ''}{n.geo?.crs_adopted ? `, in ${n.geo.crs_adopted}` : ''}.
			</p>
			<button
				class="reset"
				disabled={geoBusy}
				onclick={() => convert(c, 'geo', () => ctrl.water.removeGeo(c))}
			>
				Remove
			</button>
		</div>
	{:else if c.coordsKind !== 'geographic'}
		<p class="footnote">
			Drop a GeoJSON or CSV file with node and link IDs to place the network from it.
		</p>
	{/if}
	{#if c.coordsKind === 'planar' || n.crs}
		<form
			class="crs"
			onsubmit={(e) => {
				e.preventDefault();
				const code = crsInput.trim() || null;
				void convert(c, 'crs', () => ctrl.water.setCrs(c, code));
			}}
		>
			<label for="water-crs">Coordinate system (EPSG)</label>
			<div class="crs-row">
				<input
					id="water-crs"
					list="water-crs-codes"
					placeholder="EPSG:7855"
					bind:value={crsInput}
					spellcheck="false"
					autocomplete="off"
				/>
				<button class="reset" type="submit" disabled={crsBusy || !crsInput.trim()}>
					{crsBusy ? 'Converting…' : 'Apply'}
				</button>
				{#if c.namedCrs}
					<button
						class="reset"
						type="button"
						disabled={crsBusy}
						onclick={() => convert(c, 'crs', () => ctrl.water.setCrs(c, null))}
					>
						Clear
					</button>
				{/if}
			</div>
			<datalist id="water-crs-codes">
				{#each CRS_SUGGESTIONS as [code, name] (code)}<option value={code}>{name}</option>{/each}
			</datalist>
			{#if crsError}
				<p role="alert">{crsError}</p>
			{:else if !n.crs && (looksProjected(n) || n.map_units !== 'none')}
				<p class="footnote">
					These look like projected coordinates (UTM or a national grid). Name their coordinate
					system to draw the network where it is.
				</p>
			{:else if !n.crs}
				<p class="footnote">
					If these are map coordinates, name their coordinate system to draw the network where it
					is.
				</p>
			{/if}
		</form>
	{/if}
	{#if n.unsupported}
		<p class="footnote" role="note">Cannot be simulated: {n.unsupported}</p>
	{/if}
	<div class="view-actions">
		<button
			class="reset"
			aria-pressed={c.diagram}
			data-testid="water-diagram-toggle"
			onclick={() => (c.diagram = !c.diagram)}
		>
			{c.diagram ? 'Show map' : 'Show diagram'}
		</button>
		{#if !c.diagram && app.placingWaterId !== c.id && c.coordsKind !== 'geographic'}
			<button class="reset" onclick={() => ctrl.water.move(c)}>Move on the map</button>
		{/if}
	</div>
	{#if app.placingWaterId === c.id && !c.diagram}
		<p class="dim">Click the map to place the network.</p>
	{/if}

	<div class="section">
		<label class="row">
			Time limit (s)
			<input
				type="number"
				step="any"
				min="0.000000001"
				max="2147483.647"
				placeholder="Unlimited"
				bind:value={c.timeLimit}
				disabled={c.running}
				aria-invalid={!!c.timeLimitError}
				aria-describedby="water-time-hint"
				data-testid="water-time-limit"
			/>
		</label>
		<p class="footnote" id="water-time-hint" role={!!c.timeLimitError ? 'alert' : undefined}>
			{c.timeLimitError ?? 'Applies to each simulation or schedule, including its lower bound.'}
		</p>
	</div>
	{#if c.simulation && c.schedule}
		<div class="segmented" role="group" aria-label="Shown on the map">
			<button aria-pressed={c.shown === 'simulation'} onclick={() => c.show('simulation')}>
				Simulation
			</button>
			<button aria-pressed={c.shown === 'schedule'} onclick={() => c.show('schedule')}>
				Schedule
			</button>
		</div>
	{/if}

	<div class="section run">
		<h3>Simulation</h3>
		{#if c.simulation?.method && c.simulation.method !== c.simulationMethod}
			<p role="status">Method changed. Simulate again to update the results.</p>
		{/if}
		{#if c.simulation?.status === 'running'}
			{@const sim = c.simulation}
			{@const reached = sim.steps.at(-1)?.time ?? 0}
			<!-- The line updates at every flush; the live region only at each
			     tenth of the horizon, so a screen reader is not flooded. -->
			<p class="dim">
				Simulated {durationLabel(reached)} of {durationLabel(sim.duration)}
				({sim.steps.length} instants){sim.detail ? `. ${sim.detail}` : ''}
			</p>
			<p class="sr-only" aria-live="polite">
				{#if reached > 0 && sim.duration > 10 * reached}
					Simulation in progress, less than 10% complete
				{:else}
					Simulating, {sim.duration > 0 ? Math.floor((10 * reached) / sim.duration) * 10 : 0}%
					complete
				{/if}
			</p>
			<button class="reset" onclick={() => ctrl.water.stop(c)}>Stop</button>
		{:else}
			{@const sim = c.simulation}
			{#if sim?.status === 'done'}
				<p class="dim">
					{sim.steps.length}
					{sim.steps.length === 1 ? 'instant' : 'instants'} over {durationLabel(sim.duration)}, {sim
						.events.length}
					control and tank {sim.events.length === 1 ? 'event' : 'events'}.
				</p>
				<p class="footnote" data-testid="water-sim-solvers">{solverSummary(sim.steps)}</p>
			{:else if sim?.status === 'stopped'}
				<p role="status">
					{sim.notes[0] ?? 'Stopped.'}
					{sim.steps.length} completed {sim.steps.length === 1 ? 'instant' : 'instants'}.
				</p>
			{:else if sim?.status === 'failed'}
				<p role="alert">The simulation failed: {sim.notes.join('; ')}</p>
			{/if}
			{#if sim?.status === 'done' && sim.notes.length}
				<ul class="notes">
					{#each sim.notes as note, i (i)}<li class="footnote">{note}</li>{/each}
				</ul>
			{/if}
			<label class="row">
				Method
				<select bind:value={c.simulationMethod} data-testid="water-sim-method">
					<option value="Gga">Global gradient (fastest)</option>
					<option value="Automatic">Global gradient, with fallbacks</option>
					<option value="Content">Content model (Clarabel)</option>
					<option value="Nc">NC (POUNCE)</option>
				</select>
			</label>
			<button
				class="reset"
				disabled={!!c.timeLimitError || !!n.unsupported || !ctrl.water.available || c.running}
				data-testid="water-simulate"
				onclick={() => ctrl.water.simulate(c)}
			>
				{sim
					? 'Simulate again'
					: n.duration
						? `Simulate ${durationLabel(n.duration)}`
						: 'Simulate steady state'}
			</button>
		{/if}
	</div>

	{#if n.pumps.length}
		{@const f = c.scheduleForm}
		{@const sch = c.schedule}
		{@const options = scheduleOptions(c)}
		{@const error = scheduleError(options)}
		<div class="section run">
			<h3>Pump schedule</h3>
			<p class="footnote">{scheduleControlNote}</p>
			{#if sch?.options && !sameOptions(options, sch.options)}
				<p role="status" data-testid="water-options-changed">
					Options changed. The last run used a {sch.options.minPressure} m pressure floor. Optimise again
					to apply the new settings.
				</p>
			{/if}
			{#if sch?.status === 'running'}
				<p class="dim">Optimising{sch.detail ? `: ${sch.detail}` : '…'}</p>
				<!-- Phases only: iterations would flood a screen reader. -->
				<p class="sr-only" aria-live="polite">
					Optimising{sch.detail && !sch.detail.startsWith('Iteration') ? `: ${sch.detail}` : ''}
				</p>
				<button class="reset" onclick={() => ctrl.water.stop(c)}>Stop</button>
			{:else}
				{#if sch?.status === 'done' && sch.schedule}
					{@const r = sch.schedule}
					<dl>
						<div>
							<dt>Energy</dt>
							<dd class="mono">
								{r.energy_kwh.toLocaleString('en-US', { maximumFractionDigits: 1 })} kWh
							</dd>
						</div>
						{#if r.prices === 'Network'}
							<div>
								<dt>Cost</dt>
								<dd class="mono">{r.cost.toLocaleString('en-US', { maximumFractionDigits: 2 })}</dd>
							</div>
						{/if}
						{#if r.bound !== null}
							<div>
								<dt>Lower bound</dt>
								<dd class="mono" data-testid="water-bound">
									{#if r.bound === 'running'}Computing… <button
											class="reset"
											onclick={() => ctrl.water.stop(c)}
										>
											Stop bound
										</button>{:else if typeof r.bound === 'number'}{boundLabel(
											r.cost,
											r.bound,
											r.prices
										)}{:else}Failed{/if}
								</dd>
							</div>
						{/if}
						{#each r.tanks as t (t.tank)}
							<div>
								<dt>Tank {t.tank} start → end</dt>
								<dd class="mono">
									{quantity(t.heads[0] ?? null, 'm')} → {quantity(t.heads.at(-1) ?? null, 'm')}
								</dd>
							</div>
						{/each}
					</dl>
					<p class="footnote">
						{r.formulation === 'Ncd' ? 'NCD' : 'NC'} local solve over {durationLabel(sch.duration)}, {sch
							.steps.length}
						{sch.steps.length === 1 ? 'period' : 'periods'}, {r.iterations} iterations{r.refits
							? `, ${r.refits} refits`
							: ''}.
					</p>
					{#if typeof r.bound === 'object' && r.bound}
						<p class="footnote">The bound failed: {r.bound.error}</p>
					{/if}
				{:else if sch?.status === 'stopped'}
					<p role="status">{sch.notes[0] ?? 'Stopped.'} No schedule was produced.</p>
				{:else if sch?.status === 'failed'}
					<p role="alert">The optimisation failed: {sch.notes.join('; ')}</p>
					{#if sch.notes.some((m) => m.includes('infeasible'))}
						<p class="footnote">
							The solver did not find a feasible schedule. Check pressure floors, speed ranges and
							terminal tank levels.
						</p>
					{/if}
				{/if}
				<details class="schedule-form" open={!sch && n.duration > 0}>
					<summary>Options</summary>
					<fieldset>
						<legend>Variable-speed pumps</legend>
						{#each f.speeds as p (p.pump)}
							<div class="pump-row">
								<label><input type="checkbox" bind:checked={p.on} /> {p.pump}</label>
								<input
									type="number"
									step="0.05"
									min="0"
									bind:value={p.min}
									disabled={!p.on}
									aria-label="Pump {p.pump} lowest speed"
								/>
								–
								<input
									type="number"
									step="0.05"
									min="0"
									bind:value={p.max}
									disabled={!p.on}
									aria-label="Pump {p.pump} highest speed"
								/>
							</div>
						{/each}
						<p class="footnote">
							Multipliers apply to the speed at each period start. A speed pattern replaces the
							stated speed before timed controls apply. Unselected pumps keep that period's speed.
						</p>
					</fieldset>
					<label class="row">
						Minimise
						<select bind:value={f.prices}>
							<option value="Unit">Energy (kWh)</option>
							<option value="Network">Cost ([ENERGY] prices per kWh)</option>
						</select>
					</label>
					<p class="footnote">
						Both objectives use the file's pump efficiencies (default 75%).
						{#if f.prices === 'Network'}Peak demand charges are unsupported.{/if}
					</p>
					<label class="row">
						Pressure floor (m)
						<input type="number" step="1" bind:value={f.minPressure} />
					</label>
					<p class="footnote">
						The floor applies where a junction draws water in a period. Pump suctions and other
						junctions without demand can fall below it.
					</p>
					<label class="row">
						<input type="checkbox" bind:checked={f.tanksRecover} /> Tanks end at or above their starting
						levels
					</label>
					<label class="row">
						Formulation
						<select bind:value={f.formulation}>
							<option value="nc">NC</option>
							<option value="ncd">NCD</option>
						</select>
					</label>
					<label class="row">
						<input type="checkbox" bind:checked={f.bound} /> Lower bound (convex relaxation)
					</label>
				</details>
				{#if error && n.duration > 0}<p role="alert" id="water-options-error">{error}</p>{/if}
				{#if n.duration === 0}
					<p class="footnote" id="water-schedule-duration">
						Pump scheduling requires a duration greater than zero.
					</p>
				{/if}
				<button
					class="reset"
					disabled={!!c.timeLimitError ||
						!!error ||
						n.duration === 0 ||
						!!n.unsupported ||
						!ctrl.water.available ||
						c.running}
					aria-describedby={n.duration === 0
						? 'water-schedule-duration'
						: error
							? 'water-options-error'
							: undefined}
					data-testid="water-schedule"
					onclick={() => ctrl.water.schedule(c, options)}
				>
					{sch
						? 'Optimise again'
						: n.duration
							? `Optimise ${durationLabel(n.duration)}`
							: 'Optimise'}
				</button>
			{/if}
		</div>
	{/if}

	{#if c.selectedNode}
		{@const s = c.selectedNode}
		{@const g = series(c, 'node', s.id, 1, s.elevation)}
		{@const label = s.kind === 'tank' ? 'Level' : 'Pressure'}
		<div class="section">
			<h3>{s.kind} {s.id}</h3>
			<dl>
				<div>
					<dt>Elevation</dt>
					<dd class="mono">{quantity(s.elevation, 'm')}</dd>
				</div>
				{#if s.kind === 'junction'}
					<div>
						<dt>Demand at the start</dt>
						<dd class="mono">{quantity(s.demand * 1000, 'L/s')}</dd>
					</div>
				{:else}
					<div>
						<dt>Head at the start</dt>
						<dd class="mono">{num(s.fixed_head, 'm')}</dd>
					</div>
				{/if}
				{#if c.step}
					{@const i = c.runIndex?.nodes.get(s.id)}
					{@const h = i === undefined ? null : waterHead(c.step, i)}
					<div>
						<dt>Head at {elapsedLabel(c.step.time)}</dt>
						<dd class="mono">{h === null ? 'Undefined' : quantity(h, 'm')}</dd>
					</div>
					<div>
						<dt>{label}</dt>
						<dd class="mono">{h === null ? 'Undefined' : quantity(h - s.elevation, 'm')}</dd>
					</div>
				{/if}
				{#if s.kind === 'tank'}
					{@const t = n.tanks.find((x) => x.id === s.id)}
					{#if t}
						<div>
							<dt>Head range</dt>
							<dd class="mono">{quantity(t.min_head, 'm')} – {quantity(t.max_head, 'm')}</dd>
						</div>
						<div>
							<dt>Cross section</dt>
							<dd class="mono">{t.area === null ? 'Volume curve' : quantity(t.area, 'm²')}</dd>
						</div>
					{/if}
				{/if}
			</dl>
			{#if g && c.step}{@render trace(g, c, label, 'm')}{/if}
		</div>
	{:else if c.selectedLink}
		{@const l = c.selectedLink}
		{@const g = series(c, 'link', l.id, 1000)}
		<div class="section">
			<h3>{l.kind} {l.id}</h3>
			<dl>
				<div>
					<dt>From / to</dt>
					<dd class="mono">{l.from} / {l.to}</dd>
				</div>
				<div>
					<dt>Status at the start</dt>
					<dd>{l.closed ? 'Closed' : 'Open'}{l.check_valve ? ', check valve' : ''}</dd>
				</div>
				{#if c.step}
					{@const i = c.runIndex?.links.get(l.id)}
					<div>
						<dt>Flow at {elapsedLabel(c.step.time)}</dt>
						<dd class="mono">
							{num(i === undefined ? null : (c.step.flows[i] ?? null), 'L/s', 1000)}
						</dd>
					</div>
				{/if}
				{#if l.kind === 'pipe'}
					<div>
						<dt>Length</dt>
						<dd class="mono">{num(l.length, 'm')}</dd>
					</div>
					<div>
						<dt>Diameter</dt>
						<dd class="mono">{num(l.diameter, 'mm', 1000)}</dd>
					</div>
					<div>
						<dt>Roughness</dt>
						<dd class="mono">{l.roughness ?? MISSING}</dd>
					</div>
					{#if l.minor_loss}
						<div>
							<dt>Minor loss</dt>
							<dd class="mono">{l.minor_loss}</dd>
						</div>
					{/if}
				{:else if l.kind === 'pump'}
					{#if c.step?.pump_power}
						{@const w = c.step.pump_power.find(([id]) => id === l.id)?.[1] ?? null}
						{@const sp = c.step.speeds?.find(([id]) => id === l.id)?.[1] ?? null}
						<div>
							<dt>Power at {elapsedLabel(c.step.time)}</dt>
							<dd class="mono">{num(w, 'kW', 1e-3)}</dd>
						</div>
						{#if sp !== null}
							<div>
								<dt>Scheduled speed</dt>
								<dd class="mono">{sp.toFixed(3)}</dd>
							</div>
						{/if}
					{/if}
					<div>
						<dt>{l.curve ? 'Head curve' : 'Power'}</dt>
						<dd class="mono">{l.curve ?? l.power ?? MISSING}</dd>
					</div>
					{#if l.speed !== null}
						<div>
							<dt>Speed</dt>
							<dd class="mono">{l.speed}</dd>
						</div>
					{/if}
				{:else}
					<div>
						<dt>Type</dt>
						<dd class="mono">{l.valve ?? MISSING}</dd>
					</div>
					<div>
						<dt>Diameter</dt>
						<dd class="mono">{num(l.diameter, 'mm', 1000)}</dd>
					</div>
					<div>
						<dt>Setting</dt>
						<dd class="mono">{l.setting ?? MISSING}</dd>
					</div>
				{/if}
			</dl>
			{#if g && c.step}{@render trace(g, c, 'Flow', 'L/s')}{/if}
		</div>
	{:else}
		<p class="dim">Select a node or link on the map or the diagram to inspect it.</p>
	{/if}
	{#key c}<WaterToolAccess current={c} />{/key}
{/if}

<style>
	h3 {
		text-transform: capitalize;
	}
	.run button {
		margin-top: 4px;
	}
	.crs {
		margin: 6px 0;
	}
	.geo-source {
		display: flex;
		gap: 6px;
		align-items: flex-start;
		justify-content: space-between;
	}
	.crs label {
		display: block;
		margin-bottom: 3px;
	}
	.crs-row {
		display: flex;
		gap: 6px;
	}
	.crs-row input {
		flex: 1;
		min-width: 0;
		font: inherit;
		font-family: var(--font-mono);
	}
	.view-actions {
		display: flex;
		gap: 6px;
		flex-wrap: wrap;
	}
	.segmented {
		display: flex;
		gap: 0;
		margin: 6px 0;
	}
	.segmented button {
		flex: 1;
		padding: 3px 8px;
		border: 1px solid var(--border-default);
		background: var(--surface-chip);
		color: var(--ink);
		font: inherit;
		cursor: pointer;
	}
	.segmented button + button {
		border-left: none;
	}
	.segmented button[aria-pressed='true'] {
		background: var(--accent-fill);
		border-color: var(--accent-fill);
		color: var(--on-accent);
	}
	.schedule-form {
		margin: 6px 0;
	}
	.schedule-form fieldset {
		margin: 4px 0;
		padding: 4px 6px;
		border: 1px solid var(--line);
		border-radius: var(--radius-sm);
	}
	.pump-row,
	.row {
		display: flex;
		align-items: center;
		gap: 6px;
		margin: 3px 0;
	}
	.pump-row label {
		flex: 1;
	}
	.pump-row input[type='number'] {
		width: 5em;
	}
	.row input[type='number'] {
		width: 5em;
		margin-left: auto;
	}
	.row select {
		margin-left: auto;
	}
	.notes {
		margin: 4px 0;
		padding-left: 16px;
	}
	.spark {
		margin: 6px 0 0;
	}
	.spark svg {
		display: block;
		width: 100%;
		height: 44px;
	}
	.spark path {
		fill: none;
		stroke: var(--accent-fill);
		stroke-linecap: round;
		stroke-width: 1.5;
		vector-effect: non-scaling-stroke;
	}
	.spark .now {
		stroke: var(--text-tertiary);
		stroke-dasharray: 2 2;
		vector-effect: non-scaling-stroke;
	}
</style>
