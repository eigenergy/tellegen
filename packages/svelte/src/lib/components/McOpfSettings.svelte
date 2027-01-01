<script lang="ts">
	import type { DistributionOpf } from '../controller/mc-opf.svelte.js';
	let { study, disabled = false }: { study: DistributionOpf; disabled?: boolean } = $props();
	const nonlinear = $derived(study.calculation === 'mc_ac_opf');
</script>

<fieldset {disabled}>
	<legend>{nonlinear ? 'Nonlinear AC OPF' : 'Linear OPF'} (experimental)</legend>
	{#if nonlinear}
		<label>
			Starting point<select bind:value={study.start}>
				<option value="case">Case initial point</option>
				<option value="baseline">Baseline power flow</option>
				<option value="refine">AC-checked linear dispatch</option>
			</select>
		</label>
	{/if}
	{#if !nonlinear || study.start === 'refine'}
		<h3>Linear model</h3>
		<label>
			Allowed model changes<select bind:value={study.preparation}>
				<option value="reject">Strict</option>
				<option value="lower">Exact rewrites</option>
				<option value="approximate">Approximate devices</option>
				<option value="permissive">Permit omissions</option>
			</select>
		</label>
		<p>
			{#if study.preparation === 'reject'}Refuse unsupported equipment.
			{:else if study.preparation === 'lower'}Allow equivalent representations of switches, line
				charging and capacitors.
			{:else}Allow approximate loads and inverters, and freeze controls. {study.preparation ===
				'permissive'
					? 'Also omit data outside the formulation.'
					: ''}
			{/if}
		</p>
		<label>
			Linearize around<select bind:value={study.reference}>
				<option value="baseline">Power flow when available</option>
				<option value="explicit">Require baseline power flow</option>
				<option value="auto">Case initial point if present</option>
				<option value="source_propagated">No-load source voltages</option>
			</select>
		</label>
		<label class="check">
			<input type="checkbox" bind:checked={study.neutral} />Require neutral reduction records
		</label>
		<details>
			<summary>Clarabel tolerances</summary>
			<label>
				Feasibility and gap<input
					type="number"
					step="any"
					min="1e-12"
					max="1e-4"
					required
					bind:value={study.linearTolerance}
				/>
			</label>
			<label>
				Clarabel iterations<input
					type="number"
					min="1"
					required
					bind:value={study.linearIterations}
				/>
			</label>
		</details>
	{/if}
	{#if nonlinear}
		<h3>POUNCE</h3>
		<label>
			Maximum iterations<input type="number" min="1" required bind:value={study.iterations} />
		</label>
		<label>
			Time limit (s)<input
				type="number"
				min="0"
				step="any"
				placeholder="No limit"
				bind:value={study.seconds}
			/>
		</label>
		<label class="check">
			<input type="checkbox" bind:checked={study.duals} />Audit local marginal values
		</label>
		<label>
			Numerical coordinates<select bind:value={study.coordinates}>
				<option value="global">One base for the network</option>
				<option value="per_unit">Per unit by voltage zone</option>
				<option value="zonal_ampacity">Per unit by zone ampacity</option>
			</select>
		</label>
		<p>
			{#if study.coordinates === 'global'}The solver works in one voltage and power base for the
				whole network.
			{:else if study.coordinates === 'per_unit'}Each zone between isolating transformers uses its
				own voltage base, with one power base.
			{:else}Each zone uses its own voltage base, and a power base read from its conductor ratings.
			{/if}
			The model and its limits are the same in every choice. The number of iterations can differ, and
			a case with several local optima can end in a different one.
		</p>
		{#if study.coordinates === 'per_unit'}
			<label>
				Power base (VA)<input
					type="number"
					step="any"
					min="0"
					required
					bind:value={study.perUnitPower}
				/>
			</label>
		{:else if study.coordinates === 'zonal_ampacity'}
			<details>
				<summary>Zone bases</summary>
				<label>
					Fixed power base (VA)<input
						type="number"
						step="any"
						min="0"
						required
						bind:value={study.fixedPower}
					/>
				</label>
				<label>
					Low voltage up to (V, line to line)<input
						type="number"
						step="any"
						min="0"
						required
						bind:value={study.lowVoltage}
					/>
				</label>
				<label>
					Base without ratings (VA)<input
						type="number"
						step="any"
						min="0"
						required
						bind:value={study.fallbackPower}
					/>
				</label>
				<p>
					A zone keeps the fixed base when it has a source, when it is above the low voltage limit,
					or when no isolating transformer touches it. A zone without conductor or transformer
					ratings uses the last one.
				</p>
			</details>
		{/if}
		<details>
			<summary>Nonlinear tolerances</summary>
			<label>
				Convergence<input type="number" step="any" min="0" required bind:value={study.tolerance} />
			</label>
			<label>
				Acceptable<input type="number" step="any" min="0" required bind:value={study.acceptable} />
			</label>
			<label>
				Constraint violation<input
					type="number"
					step="any"
					min="0"
					required
					bind:value={study.constraint}
				/>
			</label>
			<label>
				Physical acceptance<input
					type="number"
					step="any"
					min="0"
					required
					bind:value={study.acceptance}
				/>
			</label>
		</details>
	{/if}
	<p>Run dispatch in the Network or Studies panel to apply these settings.</p>
	{#if study.inventory && study.problem}<p role="alert">{study.problem}</p>{/if}
</fieldset>

<style>
	fieldset {
		padding: 0;
		border: 0;
		min-width: 0;
		margin: 0;
		font-size: 13px;
	}
	legend,
	h3 {
		padding: 0;
		margin: 0 0 8px;
		font-size: 13px;
		font-weight: 600;
	}
	label {
		display: grid;
		grid-template-columns: minmax(6em, 1fr) minmax(0, 1.1fr);
		align-items: center;
		gap: 8px;
		margin: 8px 0;
	}
	label.check {
		display: flex;
	}
	input,
	select {
		background: transparent;
		color: var(--ink);
		font: inherit;
		border: 1px solid var(--border-strong);
		padding: 5px;
		min-width: 0;
		border-radius: var(--radius-control);
	}
	details {
		margin: 12px 0;
	}
	summary {
		cursor: pointer;
	}
	p {
		color: var(--text-secondary);
		font-size: 12px;
		line-height: 1.45;
	}
</style>
