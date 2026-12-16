<script lang="ts">
	import { PUBLIC_CARTO_BASEMAP_KEY } from '$app/env/public';
	import SeoHead from '#lib/components/SeoHead.svelte';
</script>

<SeoHead
	path="/credits/"
	title="Credits - tellegen"
	description="Credits for tellegen demo case data, software, map tiles, and open source sources used by the public browser demo."
/>

<main class="credits">
	<a class="back" href="/">Back to the map</a>
	<h1>Credits</h1>
	<p>
		Tellegen is built by the
		<a href="https://github.com/eigenergy" target="_blank" rel="noreferrer">Eigenergy Group</a> in Electrical
		and Computer Engineering at the University of Michigan.
	</p>
	<p>
		Tellegen uses synthetic public test cases and open source software. This site serves copies of
		the ACTIVSg, CATS and Texas7k data, whose sources are listed below. The small distribution
		example ships with the app.
	</p>

	<section>
		<h2>Case data</h2>
		<h3>Distribution example and power flow</h3>
		<p>
			Frederik Geth at the University of Queensland contributed the multiconductor AC power-flow
			solver and the 4-conductor example. The <a href="/examples/four-wire.LICENSE.md">
				example license
			</a> includes its attribution and reuse terms.
		</p>
		<h3>Townsville water example</h3>
		<p>
			The Townsville water network (experimental) is an approximate model traced from public GIS by
			<a
				href="https://github.com/frederikgeth/water-network-tracing"
				target="_blank"
				rel="noreferrer"
			>
				water-network-tracing
			</a>, not the operational network. It is CC BY 4.0 and contains data © Townsville City
			Council, © Commonwealth of Australia (Geoscience Australia) 2024 and © State of Queensland
			(Department of Local Government, Water and Volunteers), all CC BY 4.0, modified from the
			originals and not endorsed by them. The
			<a href="/examples/water/townsville_ATTRIBUTION.txt">attribution</a> lists the source and the changes.
		</p>
		<h3>WECC 240 dynamics demo</h3>
		<p>
			The dynamics demo is the reduced 240-bus WECC system with its PSS/E dynamic data, from
			<a
				href="https://github.com/NREL-Sienna/PowerSimulationsDynamics.jl"
				target="_blank"
				rel="noreferrer"
			>
				PowerSimulationsDynamics.jl
			</a>
			(<a href="/examples/wecc240/LICENSE-PowerSimulationsDynamics.jl">BSD-3-Clause</a>), with the
			load values of the validation study from PowerSystemCaseBuilder.jl (<a
				href="/examples/wecc240/LICENSE-PowerSystemCaseBuilder.jl"
			>
				BSD-3-Clause
			</a>) and bus coordinates from
			<a href="https://github.com/eudoxys/wecc240" target="_blank" rel="noreferrer">
				eudoxys/wecc240
			</a>
			(<a href="/examples/wecc240/LICENSE-wecc240-coordinates">MIT</a>). The
			<a href="/examples/wecc240/SOURCES.md">sources</a> list the exact files. The model is cited as:
		</p>
		<p class="citation">
			H. Yuan, R. S. Biswas, J. Tan, Y. Zhang, "Developing a Reduced 240-Bus WECC Dynamic Model for
			Frequency Response Study of High Renewable Integration," IEEE PES T&amp;D 2020.
		</p>

		<h3>ACTIVSg synthetic grids</h3>
		<p>
			The ACTIVSg cases are synthetic grids from the
			<a href="https://electricgrids.engr.tamu.edu/" target="_blank" rel="noreferrer">
				Texas A&amp;M Electric Grid Test Case Repository
			</a>. The case file headers request this citation:
		</p>
		<p class="citation">
			A. B. Birchfield, T. Xu, K. M. Gegner, K. S. Shetye, and T. J. Overbye, "Grid Structural
			Characteristics as Validation Criteria for Synthetic Networks," IEEE Transactions on Power
			Systems, 2017.
		</p>

		<h3>CATS California test system</h3>
		<p>
			CATS is published by WISPO POP as a geographically accurate synthetic California grid. The
			source repository requests this citation:
		</p>
		<p class="citation">
			S. Taylor, A. Rangarajan, N. Rhodes, J. Snodgrass, B. C. Lesieutre, and L. A. Roald,
			"California Test System (CATS): A Geographically Accurate Test System Based on the California
			Grid," IEEE Transactions on Energy Markets, Policy and Regulation, vol. 2, no. 1, pp. 107-118,
			2024. doi:10.1109/TEMPR.2023.3338568.
		</p>
		<ul>
			<li>
				<a
					href="https://github.com/WISPO-POP/CATS-CaliforniaTestSystem"
					target="_blank"
					rel="noreferrer"
				>
					CATS repository
				</a>
			</li>
			<li>CATS is distributed under the BSD 3 Clause license in its repository.</li>
		</ul>

		<h3>Texas7k distribution example</h3>
		<p>
			The <code>texas7k-p1uhs0_1247</code> example, when a deployment stages it, is derived from the
			SMART-DS synthetic distribution substation that the
			<a href="https://electricgrids.engr.tamu.edu/texas7k-td/" target="_blank" rel="noreferrer">
				Texas7k combined transmission and distribution dataset page
			</a>
			identifies. It is published under the
			<a href="https://creativecommons.org/licenses/by/3.0/us/" target="_blank" rel="noreferrer">
				Creative Commons Attribution 3.0 United States
			</a>
			license. The source page requests this citation:
		</p>
		<p class="citation">
			C. Mateo, F. Postigo, T. Elgindy, A. Birchfield, P. Duenas, B. Palmintier, N. Panossian, T.
			Gomez, F. de Cuadra, T. Overbye, F. Safdarian, and D. Wallison, "Building and validating a
			large-scale combined transmission &amp; distribution synthetic electricity system of Texas,"
			International Journal of Electrical Power and Energy Systems, vol. 159, Aug. 2024.
		</p>
		<p>
			The demo uses a modified version. Frederik Geth converted it to a fixed nominal-load
			power-flow snapshot in
			<a href="https://github.com/frederikgeth/BMOPFDraftData" target="_blank" rel="noreferrer">
				BMOPFDraftData
			</a>, with regulator taps frozen and disabled switches excluded. The hosted bundle keeps only
			the main energized island, removing two unsupplied line sections, and shares identical
			line-code records. No electrical value is rounded, and no endorsement by the original authors
			is implied.
		</p>
	</section>

	<section>
		<h2>Software and maps</h2>
		<ul>
			<li>
				<a href="https://github.com/eigenergy/powerio" target="_blank" rel="noreferrer">powerio</a>
				parses case files in Rust and WebAssembly.
			</li>
			<li>
				<a href="https://github.com/eigenergy/tellegen" target="_blank" rel="noreferrer">
					tellegen
				</a>
				provides the solver, sensitivity, and visualization framework.
			</li>
			<li>
				<a href="https://github.com/jkitchin/pounce" target="_blank" rel="noreferrer">POUNCE</a>
				provides the experimental nonlinear AC OPF solver under EPL-2.0. The bundled
				<a href="/experimental-acopf/POUNCE-EPL-2.0.txt">license</a>,
				<a href="/experimental-acopf/POUNCE-NOTICE.txt">notice</a>, and
				<a href="/experimental-acopf/POUNCE-SOURCE.json">source manifest</a>
				include the source archive locations and checksums.
			</li>
			<li>
				{#if PUBLIC_CARTO_BASEMAP_KEY}
					The basemap is
					<a href="https://carto.com/" target="_blank" rel="noreferrer">CARTO</a>'s, with data from
					<a href="https://www.openstreetmap.org/copyright" target="_blank" rel="noreferrer">
						OpenStreetMap contributors
					</a>. When that style cannot be loaded the map falls back to
					<a href="https://openfreemap.org/" target="_blank" rel="noreferrer">OpenFreeMap</a>, which
					uses the
					<a href="https://openmaptiles.org/" target="_blank" rel="noreferrer">OpenMapTiles</a>
					schema.
				{:else}
					The basemap is served by
					<a href="https://openfreemap.org/" target="_blank" rel="noreferrer">OpenFreeMap</a>, using
					the <a href="https://openmaptiles.org/" target="_blank" rel="noreferrer">OpenMapTiles</a>
					schema and data from
					<a href="https://www.openstreetmap.org/copyright" target="_blank" rel="noreferrer">
						OpenStreetMap contributors
					</a>. When that style cannot be loaded the map falls back to
					<a href="https://carto.com/" target="_blank" rel="noreferrer">CARTO</a>.
				{/if}
				The app adjusts OpenFreeMap's styles: roads start at zoom 8, and in the dark theme water and land
				are recoloured. Your browser requests tiles directly from the provider on screen; the attribution
				control names it.
			</li>
		</ul>
	</section>

	<section>
		<h2>Synthetic grid data</h2>
		<p>
			The engine's synthetic grid generator is compiled into this site's WebAssembly with these
			tables:
		</p>
		<ul>
			<li>
				National electricity demand from Ember's
				<a
					href="https://ember-energy.org/data/yearly-electricity-data/"
					target="_blank"
					rel="noreferrer"
				>
					Yearly Electricity Data
				</a>, through Our World in Data's
				<a href="https://github.com/owid/energy-data" target="_blank" rel="noreferrer">
					energy dataset
				</a>, under
				<a href="https://creativecommons.org/licenses/by/4.0/" target="_blank" rel="noreferrer">
					CC BY 4.0
				</a>. The table keeps each country's latest year. Its population column is Our World in
				Data's series, compiled from the
				<a href="https://ourworldindata.org/population-sources" target="_blank" rel="noreferrer">
					sources it lists
				</a>.
			</li>
			<li id="geography">
				The southern Michigan map uses selected city names and rounded coordinates from
				<a href="https://www.geonames.org/" target="_blank" rel="noreferrer">GeoNames</a>
				under
				<a href="https://creativecommons.org/licenses/by/4.0/" target="_blank" rel="noreferrer">
					CC BY 4.0
				</a>. Its simplified lake outlines and state boundaries, along with the country areas, come
				from
				<a href="https://www.naturalearthdata.com/" target="_blank" rel="noreferrer">
					Natural Earth
				</a>, in the public domain.
			</li>
			<li>
				National transmission voltage levels, compiled from the operator, regulator and standards
				documents each entry cites.
			</li>
		</ul>
	</section>
</main>

<style>
	.credits {
		min-height: 100dvh;
		max-width: 780px;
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
	h2,
	h3 {
		font-family: var(--font-display);
		letter-spacing: 0;
	}

	h1 {
		margin: 0 0 18px;
		font-size: 34px;
	}

	h2 {
		margin: 30px 0 12px;
		font-size: 18px;
	}

	h3 {
		margin: 22px 0 8px;
		font-size: 15px;
	}

	p,
	li {
		font-size: 15px;
		line-height: 1.65;
	}

	ul {
		margin: 0;
		padding-left: 20px;
	}

	.citation {
		margin: 8px 0 12px;
		padding-left: 14px;
		border-left: 2px solid var(--line);
		color: var(--ink-dim);
	}

	a {
		color: var(--accent);
	}

	@media (max-width: 560px) {
		.credits {
			padding: 24px 16px 48px;
		}

		h1 {
			font-size: 28px;
		}
	}
</style>
