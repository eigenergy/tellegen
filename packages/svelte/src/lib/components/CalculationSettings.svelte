<script lang="ts" module>
	import { DC_VARIANTS } from '../dc-variants.js';

	/** Whether a transmission calculation can be chosen. AC OPF loads when it is
	 * chosen here, so the engine reporting it unavailable before the first load
	 * does not hide it while the controller offers it. */
	export function transmissionSelectable(
		value: string,
		available: boolean,
		offered: boolean
	): boolean {
		return (value === 'acopf' || available) && offered;
	}

	/** Plain names for the engine's settings, in place of its own labels. */
	const LABELS: Record<string, string> = {
		angle_difference: 'Angle limits',
		branch_susceptance_formula: 'DC line model',
		start: 'Starting voltages',
		opf_start: 'Starting point',
		time_limit_s: 'Time limit',
		soft_limits: 'Allow limit violations at a cost',
		soft_limit_penalty: 'Violation penalty',
		voltage_envelope: 'Load envelope',
		v_low_pu: 'Low voltage',
		v_min_pu: 'Min voltage',
		v_max_pu: 'Max voltage',
		max_iterations: 'Max iterations',
		damping: 'Damping',
		tolerance: 'Voltage tolerance',
		zero_voltage_tolerance: 'Zero-voltage floor',
		absolute_kcl_tolerance: 'Current tolerance',
		relative_kcl_tolerance: 'Relative tolerance',
		thermal: 'Apply to',
		lazy: 'Add line limits as needed',
		objective: 'Minimize',
		accuracy: 'Accuracy',
		recovery: 'Keep trying if the first solve fails'
	};

	/** Plain names for enum choices; null is the case's own choice. */
	const CHOICES: Record<string, string> = {
		flat: 'Flat',
		case: 'From case',
		power_flow: 'From a power flow',
		dc_opf: 'From a DC OPF',
		all: 'All lines',
		rated: 'Rated lines',
		cost: 'Generation cost',
		losses: 'Losses',
		feasibility: 'Nothing (feasibility)',
		...Object.fromEntries(DC_VARIANTS.map((v) => [v.id, v.label]))
	};

	/** A choice's tooltip: the tool whose convention a DC line model matches. */
	const CHOICE_TITLES: Record<string, string> = Object.fromEntries(
		DC_VARIANTS.filter((v) => v.matches).map((v) => [v.id, `Matches ${v.matches}`])
	);

	/** The largest bus power mismatch an accuracy level accepts, in MW and
	 * MVAr at `baseMva`: the engine checks it per unit. */
	const ACCURACY_PU: Record<string, number> = { standard: 1e-6, tight: 1e-8 };
	export function accuracyWords(level: string, baseMva = 100): string {
		const pu = ACCURACY_PU[level];
		if (pu === undefined) return level;
		const name = level === 'tight' ? 'Tight' : 'Standard';
		return `${name}: ${Number((pu * baseMva).toPrecision(2))} MW or MVAr`;
	}

	/** A setting's value in words. */
	function valueWords(value: unknown): string {
		if (value === null || value === undefined) return 'Default';
		if (value === true) return 'On';
		if (value === false) return 'Off';
		if (typeof value === 'string') return CHOICES[value] ?? value.replaceAll('_', ' ');
		if (typeof value === 'number')
			return value.toLocaleString(undefined, { maximumSignificantDigits: 9 });
		if (typeof value === 'object' && value && 'branches' in value)
			return (value as { branches: unknown[] }).branches.length ? 'Chosen lines' : 'No lines';
		if (typeof value === 'object' && value) return 'On';
		return String(value);
	}

	/** Where each setting sits: settings are grouped by topic, not by calculation. */
	const MODEL = [
		'branch_susceptance_formula',
		'objective',
		'angle_difference',
		'soft_limits',
		'soft_limit_penalty',
		'voltage_envelope',
		'v_low_pu',
		'v_min_pu',
		'v_max_pu'
	];
	const SOLVER = [
		'start',
		'opf_start',
		'time_limit_s',
		'accuracy',
		'recovery',
		'fallback_to_flat',
		'max_iterations',
		'damping',
		'restarts',
		'enforce_q_limits',
		'max_q_rounds'
	];
	const TOLERANCES = [
		'tolerance',
		'q_limit_tolerance',
		'zero_voltage_tolerance',
		'absolute_kcl_tolerance',
		'relative_kcl_tolerance'
	];
</script>

<script lang="ts">
	import {
		type Formulation,
		describeSettings,
		settingsCatalog,
		type SettingsCatalog,
		type SettingDescriptor
	} from '@tellegen/engine';
	import { getActionHandler, getAppState, getController } from '../context.svelte.js';
	import { formulationLabel } from '../format.js';
	import { recordedCalculationSettings } from '../settings.svelte.js';
	import McOpfSettings from './McOpfSettings.svelte';
	import { MulticonductorCase, type SolvableCase } from '../state.svelte.js';

	const onAction = getActionHandler();

	/** The calculation section of Settings: the calculation and its options as label and control
	 * rows. A change applies and reruns at once. */
	let {
		currentCase,
		runStatus = true
	}: {
		currentCase?: SolvableCase | MulticonductorCase | null;
		/** Show the run's progress and outcome: Solving with its Stop or Cancel, and the words
		 * and details of a run that failed. Off for a host that reports the run elsewhere.
		 * Settings not applied yet, a calculation unavailable for the case and settings the
		 * engine rejects before the run still show. */
		runStatus?: boolean;
	} = $props();
	const app = getAppState();
	const ctrl = getController();
	let catalog = $state<SettingsCatalog>(settingsCatalog);
	let failure = $state('');
	/** The failure came from the run, after the settings were accepted. */
	let failedRun = $state(false);
	let calculation = $state('');
	let draft = $state<Record<string, unknown>>({});
	let revision = $state(0);
	let thermalMode = $state('all');
	let thermalBranches = $state('');
	let lazy = $state(false);
	let maxRounds = $state<number | undefined>();
	let nearBinding = $state<number | undefined>();
	const recorded = $derived(recordedCalculationSettings(app.studyView?.inputJson));
	const current = $derived(
		currentCase === undefined
			? app.studyView
				? null
				: (app.activeMulti ?? ctrl.activeSolvable)
			: currentCase
	);
	const selected = $derived(current ? ctrl.inspectSettings(current) : null);
	const busy = $derived(!!current?.settings.request);
	const descriptor = $derived(catalog.calculations.find((c) => c.calculation === calculation));
	const fields = $derived(
		(descriptor?.fields ?? []).filter((f) => f.type !== 'json') as SettingDescriptor[]
	);
	const byKey = (keys: string[]) => keys.flatMap((key) => fields.filter((f) => f.key === key));
	const unavailable = $derived(
		current instanceof MulticonductorCase
			? !!current.mcPfReason
			: !!descriptor && !canSelect(calculation, descriptor.available)
	);
	const solving = $derived(!!current?.solving);
	/** The OPFs choose which line limits they enforce. */
	const hasLineLimits = $derived(calculation === 'dcopf' || calculation === 'acopf');
	/** The case's system base, for accuracy in MW; 100 MVA when unknown. */
	const baseMva = $derived.by(() => {
		const summary = (current as { summary?: { base_mva?: number } | null } | null)?.summary;
		return summary?.base_mva && summary.base_mva > 0 ? summary.base_mva : 100;
	});
	/** The load envelope's band must be ordered. */
	const bandError = $derived.by(() => {
		const [low, min, max] = ['v_low_pu', 'v_min_pu', 'v_max_pu'].map((k) => draft[k]);
		if ([low, min, max].some((v) => typeof v !== 'number')) return '';
		return 0 < (low as number) &&
			(low as number) < (min as number) &&
			(min as number) < (max as number)
			? ''
			: 'Need low < min < max voltage';
	});

	const limitError = $derived(
		calculation === 'acopf' &&
			draft.time_limit_s != null &&
			!(
				typeof draft.time_limit_s === 'number' &&
				draft.time_limit_s >= 1e-9 &&
				draft.time_limit_s < 2 ** 64
			)
	);

	const penaltyError = $derived(
		draft.soft_limits === true &&
			typeof draft.soft_limit_penalty === 'number' &&
			!(draft.soft_limit_penalty > 0 && Number.isFinite(draft.soft_limit_penalty))
	);

	function fill(value: Record<string, unknown>) {
		draft = { ...value };
		const branches = (value.thermal as { branches?: unknown[] })?.branches;
		thermalMode =
			typeof value.thermal === 'string' ? value.thermal : branches?.length ? 'branches' : 'none';
		thermalBranches = branches?.join(', ') ?? '';
		lazy = value.lazy != null;
		const l = value.lazy as { max_rounds?: number; near_binding?: number } | null;
		maxRounds = l?.max_rounds;
		nearBinding = l?.near_binding;
	}
	// A case can change calculation outside the panel. A result for the same
	// calculation and settings must leave a value being typed alone.
	let filledFor = '';
	let filledCase: SolvableCase | MulticonductorCase | null = null;
	$effect(() => {
		const value = selected;
		if (!value) {
			filledFor = '';
			filledCase = null;
			return;
		}
		const key = `${value.calculation}\u0000${value.settings_revision}`;
		if (key !== filledFor || current !== filledCase) {
			filledCase = current;
			filledFor = key;
			calculation = value.calculation;
			revision = value.settings_revision;
			fill(value.selected);
			failure = '';
		}
	});
	let requested = false;
	$effect(() => {
		if (current && !requested) {
			requested = true;
			void describeSettings()
				.then((value) => (catalog = value))
				.catch((error) => {
					failure = String(error);
					failedRun = false;
				});
		}
	});
	function canSelect(value: string, available: boolean) {
		if (!current) return false;
		if (current instanceof MulticonductorCase) return value === 'mc_ac_pf' && available;
		return transmissionSelectable(
			value,
			available,
			ctrl.calculationOffered(current, value as Formulation)
		);
	}
	function calculationLabel(value: string) {
		return value === 'mc_ac_pf'
			? 'Distribution AC power flow'
			: formulationLabel(value as Formulation);
	}
	function fieldLabel(key: string): string {
		if (calculation === 'acpf' && key !== 'start') {
			const field = fields.find((entry) => entry.key === key);
			if (field) return field.label;
		}
		return LABELS[key] ?? key.replaceAll('_', ' ');
	}
	function options(): Record<string, unknown> {
		if (!hasLineLimits) return { ...draft };
		const thermal =
			thermalMode === 'branches'
				? {
						branches: thermalBranches
							.split(',')
							.map((x) => x.trim())
							.filter(Boolean)
							.map((x) => (/^\d+$/.test(x) ? Number(x) : x))
					}
				: thermalMode === 'none'
					? { branches: [] }
					: thermalMode;
		// AC OPF enforces its limits in one solve; lazy rounds are a DC OPF method.
		if (calculation === 'acopf') return { ...draft, thermal };
		return {
			...draft,
			thermal,
			lazy: lazy
				? {
						...(maxRounds === undefined ? {} : { max_rounds: maxRounds }),
						...(nearBinding === undefined ? {} : { near_binding: nearBinding })
					}
				: null
		};
	}
	/** Apply the form and rerun: the one way a change takes effect. */
	async function apply(reset = false) {
		onAction?.('analysis');
		const target = current;
		if (!target || busy || solving || (!reset && (bandError || penaltyError || limitError))) return;
		failure = '';
		const sequence = target.solveSeq;
		try {
			await ctrl.applySettings(
				target,
				calculation,
				reset ? {} : options(),
				revision,
				reset,
				() => current === target
			);
		} catch (error) {
			if (current !== target || (error as Error)?.name === 'AbortError') return;
			failure = error instanceof Error ? error.message : String(error);
			failedRun = target.solveSeq !== sequence;
		}
	}
	/** Restore the case's own settings and rerun. */
	export function restoreDefaults() {
		if (current instanceof MulticonductorCase && current.dispatch.active) {
			current.dispatch.restoreDefaults();
		} else if (current && !current.solving) void apply(true);
	}
	function set(key: string, value: unknown) {
		if (key === 'soft_limits' && value === false)
			draft.soft_limit_penalty = selected?.selected.soft_limit_penalty;
		draft = { ...draft, [key]: value };
		void apply();
	}
	const failureShown = $derived(!!failure && (runStatus || !failedRun));
	/** What the status line under the options shows, if anything. */
	const statusLine = $derived.by(() => {
		// The time simulation reports its own run.
		if (current instanceof MulticonductorCase && current.time.active)
			return failureShown ? 'failure' : null;
		if (solving) return runStatus ? 'solving' : null;
		if (failureShown) return 'failure';
		if (selected?.pending && !unavailable && !busy) return 'pending';
		if (unavailable) return 'unavailable';
		return null;
	});
	/** A calculation without options and with no status: nothing renders. */
	const empty = $derived(
		!!current &&
			!!selected &&
			!(current instanceof MulticonductorCase && current.dispatch.active) &&
			!hasLineLimits &&
			byKey([...MODEL, ...SOLVER, ...TOLERANCES]).length === 0 &&
			!statusLine &&
			!failureShown
	);
	/** The failure in a few words; the full message is in Details. */
	const failureWords = $derived(
		/infeasib/i.test(failure)
			? 'Infeasible'
			: /converge/i.test(failure)
				? 'Did not converge'
				: /changed/i.test(failure)
					? 'Settings changed; run again'
					: `${calculationLabel(calculation)} failed`
	);
</script>

{#snippet control(field: SettingDescriptor)}
	{@const id = `setting-${field.key}`}
	<div class="row">
		<label for={id}>{fieldLabel(field.key)}{field.unit ? ` (${field.unit})` : ''}</label>
		{#if field.type === 'boolean'}
			<input
				{id}
				type="checkbox"
				class="switch"
				checked={draft[field.key] === true}
				onchange={(e) => set(field.key, e.currentTarget.checked)}
			/>
		{:else if field.type === 'enum'}
			<select
				{id}
				value={String(draft[field.key] ?? null)}
				onchange={(e) =>
					set(
						field.key,
						(field.choices ?? []).find((choice) => String(choice) === e.currentTarget.value)
					)}
			>
				{#each field.choices ?? [] as choice (choice)}<option
						value={String(choice)}
						title={CHOICE_TITLES[String(choice)]}
					>
						{field.key === 'accuracy' && choice
							? accuracyWords(choice, baseMva)
							: valueWords(choice)}
					</option>{/each}
			</select>
		{:else}
			<input
				{id}
				type="number"
				disabled={field.key === 'soft_limit_penalty' && draft.soft_limits !== true}
				placeholder={field.key === 'time_limit_s' ? 'No limit' : undefined}
				step={field.type === 'integer' ? 1 : 'any'}
				min={field.minimum}
				max={field.maximum}
				value={draft[field.key] as number}
				onchange={(e) =>
					set(field.key, e.currentTarget.value === '' ? undefined : Number(e.currentTarget.value))}
			/>
		{/if}
	</div>
{/snippet}

{#snippet settings()}
	{#if current instanceof MulticonductorCase && current.dispatch.active}
		<McOpfSettings study={current.dispatch} disabled={current.solving || busy} />
	{:else if current && selected}
		<!-- The calculation is chosen in the Network panel; these are its options, by topic. -->
		{#if byKey(MODEL).length}<h3>Model</h3>{/if}
		<fieldset disabled={busy || solving}>
			{#each byKey(MODEL) as field (field.key)}{@render control(field)}{/each}
			{#if penaltyError}<p class="error" role="alert">
					Violation penalty must be greater than zero.
				</p>{/if}
			{#if bandError}<p class="error" role="alert">{bandError}</p>{/if}
		</fieldset>

		{#if hasLineLimits}
			<h3>Line limits</h3>
			<fieldset disabled={busy || solving}>
				<div class="row">
					<label for="setting-thermal">Apply to</label>
					<select
						id="setting-thermal"
						bind:value={thermalMode}
						onchange={() => thermalMode !== 'branches' && void apply()}
					>
						<option value="all">All lines</option><option value="rated">Rated lines</option><option
							value="branches"
						>
							Chosen lines
						</option><option value="none">No lines</option>
					</select>
				</div>
				{#if thermalMode === 'branches'}
					<div class="row">
						<label for="setting-branches">Lines</label>
						<input
							id="setting-branches"
							type="text"
							bind:value={thermalBranches}
							placeholder="1, 2, 3"
							onchange={() => void apply()}
						/>
					</div>
				{/if}
				{#if calculation === 'dcopf'}<div class="row">
						<label for="setting-lazy">Add line limits as needed</label>
						<input
							id="setting-lazy"
							type="checkbox"
							class="switch"
							bind:checked={lazy}
							onchange={() => void apply()}
						/>
					</div>
				{/if}
				{#if lazy && calculation === 'dcopf'}
					<div class="row">
						<label for="setting-rounds">Max rounds</label>
						<input
							id="setting-rounds"
							type="number"
							min="1"
							step="1"
							placeholder="20"
							bind:value={maxRounds}
							onchange={() => void apply()}
						/>
					</div>
					<div class="row">
						<label for="setting-near">Add above (%)</label>
						<input
							id="setting-near"
							type="number"
							min="0"
							max="100"
							step="any"
							placeholder="98"
							value={nearBinding === undefined ? '' : +(nearBinding * 100).toFixed(4)}
							onchange={(e) => {
								const raw = e.currentTarget.value;
								nearBinding = raw === '' ? undefined : Number(raw) / 100;
								void apply();
							}}
						/>
					</div>
				{/if}
			</fieldset>
		{/if}

		{#if byKey(SOLVER).length || byKey(TOLERANCES).length}
			<h3>Solver</h3>
			<fieldset disabled={busy || solving}>
				{#each byKey(SOLVER) as field (field.key)}{@render control(field)}{/each}
				{#if limitError}
					<p class="error" role="alert">Enter a positive time in seconds or clear the field.</p>
				{/if}
				{#if byKey(TOLERANCES).length}
					<details>
						<summary>Tolerances</summary>
						{#each byKey(TOLERANCES) as field (field.key)}{@render control(field)}{/each}
					</details>
				{/if}
			</fieldset>
		{/if}

		<div class="status" role="status">
			{#if statusLine === 'solving'}
				<span>{ctrl.acOpfLoading ? 'Loading…' : 'Solving…'}</span>
				{#if ctrl.canCancelSettings(current)}<button
						class="text"
						onclick={() => {
							onAction?.('stop');
							ctrl.cancelSettings(current);
						}}
					>
						{!(current instanceof MulticonductorCase) &&
						(current.settings.explicitRun?.calculation ?? current.formulation) === 'acopf'
							? 'Stop'
							: 'Cancel'}
					</button>{/if}
			{:else if statusLine === 'failure'}
				<span class="error" role="alert" title={failure}>{failureWords}</span>
			{:else if statusLine === 'pending'}
				<span class="chip">Not applied</span>
				<button class="text" onclick={() => void apply()}>Run</button>
			{:else if statusLine === 'unavailable'}
				<span>Unavailable for this case</span>
			{/if}
		</div>
		{#if failureShown}
			<details class="failure">
				<summary>Details</summary>
				<p>{failure}</p>
			</details>
		{/if}
	{:else if app.studyView}
		<div class="row"><span>Saved result</span><span class="value">Read-only</span></div>
		{#if recorded}
			<dl>
				<div class="row">
					<dt>Calculation</dt>
					<dd>{calculationLabel(recorded.calculation)}</dd>
				</div>
				{#each Object.entries(recorded.effective) as [key, value] (key)}
					<div class="row">
						<dt>{fieldLabel(key)}</dt>
						<dd>{valueWords(value)}</dd>
					</div>
				{/each}
			</dl>
		{:else}
			<div class="row"><span>Settings</span><span class="value">Not recorded</span></div>
		{/if}
	{:else}
		<div class="row"><span>Calculation</span><span class="value">No case open</span></div>
	{/if}
{/snippet}

{#if !empty}
	<div class="calculation-settings" role="region" aria-label="Calculation settings">
		{@render settings()}
	</div>
{/if}

<style>
	.calculation-settings {
		padding: var(--tellegen-calculation-padding, 0);
		margin-bottom: var(--tellegen-calculation-margin, 16px);
		font-size: var(--fs-body);
	}
	/* A calculation with no options of its own takes no room. */
	.calculation-settings:not(:has(h3, .row, .status > *)) {
		display: none;
	}
	h3 {
		margin: 16px 0 2px;
		font-size: var(--fs-label);
		font-weight: 600;
		color: var(--text-secondary);
	}
	h3:first-of-type {
		margin-top: 0;
	}
	fieldset {
		border: 0;
		padding: 0;
		margin: 0;
		min-width: 0;
	}
	/* One setting per row: the name on the left, its control on the right. */
	.row {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: 12px;
		min-height: 34px;
		border-bottom: 1px solid var(--line);
	}
	.row > label,
	.row > span:first-child,
	dt {
		min-width: 0;
		color: var(--ink);
	}
	.value,
	dd {
		margin: 0;
		color: var(--text-secondary);
		text-align: right;
		overflow-wrap: anywhere;
	}
	/* Every control in the right column is one width, so the right edge lines up. The
	   select keeps the panels' shared chevron: only its colour is set here. */
	select,
	input:not([type='checkbox']) {
		flex: none;
		width: var(--settings-control-width, 150px);
		box-sizing: border-box;
		min-height: 28px;
		border: 1px solid var(--line);
		border-radius: var(--radius-control);
		background-color: var(--raised);
		color: var(--ink);
		font: inherit;
	}
	input:not([type='checkbox']) {
		padding: 3px 8px;
	}
	input[type='number'] {
		text-align: right;
		font-variant-numeric: tabular-nums;
	}
	input.switch {
		width: 16px;
		height: 16px;
		margin: 0;
		accent-color: var(--accent-fill);
	}
	details {
		border-bottom: 1px solid var(--line);
	}
	details .row:last-child {
		border-bottom: 0;
	}
	summary {
		display: list-item;
		line-height: 34px;
		cursor: pointer;
		color: var(--ink);
		list-style-position: inside;
	}
	summary:hover {
		color: var(--ink);
	}
	dl {
		margin: 0;
	}
	.status {
		display: flex;
		align-items: center;
		gap: 8px;
		min-height: 30px;
		color: var(--text-secondary);
	}
	.status:not(:has(> *)) {
		display: none;
	}
	.chip {
		padding: 1px 8px;
		border-radius: var(--radius-full);
		background: var(--raised);
		color: var(--ink);
		font-size: var(--fs-label);
	}
	.error {
		margin: 4px 0;
		color: var(--alarm);
		font-weight: 600;
	}
	.failure p {
		margin: 0 0 8px;
		font-size: var(--fs-label);
		color: var(--text-secondary);
		overflow-wrap: anywhere;
	}
	button.text {
		padding: 2px 6px;
		border: 0;
		border-radius: var(--radius-control);
		background: none;
		color: var(--accent);
		font: inherit;
		font-weight: 600;
		cursor: pointer;
	}
	button.text:hover {
		background: var(--surface-hover);
	}
	button:focus-visible,
	select:focus-visible,
	input:focus-visible,
	summary:focus-visible {
		outline: 2px solid var(--accent);
		outline-offset: 2px;
	}
	@media (pointer: coarse) {
		.calculation-settings {
			font-size: 16px;
		}
		.row {
			min-height: 44px;
		}
		summary {
			line-height: 44px;
		}
		select,
		input:not([type='checkbox']),
		button.text {
			min-height: 36px;
			font-size: 16px;
		}
	}
</style>
