<script lang="ts">
	import { onMount } from 'svelte';
	import { PUBLIC_CARTO_BASEMAP_KEY, PUBLIC_TELLEGEN_EXTERNAL_MAPS } from '$app/env/public';
	import SeoHead from '#lib/components/SeoHead.svelte';
	import { browserAnalytics } from '#lib/analytics/client.js';
	let optedOut = $state(true);
	let browserBlocked = $state(false);
	let ready = $state(false);
	onMount(() => {
		const analytics = browserAnalytics()!;
		const update = () => {
			optedOut = analytics.optedOut;
			browserBlocked = analytics.blockedByBrowser;
			ready = true;
		};
		update();
		return analytics.subscribe(update);
	});
</script>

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
			Dropped case files and coordinate files are processed in the browser. Their contents stay on
			the device. Saved studies, changes, and results use this browser's local storage. Exporting
			creates a local download.
		</p>
		<p>
			The server receives ordinary page and API requests for the public demo cases. Loading a local
			file does not upload it.
		</p>
	</section>
	<section>
		<h2>Usage analytics</h2>
		<p>
			Tellegen counts page visits, use of the public demos, actions, completion status, counts and
			calculation timings with
			<a href="https://umami.is/privacy" rel="noreferrer">Umami Cloud</a>, a service of Umami
			Software, Inc. This site's own code sends each count straight to Umami's collection address.
			No third-party script runs on the page, and no cookie is set.
		</p>
		<p>
			Each count carries a fixed event name, values from a fixed list, and the address of one of the
			public pages. Analytics exclude uploaded filenames and contents, study names and goals,
			equipment identities, coordinates, electrical values, agent prompts, error text, search
			parameters, fragments and referring addresses. There is no screen recording or replay, and
			Tellegen does not assign persistent visitor IDs.
		</p>
		<p>
			The request itself carries your IP address and browser identification. Umami turns them into a
			visitor hash with a salt that changes monthly and into an approximate country, keeps neither
			as a field of the record, and may hold them in its operational logs. Records are kept for two
			years in the United States.
		</p>
		<label class="analytics-choice">
			<input
				type="checkbox"
				disabled={!ready || browserBlocked}
				checked={optedOut || browserBlocked}
				onchange={(event) => browserAnalytics()?.setOptOut(event.currentTarget.checked)}
			/>Disable usage analytics in this browser
		</label>
		<p class="preference" role="status">
			{browserBlocked
				? 'Your browser privacy setting disables analytics.'
				: optedOut
					? 'Analytics are disabled in this browser.'
					: 'Analytics are enabled on the public site.'}
		</p>
		<p>
			Do Not Track and Global Privacy Control are respected. Local and preview addresses do not load
			analytics. This preference is stored only in this browser.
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
			padding: 24px 16px 48px;
		}

		h1 {
			font-size: 28px;
		}
	}
</style>
