import adapter from '@sveltejs/adapter-static';
import { vitePreprocess } from '@sveltejs/vite-plugin-svelte';
import { sveltekit } from '@sveltejs/kit/vite';
import { createHash } from 'node:crypto';
import { existsSync, readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { dirname, join } from 'node:path';
import { defineConfig, searchForWorkspaceRoot, type Plugin } from 'vite';

const configDir = fileURLToPath(new URL('.', import.meta.url));
// Hash just the pre-paint script. SvelteKit hashes its own bootstrap separately.
const themeScript = readFileSync(join(configDir, 'src/app.html'), 'utf8').match(
	/<script id="initial-theme">([\s\S]*?)<\/script>/
)?.[1];
if (!themeScript) throw new Error('Missing initial theme script');
const themeHash = createHash('sha256').update(themeScript.replace(/\r\n?/g, '\n')).digest('base64');

const experimentalAcOpfAsset = fileURLToPath(
	new URL('../../target/experimental-acopf/tellegen_acopf_wasi.wasm', import.meta.url)
);

function experimentalAcOpf(): Plugin {
	return {
		name: 'tellegen-experimental-acopf',
		buildStart() {
			for (const name of acOpfFiles) {
				if (!existsSync(join(dirname(experimentalAcOpfAsset), name))) {
					this.error(`AC OPF asset ${name} is missing; run \`npm run wasm:acopf\` first`);
				}
			}
		},
		configureServer(server) {
			server.middlewares.use((req, res, next) => {
				const name = req.url?.split('?')[0]?.replace(/^\/experimental-acopf\//, '');
				if (!req.url?.startsWith('/experimental-acopf/') || !acOpfFiles.includes(name ?? ''))
					return next();
				res.setHeader(
					'Content-Type',
					name!.endsWith('.wasm')
						? 'application/wasm'
						: name!.endsWith('.json')
							? 'application/json'
							: 'text/plain; charset=utf-8'
				);
				res.end(readFileSync(join(dirname(experimentalAcOpfAsset), name!)));
			});
		},
		generateBundle() {
			for (const name of acOpfFiles) {
				this.emitFile({
					type: 'asset',
					fileName: `experimental-acopf/${name}`,
					source: readFileSync(join(dirname(experimentalAcOpfAsset), name))
				});
			}
		}
	};
}

const acOpfFiles = [
	'tellegen_acopf_wasi.wasm',
	'POUNCE-EPL-2.0.txt',
	'POUNCE-NOTICE.txt',
	'POUNCE-SOURCE.json'
];

const experimentalWaterDir = fileURLToPath(
	new URL('../../target/experimental-water/', import.meta.url)
);
const waterFiles = [
	'tellegen_water_wasi.wasm',
	'POUNCE-EPL-2.0.txt',
	'POUNCE-NOTICE.txt',
	'POUNCE-SOURCE.json'
];

/** Emit the optional water worker together with its licence and source
 * manifest. The deployment image opts in. Embedded hosts choose their URL. */
function experimentalWater(): Plugin {
	const emit = process.env.TELLEGEN_WATER_ASSET === '1';
	// The app offers water only where the asset is served: name it for the
	// dev server and an emitting build, and leave a plain build without one
	// (an enabled Experimental toggle would lead to an engine that cannot
	// load). An explicit PUBLIC_TELLEGEN_WATER_WASM_URL always wins.
	if (emit || !process.argv.includes('build')) {
		process.env.PUBLIC_TELLEGEN_WATER_WASM_URL ||= '/experimental-water/tellegen_water_wasi.wasm';
	}
	return {
		name: 'tellegen-experimental-water',
		buildStart() {
			if (!emit) return;
			for (const name of waterFiles) {
				if (!existsSync(join(experimentalWaterDir, name))) {
					this.error(`water asset ${name} is missing; run \`npm run wasm:water\` first`);
				}
			}
		},
		configureServer(server) {
			server.middlewares.use((req, res, next) => {
				if (!req.url?.startsWith('/experimental-water/')) return next();
				const name = req.url.split('?')[0]!.replace(/^\/experimental-water\//, '');
				const file = join(experimentalWaterDir, name);
				if (!waterFiles.includes(name) || !existsSync(file)) return next();
				res.setHeader(
					'Content-Type',
					name.endsWith('.wasm')
						? 'application/wasm'
						: name.endsWith('.json')
							? 'application/json'
							: 'text/plain; charset=utf-8'
				);
				res.end(readFileSync(file));
			});
		},
		generateBundle() {
			if (!emit) return;
			for (const name of waterFiles) {
				this.emitFile({
					type: 'asset',
					fileName: `experimental-water/${name}`,
					source: readFileSync(join(experimentalWaterDir, name))
				});
			}
		}
	};
}

export default defineConfig({
	plugins: [
		sveltekit({
			preprocess: vitePreprocess(),
			adapter: adapter({ fallback: '200.html', precompress: true }),
			// The policy travels with the build. `deploy/Caddyfile` is a sample that
			// CI never copies, so a policy that lives only there protects nothing.
			// Hash mode works with a prerendered static build: kit hashes its own
			// inline bootstrap, so `script-src` needs no `unsafe-inline`.
			csp: {
				mode: 'hash',
				directives: {
					'default-src': ['self'],
					'base-uri': ['self'],
					'object-src': ['none'],
					'frame-ancestors': ['none'],
					'form-action': ['self'],
					// The engine is wasm, which needs `wasm-unsafe-eval`. That allows
					// wasm compilation only. Never widen it to `unsafe-eval`.
					'script-src': ['self', 'wasm-unsafe-eval', `sha256-${themeHash}`],
					// Svelte and maplibre both write inline style attributes.
					'style-src': ['self', 'unsafe-inline'],
					// Basemap: CARTO leads when the build has PUBLIC_CARTO_BASEMAP_KEY and
					// OpenFreeMap otherwise, each the other's fallback. Style, vector tiles,
					// glyphs and sprites all come over fetch, so connect-src carries both
					// hosts; img-src lists both for any image the styles may request.
					'img-src': [
						'self',
						'data:',
						'blob:',
						'https://tiles.openfreemap.org',
						'https://*.cartocdn.com'
					],
					'connect-src': [
						'self',
						'https://tiles.openfreemap.org',
						'https://*.cartocdn.com',
						// Usage counts go straight to Umami Cloud's collection address from this
						// site's own code (@tellegen/analytics); no script loads from a third party.
						'https://gateway.umami.is'
					],
					// The engine worker and maplibre's workers load from blob URLs.
					'worker-src': ['self', 'blob:'],
					'child-src': ['self', 'blob:'],
					'font-src': ['self'],
					'upgrade-insecure-requests': true
				}
			}
		}),
		experimentalAcOpf(),
		experimentalWater()
	],
	build: {
		// Fonts stay files: the CSP's font-src allows this origin only, and a font
		// inlined as a data: URL would be blocked.
		assetsInlineLimit: (file) => (/\.(woff2?|ttf|otf)$/.test(file) ? false : undefined),
		// The map is loaded on the client only, but deck.gl/luma.gl are a large
		// coupled WebGL stack. Keep them together so Rolldown does not split
		// circular luma.gl modules across chunks, and set the warning threshold
		// for this known async vendor chunk.
		chunkSizeWarningLimit: 1200,
		rolldownOptions: {
			output: {
				// Kit 3 sets its own codeSplitting groups, which disables manualChunks.
				codeSplitting: {
					groups: [
						{ name: 'deck-vendor', test: /\/node_modules\/@(deck|luma|math|probe)\.gl\// },
						{ name: 'map-vendor', test: /\/node_modules\/maplibre-gl\// }
					]
				}
			}
		}
	},
	server: {
		fs: {
			allow: [searchForWorkspaceRoot(configDir)]
		},
		proxy: {
			'/api': process.env.TELLEGEN_API_ORIGIN ?? 'http://localhost:8000'
		}
	}
});
