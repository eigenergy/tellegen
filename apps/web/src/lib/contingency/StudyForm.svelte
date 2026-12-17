<script lang="ts">
	import type { OutageStudy } from './session.svelte.js';
	import type { Choices } from './study.js';
	import Results from './Results.svelte';
	import './study.css';

	let { session }: { session: OutageStudy } = $props();
	const form = $derived(session.choices);
	const files = $derived(session.attachment?.deck);
	let dialect = $derived(files?.dialect ?? 'psse');
	let openFiles = $derived(!!files);
	let primary = $state<FileList>();
	let extra = $state<FileList>();
	const pending = $derived(!!primary?.length || (dialect === 'tara' && !!extra?.length));
	const headline = $derived(files?.con ? 'Named contingencies' : 'Single branch outages');
</script>

{#snippet selection(title: string, field: Choices['outages'])}
	<fieldset>
		<legend>{title}</legend>
		<div class="pair">
			<label>
				Min kV<input type="number" min="0" step="any" placeholder="Any" bind:value={field.from} />
			</label>
			<label>
				Max kV<input type="number" min="0" step="any" placeholder="Any" bind:value={field.to} />
			</label>
		</div>
		<label>Areas<input type="text" placeholder="All areas" bind:value={field.areas} /></label>
	</fieldset>
{/snippet}

<section class="outage" aria-label="Contingency analysis">
	<div class="subject">
		<strong><bdi>{session.c.network?.name || session.c.id}</bdi></strong>
		<span>
			{headline}{files ? (files.dialect === 'tara' ? ', TARA files' : ', PSS/E files') : ''}
		</span>
	</div>
	{#if !session.batch}
		<p>Start from the case dispatch and committed load and rating edits. Screens run locally.</p>
		<fieldset disabled={!!session.busy}>
			<div class="pair">
				<label>
					Method
					<select bind:value={form.mode}>
						<option value="dc">DC</option><option value="ac">AC</option>
					</select>
				</label>
				<label>
					Rating
					<select bind:value={form.rating}>
						<option value="">Default ({form.mode === 'dc' ? 'A' : 'B'})</option>
						{#each ['a', 'b', 'c'] as letter (letter)}<option value={letter}>
								{letter.toUpperCase()}
							</option>{/each}
					</select>
				</label>
				<label>
					Reporting threshold (%)<input
						type="number"
						min="0"
						step="any"
						bind:value={form.threshold}
					/>
				</label>
				<label>
					Island handling
					<select bind:value={form.islands}>
						<option value="drop">Solve main island</option><option value="report">
							Report split
						</option>
					</select>
				</label>
			</div>
			{#if form.mode === 'ac'}
				<label>
					Initial voltages
					<select bind:value={form.baseStart}>
						<option value="auto">Automatic</option>
						<option value="solved">Stored solution</option>
						<option value="case">Case setpoints</option>
						<option value="flat">Flat start</option>
					</select>
				</label>
				<p>For a solved case, stored voltages can help the base solve recognize reactive limits.</p>
				<label>
					DC prefilter (%)<input
						type="number"
						min="0"
						step="any"
						placeholder="Off"
						bind:value={form.prefilter}
					/>
				</label>
				<p>
					Skipping low DC estimates leaves the AC screen incomplete. Base loading uses rating A.
				</p>
			{/if}
			<details bind:open={openFiles}>
				<summary>Study files {files ? '(attached)' : '(optional)'}</summary>
				{#if files}
					<div class="actions">
						<strong>
							{['con', 'sub', 'mon', 'exc']
								.filter((k) => k in files)
								.join(', ')
								.toUpperCase()}
						</strong>
						<button onclick={() => session.clearDeck()}>Remove files</button>
					</div>
				{/if}
				<p>
					Attach a UTF-8 contingency or monitor file with optional subsystems and exclusions. Up to
					16 MiB total.
				</p>
				<label>
					File format<select bind:value={dialect}>
						<option value="psse">PSS/E</option><option value="tara">TARA</option>
					</select>
				</label>
				<label>
					Main files<input type="file" multiple accept=".con,.sub,.mon,.exc" bind:files={primary} />
				</label>
				{#if dialect === 'tara'}
					<label>Exclusion includes<input type="file" multiple bind:files={extra} /></label>
				{/if}
				<button
					disabled={!primary?.length}
					onclick={() =>
						session.attach(
							Array.from(primary ?? []),
							dialect,
							dialect === 'tara' ? Array.from(extra ?? []) : []
						)}
				>
					{files ? 'Replace study files' : 'Attach study files'}
				</button>
				<p>
					Changing files ends agent access. A new read grant can share derived results with an AI
					provider.
				</p>
			</details>
			<details>
				<summary>Outages, monitors and range</summary>
				{#if files?.con}<p>Outages follow the attached list.</p>{:else}{@render selection(
						'Outage branches',
						form.outages
					)}{/if}
				{@render selection('Monitored branches', form.monitors)}
				<p>Separate area numbers with spaces or commas. Leave blank to include all.</p>
				<div class="pair">
					<label>
						First contingency<input type="number" min="1" step="1" bind:value={form.start} />
					</label>
					<label>
						Contingency count<input
							type="number"
							min="1"
							step="1"
							placeholder="Up to range limit"
							bind:value={form.length}
						/>
					</label>
				</div>
			</details>
			{#if !session.busy}
				<button
					class="primary run"
					disabled={pending || session.c.solving}
					onclick={() => session.run()}
				>
					Run {form.mode.toUpperCase()} screen
				</button>
				{#if pending}<p>Attach the chosen files before starting.</p>{:else if session.c.solving}<p>
						Wait for the current solve to finish.
					</p>{/if}
			{/if}
		</fieldset>
	{/if}
	{#if session.busy}
		<div class="actions">
			<span role="status">
				{session.busy}{session.progress
					? ' ' + session.progress.done + ' of ' + session.progress.total
					: '…'}
			</span>
			<button onclick={() => session.stop()}>Stop</button>
		</div>
		{#if session.progress}<progress
				aria-label="Screen progress"
				value={session.progress.done}
				max={session.progress.total}
			></progress>{/if}
	{:else if session.stopped || session.error}
		<div class="actions">
			{#if session.error}<span role="alert">{session.error}</span>{:else}<span role="status">
					Stopped
				</span>{/if}
			{#if session.canRetry}<button onclick={() => session.retry()}>Retry</button>{/if}
		</div>
	{/if}
	{#if session.batch}
		<Results {session} batch={session.batch} />
	{/if}
</section>
