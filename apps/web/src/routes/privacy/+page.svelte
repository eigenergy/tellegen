<script lang="ts">
	import { onMount } from 'svelte';
	import { PUBLIC_CARTO_BASEMAP_KEY, PUBLIC_TELLEGEN_EXTERNAL_MAPS } from '$app/env/public';
	import SeoHead from '#lib/components/SeoHead.svelte';
	import { browserAnalytics, withdrawUsage } from '#lib/analytics/client.js';
	import type { UsageStatus } from '@tellegen/analytics';

	let status = $state<UsageStatus | undefined>();
	function refresh() {
		status = browserAnalytics()?.status() ?? 'unavailable';
	}
	function retryWithdrawal() {
		withdrawUsage();
		refresh();
	}
	function change(event: Event & { currentTarget: HTMLInputElement }) {
		if (event.currentTarget.checked) browserAnalytics()?.setEnabled(true);
		else withdrawUsage();
		refresh();
		event.currentTarget.checked = status === 'on';
	}
	onMount(() => {
		refresh();
		window.addEventListener('tellegen-usage-withdrawn', refresh);
		return () => window.removeEventListener('tellegen-usage-withdrawn', refresh);
	});
</script>

<svelte:window onstorage={refresh} onpageshow={refresh} onfocus={refresh} />

<SeoHead
	path="/privacy/"
	title="Privacy - tellegen"
	description="Local case files, saved studies, optional usage analytics, and map tile requests in Tellegen."
/>

<main class="privacy">
	<a class="back" href="/">Back to the map</a>
	<h1>Privacy</h1>
	<section>
		<h2>Case files and saved studies</h2>
		<p>
			Dropped case files and coordinate files are processed in the browser. Saved studies, changes
			and results use this browser's local storage. Exporting creates a local download.
		</p>
		<p>
			The server receives ordinary page and API requests for the public demo cases. Loading a local
			file does not upload it.
		</p>
		<p>
			For offline use, this browser can cache the public app, local solver and bundled examples you
			open. That cache excludes your files, saved analyses, calculation results, agent messages, map
			tiles and usage counts. Clearing site data also removes saved analyses, so export any you want
			to keep first.
		</p>
	</section>
	<section>
		<h2>Browser agents</h2>
		<p>
			In the Agent panel, choose <strong>Allow read access</strong> to share the current case with browser
			agents. An agent may send names, network data and results to its AI provider. Each private case
			needs its own permission.
		</p>
		<p>
			You can enable requests to modify or export a case. Review each request before confirming.
			Choose <strong>Revoke access</strong> to stop sharing. Revocation cannot recall data an agent has
			already received.
		</p>
	</section>
	<section>
		<h2>Usage analytics</h2>
		<p>
			Optional counts help us see where people get stuck opening a case and which features they use.
			Analytics are off by default. You can use all features either way. This choice is separate
			from map requests and access to agent tools.
		</p>
		<p>
			If you turn this on, the site sends a fixed event name and a site code to
			<a href="https://umami.is/privacy" rel="noreferrer">Umami Cloud</a>. Each file selection or
			drop can report a start, an open or an error, and the first result. We count analysis, export,
			stop, retry, water and agent setup or first use once per tab session. We send no page
			addresses, case details, filenames, measurements, timings, study text, prompts, tool names,
			arguments or results.
		</p>
		<p>
			The browser remembers your choice. A local flag expires after seven days and lets us count
			this visit as first or returning once per tab session. The flag and its expiration stay here.
			Tellegen sets no visitor ID or cookie. Umami receives your IP address and browser headers. It
			can derive session identifiers and store event times, device details and approximate location,
			including region or city.
		</p>
		<label class="analytics-choice">
			<input
				type="checkbox"
				disabled={status !== 'off' && status !== 'on'}
				checked={status === 'on'}
				onchange={change}
			/>Share optional usage counts in this browser
		</label>
		<p class="preference" role="status">
			{#if status === 'on'}
				Analytics are on. Turn them off to stop sending counts and clear the local visit flag.
			{:else if status === 'blocked'}
				Your browser privacy setting disables analytics.
			{:else if status === 'unavailable'}
				Analytics are off. Only the standalone public site can share counts.
			{:else if status === 'storage'}
				Analytics are off on this page. This browser cannot save your choice. A previous opt-in may
				still apply in other tabs or on your next visit.
				<button onclick={retryWithdrawal}>Retry turning counts off</button>
			{:else}
				Analytics are off.
			{/if}
		</p>
		<p>
			We respect Do Not Track and Global Privacy Control. Turning counts off clears local analytics
			storage when the browser allows it. Counts already sent cannot be recalled.
		</p>
	</section>
	<section>
		<h2>Map tiles</h2>
		<p>
			Files and saved studies open on a plain background. The network, diagrams and calculations
			work without contacting a map provider.
			{#if PUBLIC_TELLEGEN_EXTERNAL_MAPS === 'off'}
				External maps are disabled on this site.
			{:else}
				In Settings, you can allow external maps for the current case or study and turn them off
				again. Switching cases or reloading ends that permission. To keep public examples offline
				too, select <strong>Disable external maps for all cases</strong>.
			{/if}
		</p>
		{#if PUBLIC_TELLEGEN_EXTERNAL_MAPS === 'on'}
			<p>
				Public examples use external maps by default. When external maps are on, your browser
				requests the style, tiles, fonts and sprites directly from
				{PUBLIC_CARTO_BASEMAP_KEY ? 'CARTO, with OpenFreeMap' : 'OpenFreeMap, with CARTO'}
				as a fallback. These requests reveal the area you view, your IP address and browser details to
				the provider. They exclude your case files and equipment data.
			</p>
		{/if}
		<p>
			<a href="https://openfreemap.org/" rel="noreferrer">OpenFreeMap</a> ·
			<a href="https://carto.com/privacy" rel="noreferrer">CARTO privacy policy</a>
		</p>
	</section>
</main>

<style>
	.analytics-choice {
		display: flex;
		align-items: center;
		gap: 10px;
		padding: 12px 0;
		font-size: 15px;
	}
	.analytics-choice input {
		width: 18px;
		height: 18px;
		accent-color: var(--accent-fill);
	}
	.preference {
		color: var(--text-secondary);
		font-size: 13px;
	}
	.privacy {
		min-height: 100dvh;
		max-width: 760px;
		margin: 0 auto;
		padding: 34px 20px 60px;
		color: var(--ink);
	}

	.back {
		display: inline-block;
		margin-bottom: 26px;
		color: var(--text-accent);
		font-size: var(--fs-body);
		text-decoration: none;
	}

	h1,
	h2 {
		font-family: var(--font-display);
		letter-spacing: 0;
	}

	h1 {
		margin: 0 0 18px;
		font-size: 34px;
	}

	h2 {
		margin: 28px 0 10px;
		font-size: 18px;
	}

	p {
		font-size: 15px;
		line-height: 1.65;
	}

	a {
		color: var(--accent);
	}

	@media (max-width: 560px) {
		.privacy {
			padding: 24px 16px 48px;
		}

		h1 {
			font-size: 28px;
		}
	}
</style>
