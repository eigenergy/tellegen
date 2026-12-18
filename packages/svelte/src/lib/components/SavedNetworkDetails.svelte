<script lang="ts">
	import { getAppState, getController } from '../context.svelte.js';
	import { resultStats } from '../diagram/verdict.js';
	import { flowSummary } from '../diagram/transmission-results.js';
	import {
		displayFmt,
		priceText,
		fmt,
		formulationLabel,
		objectiveKind,
		signed
	} from '../format.js';
	import LearnMoreButton from './learn/LearnMoreButton.svelte';
	import BusPicker from './BusPicker.svelte';
	import { getPanelLayout } from '../panels.svelte.js';
	import DisplayControls from './DisplayControls.svelte';
	import LineReading from './LineReading.svelte';
	import ModelDetails from './ModelDetails.svelte';
	import SolveCard from './SolveCard.svelte';
	import StatBoxes from './StatBoxes.svelte';

	let { flowDirections = false }: { flowDirections?: boolean } = $props();
	const app = getAppState();
	const ctrl = getController();
	const layout = getPanelLayout();
	const saved = $derived(app.studyView);
	const bus = $derived(saved?.network.buses.find((value) => value.id === app.selectedBus));
	const branch = $derived(saved?.network.branches.find((value) => value.id === app.selectedBranch));
	const lmp = $derived(saved?.solution?.lmp?.find((value) => value.bus === bus?.id)?.value);
	const voltage = $derived(saved?.solution?.vm?.find((value) => value.bus === bus?.id)?.value);
	const squaredVoltage = $derived(
		saved?.solution?.w?.find((value) => value.bus === bus?.id)?.value
	);
	const angle = $derived(saved?.solution?.va?.find((value) => value.bus === bus?.id)?.value);
	const baseDemand = $derived(bus ? saved?.baseDemandMw?.[String(bus.id)] : undefined);

	const name = $derived(ctrl.savedNetworkName);

	/** The same boxes as the live result: an OPF's operational cost and lines at limit, a power
	 * flow's losses, heaviest line and voltage range. */
	const stats = $derived.by(() => {
		const solution = saved?.solution;
		const result = ctrl.displayCase?.solution;
		if (!saved || !solution || !result) return [];
		const rule = flowSummary(
			saved.formulation,
			{
				...result,
				branch_constraints: solution.branch_constraints,
				diagnostics: solution.diagnostics
			},
			saved.network.topology?.branches ?? saved.network.branches
		);
		return resultStats({
			formulation: saved.formulation,
			objective: solution.objective ?? null,
			objectiveKind: objectiveKind(solution),
			binding: rule.reportedCount,
			...rule.stats
		});
	});

	function live() {
		app.studyView = null;
		app.selectedBus = null;
		app.selectedBranch = null;
	}
</script>

{#if saved}
	<section aria-label="Saved network details">
		<h2>
			{name[0]}{#if name[1]}<span class="region">{name[1]}</span>{/if}
		</h2>
		<StatBoxes {stats} />
		<dl>
			<div>
				<dt>Saved state</dt>
				<dd>{saved.label}</dd>
			</div>
			<div>
				<dt>Calculation</dt>
				<dd>
					{formulationLabel(saved.formulation, objectiveKind(saved.solution))}
					<LearnMoreButton compact />
				</dd>
			</div>
			<div>
				<dt>Buses</dt>
				<dd>{saved.network.buses.length.toLocaleString()}</dd>
			</div>
			<div>
				<dt>Lines</dt>
				<dd>{saved.network.branches.length.toLocaleString()}</dd>
			</div>
		</dl>
		<SolveCard embedded />
		<button class="reset live" onclick={live}>Return to live case</button>
		<ModelDetails details={saved.network.model_details} />
		<BusPicker inline />
		{#if saved.solution && ctrl.drawnOnMap && !layout.keyOnMap}
			<div class="values"><DisplayControls {flowDirections} /></div>
		{/if}
		{#if bus}
			<div class="equipment">
				<h3>
					Bus {bus.id}{#if bus.name}<span>{bus.name}</span>{/if}
				</h3>
				<dl>
					{#if baseDemand != null}<div>
							<dt>Base demand</dt>
							<dd>{fmt.format(baseDemand)} MW</dd>
						</div>{/if}
					<div>
						<dt>Current demand</dt>
						<dd>{fmt.format(bus.demand_mw)} MW</dd>
					</div>
					{#if baseDemand != null}<div>
							<dt>Change</dt>
							<dd>{signed(bus.demand_mw - baseDemand)} MW</dd>
						</div>{/if}
					{#if lmp != null}<div>
							<dt>Price</dt>
							<dd>{priceText(lmp)} $/MWh</dd>
						</div>{/if}
					{#if voltage != null || squaredVoltage != null}<div>
							<dt>Voltage</dt>
							<dd>
								{displayFmt('voltage', voltage ?? Math.sqrt(Math.max(0, squaredVoltage!)))} pu
							</dd>
						</div>{/if}
					{#if angle != null}<div>
							<dt>Voltage angle</dt>
							<dd>{displayFmt('angle', angle)} rad</dd>
						</div>{/if}
				</dl>
			</div>
		{:else if branch}
			<div class="equipment">
				<h3>Line {branch.id}<span>Bus {branch.from} to bus {branch.to}</span></h3>
				<LineReading />
			</div>
		{/if}
	</section>
{/if}

<style>
	h2 {
		margin: 0 0 var(--space-lg);
		font-size: var(--fs-heading);
		font-weight: 600;
	}
	dl {
		margin: 0;
		font-size: var(--fs-data);
		font-variant-numeric: tabular-nums;
	}
	dl > div {
		display: flex;
		justify-content: space-between;
		align-items: baseline;
		gap: var(--space-lg);
		padding: var(--space-3xs) 0;
	}
	dt {
		color: var(--text-secondary);
	}
	dd {
		margin: 0;
		text-align: right;
	}
	.live {
		margin: 0 0 16px;
	}
	.values {
		margin: 16px 0;
	}
	.equipment {
		border-top: 1px solid var(--line);
		margin-top: 16px;
		padding-top: 16px;
	}
	h3 {
		margin: 0 0 12px;
		font-size: 13px;
		font-weight: 600;
	}
	h3 span {
		display: block;
		margin-top: 3px;
		color: var(--text-secondary);
		font-size: 13px;
		font-weight: 400;
	}
</style>
