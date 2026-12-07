import { test } from 'node:test';
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { encode } from 'uqr';

const { DEMO_URL, QUIET_ZONE, qrPath } = await import('../src/lib/demos/shared/qr.ts');

test('the closing slide code opens the live demo', () => {
	assert.equal(DEMO_URL, 'https://tellegen.dev/water-visible');
});

test('the code for the demo address is the same module for module', () => {
	const { data, size, version } = encode(DEMO_URL, { ecc: 'M', border: 0 });
	assert.equal(version, 3);
	assert.equal(size, 29);
	const rows = data.map((row) => row.map((dark) => (dark ? '1' : '0')).join('')).join('\n');
	// Recorded when the slide was made, and decoded from a screenshot with jsQR to exactly
	// DEMO_URL. A change here means the printed code changed: decode it again.
	assert.equal(
		createHash('sha256').update(rows).digest('hex'),
		'8a4c98d4c899088478f126fd25650029d255bfeb3351f0c77bb1f914cd3d8161'
	);
});

test('the drawing has a four-module margin and draws every dark module once', () => {
	const { data } = encode(DEMO_URL, { ecc: 'M', border: 0 });
	const { size, d } = qrPath(DEMO_URL);
	assert.equal(QUIET_ZONE, 4);
	assert.equal(size, data.length + 8);
	let area = 0;
	for (const [, w] of d.matchAll(/M\d+ \d+h(\d+)/g)) area += Number(w);
	assert.equal(area, data.flat().filter(Boolean).length);
	const xs = [...d.matchAll(/M(\d+) (\d+)/g)].flatMap((m) => [Number(m[1]), Number(m[2])]);
	assert.equal(Math.min(...xs), QUIET_ZONE);
});
