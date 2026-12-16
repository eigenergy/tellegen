import { createHash } from 'node:crypto';
import { existsSync, readdirSync, readFileSync, statSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { dirname, join, relative } from 'node:path';

const scriptDir = dirname(fileURLToPath(import.meta.url));
const buildDir = join(scriptDir, '..', 'build');
const appDir = join(buildDir, '_app');
const indexPath = join(buildDir, 'index.html');
const fallbackPath = join(buildDir, '200.html');

function fail(message) {
	console.error(`build smoke failed: ${message}`);
	process.exit(1);
}

function read(path) {
	if (!existsSync(path)) fail(`${relative(buildDir, path)} is missing`);
	return readFileSync(path, 'utf8');
}

function walk(dir, files = []) {
	for (const entry of readdirSync(dir)) {
		const path = join(dir, entry);
		if (statSync(path).isDirectory()) walk(path, files);
		else files.push(path);
	}
	return files;
}

function svelteKitIds(text) {
	return [...text.matchAll(/__sveltekit_[A-Za-z0-9_$]+/g)].map((match) => match[0]);
}

if (!existsSync(buildDir)) fail('build directory is missing');
if (!existsSync(appDir)) fail('_app directory is missing');

const htmlFiles = [fallbackPath, ...(existsSync(indexPath) ? [indexPath] : [])];
const html = htmlFiles.map(read);
// Kit 3's bootstrap hands its id to the runtime as `kit.init(<id>)`; chunks no longer name it.
for (const [index, text] of html.entries()) {
	const name = relative(buildDir, htmlFiles[index]);
	const ids = new Set(svelteKitIds(text));
	if (ids.size !== 1)
		fail(`${name}: expected one SvelteKit bootstrap id, found ${[...ids].join(', ')}`);
	const [id] = ids;
	const inits = [...text.matchAll(/kit\.init\(([^)]*)\)/g)].map((match) => match[1].trim());
	if (!inits.length || inits.some((arg) => arg !== id))
		fail(`${name}: expected only kit.init(${id}), found ${inits.join(', ') || 'no call'}`);
}
const htmlIds = new Set(html.flatMap(svelteKitIds));
if (htmlIds.size !== 1)
	fail(`expected one SvelteKit bootstrap id, found ${[...htmlIds].join(', ')}`);
const [bootstrapId] = htmlIds;

function checkReactor(kind) {
	const dir = join(buildDir, 'experimental-' + kind);
	const name = 'tellegen_' + kind + '_wasi.wasm';
	for (const entry of [name, 'POUNCE-EPL-2.0.txt', 'POUNCE-NOTICE.txt', 'POUNCE-SOURCE.json']) {
		const path = join(dir, entry);
		if (!existsSync(path) || !statSync(path).size)
			fail(kind + ' asset is missing or empty, ' + entry);
	}
	const bytes = readFileSync(join(dir, name));
	if (!WebAssembly.validate(bytes)) fail(kind + ' asset is invalid WebAssembly');
	const source = JSON.parse(read(join(dir, 'POUNCE-SOURCE.json')));
	if (
		createHash('sha256').update(bytes).digest('hex') !== source.artifact_sha256 ||
		bytes.length !== source.artifact_bytes ||
		source.abi !== 'tellegen-' + kind + '-wasi/1' ||
		source.license !== 'EPL-2.0' ||
		!source.crates?.length
	)
		fail(kind + ' worker and source manifest disagree');
	const revision = process.env.TELLEGEN_SOURCE_REVISION;
	if (
		revision &&
		(source.development_only !== false ||
			source.tellegen_source !== 'https://github.com/eigenergy/tellegen/tree/' + revision)
	)
		fail(kind + ' worker does not identify the deployed source');
}

checkReactor('acopf');
const water =
	process.env.TELLEGEN_WATER_ASSET === '1' || existsSync(join(buildDir, 'experimental-water'));
if (water) checkReactor('water');

// The service worker must use this release's HTML, solver and example hashes.
// Vite emits two copies of the same engine. Offline they share one cache entry.
const offline = read(join(buildDir, 'service-worker.js'));
const { version } = JSON.parse(read(join(appDir, 'version.json')));
if (!version || !offline.includes(version)) fail('worker and page versions differ');
const engines = walk(appDir).filter((file) => /tellegen_bg[.-][\w-]+\.wasm$/.test(file));
if (engines.length !== 2 || !readFileSync(engines[0]).equals(readFileSync(engines[1]))) {
	fail('expected matching page and worker engines');
}
const worker = walk(appDir).find((file) => /[/\\]worker-[\w-]+\.js$/.test(file));
if (!worker) fail('missing dedicated engine worker');
for (const file of [
	indexPath,
	...engines,
	join(buildDir, 'experimental-acopf', 'tellegen_acopf_wasi.wasm'),
	...(water ? [join(buildDir, 'experimental-water', 'tellegen_water_wasi.wasm')] : []),
	join(buildDir, 'examples/water/townsville.inp.gz'),
	join(buildDir, 'examples/four-wire.bmopf.json')
]) {
	const digest = createHash('sha256').update(readFileSync(file)).digest('base64');
	if (!offline.includes(digest)) fail('offline integrity mismatch for ' + relative(buildDir, file));
	if (file === engines[0] && !read(worker).includes('sha256-' + digest))
		fail('engine worker and offline installer must request the same pinned bytes');
}

for (const file of walk(appDir).filter((path) => path.endsWith('.js'))) {
	for (const id of svelteKitIds(read(file))) {
		if (id !== bootstrapId) fail(`runtime chunk references stale SvelteKit id ${id}`);
	}
}

const assetRefs = html
	.flatMap((text) => [...text.matchAll(/(?:href|src)="([^"]+)"|import\("([^"]+)"\)/g)])
	.map((match) => match[1] ?? match[2])
	.filter((ref) => ref && !/^[a-z]+:\/\//i.test(ref))
	.map((ref) => ref.replace(/^\.\//, '').replace(/^\//, ''));

for (const ref of assetRefs) {
	if (!ref.startsWith('_app/')) continue;
	const [path] = ref.split(/[?#]/);
	if (!existsSync(join(buildDir, path))) fail(`referenced asset is missing: ${path}`);
}

// The Content-Security-Policy is hash mode (see vite.config.ts): script-src
// carries no 'unsafe-inline', so every inline script must appear in the policy
// as its own sha256. SvelteKit hashes the bootstrap it emits, but a bundler is
// free to inject an inline script of its own that kit never saw — and that
// failure is invisible to every other check here. The page builds, the assets
// all exist, and the browser silently refuses to run the app. Recompute the
// digests and require each one to be listed.
for (const [index, text] of html.entries()) {
	const name = relative(buildDir, htmlFiles[index]);
	const policy = text.match(
		/<meta\s+http-equiv="content-security-policy"\s+content="([^"]*)"/i
	)?.[1];
	if (!policy) fail(`${name} has no content-security-policy meta tag`);
	for (const [, attributes, body] of text.matchAll(/<script([^>]*)>([\s\S]*?)<\/script>/gi)) {
		if (/\bsrc=/.test(attributes) || !body.trim()) continue;
		const digest = createHash('sha256').update(body, 'utf8').digest('base64');
		if (!policy.includes(`sha256-${digest}`))
			fail(`${name} has an inline script missing from the CSP hash list`);
	}
}

console.log(`build smoke passed: ${bootstrapId}`);
