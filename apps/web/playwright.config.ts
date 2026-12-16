import { defineConfig, devices } from '@playwright/test';

const previewPort = Number(process.env.TELLEGEN_PREVIEW_PORT ?? 4173);
if (!Number.isInteger(previewPort) || previewPort < 1 || previewPort > 65535) {
	throw new Error('TELLEGEN_PREVIEW_PORT must be an integer from 1 to 65535');
}
const previewUrl = `http://127.0.0.1:${previewPort}`;
const mcPreviewPort = Number(process.env.TELLEGEN_MC_PREVIEW_PORT ?? previewPort + 1);
if (
	!Number.isInteger(mcPreviewPort) ||
	mcPreviewPort < 1 ||
	mcPreviewPort > 65535 ||
	mcPreviewPort === previewPort
) {
	throw new Error('TELLEGEN_MC_PREVIEW_PORT must be a distinct port from 1 to 65535');
}
// The app again, served by the dev server with a CARTO key, so the map
// background spec can check the keyed basemap order. The preview build has
// no key.
const keyedPort = Number(process.env.TELLEGEN_KEYED_PORT ?? previewPort + 2);
if (
	!Number.isInteger(keyedPort) ||
	keyedPort < 1 ||
	keyedPort > 65535 ||
	keyedPort === previewPort ||
	keyedPort === mcPreviewPort
) {
	throw new Error('TELLEGEN_KEYED_PORT must be a distinct port from 1 to 65535');
}

// The first-visit tour would cover the page in every spec, so each origin the specs
// open starts with tours turned off. tour.spec.ts clears this to test the tour itself.
const toursOff = {
	cookies: [],
	origins: [previewPort, mcPreviewPort, keyedPort].map((port) => ({
		origin: `http://127.0.0.1:${port}`,
		localStorage: [{ name: 'tellegen.tours', value: 'off' }]
	}))
};

export default defineConfig({
	testDir: './tests',
	timeout: 60_000,
	expect: { timeout: 15_000 },
	use: {
		baseURL: previewUrl,
		// Most specs mock requests. Opt into the real worker in offline.spec.ts.
		serviceWorkers: 'block',
		trace: 'retain-on-failure',
		storageState: toursOff,
		viewport: { width: 1280, height: 800 }
	},
	webServer: [
		{
			command: `npm run preview -- --host 127.0.0.1 --port ${previewPort} --strictPort`,
			url: previewUrl,
			reuseExistingServer: !process.env.CI,
			timeout: 120_000
		},
		{
			command: `npx vite --config tests/mc-pf-vite.config.ts --host 127.0.0.1 --port ${mcPreviewPort} --strictPort`,
			url: `http://127.0.0.1:${mcPreviewPort}`,
			reuseExistingServer: !process.env.CI,
			timeout: 120_000
		},
		{
			command: `npx vite dev --host 127.0.0.1 --port ${keyedPort} --strictPort`,
			env: { PUBLIC_CARTO_BASEMAP_KEY: 'e2e-key' },
			url: `http://127.0.0.1:${keyedPort}`,
			reuseExistingServer: !process.env.CI,
			timeout: 120_000
		}
	],
	projects: [
		{
			name: 'chromium',
			use: { ...devices['Desktop Chrome'] }
		}
	]
});
