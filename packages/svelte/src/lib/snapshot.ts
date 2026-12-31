import type { Network } from '@tellegen/engine';

// Only request compact variants when we can verify the exact hosted module.
export const compactProfile = 'profile=tellegen-snapshot-v1';
export const routeProfile = 'profile=tellegen-routes-v1';
export const compactRouteProfile = 'profile=tellegen-routes-v2';

// Same bound as a portable study. The wire format has exactly two operations,
// never recursive references or server-controlled allocation sizes.
const maxBytes = 512 * 1024 * 1024;
const malformed = () => new Error('Invalid compact server snapshot');

function utf8(text: unknown, budget: number): Uint8Array<ArrayBuffer> {
	// TextEncoder replaces unpaired surrogates, which would invalidate byte identity.
	if (typeof text !== 'string' || text.length > budget || /[\ud800-\udfff]/u.test(text))
		throw malformed();
	const bytes = new TextEncoder().encode(text);
	if (bytes.length > budget) throw malformed();
	return bytes;
}

async function verify(bytes: Uint8Array<ArrayBuffer>, id: unknown) {
	const hash = await crypto.subtle.digest('SHA-256', bytes);
	const hex = Array.from(new Uint8Array(hash), (b) => b.toString(16).padStart(2, '0')).join('');
	if (id !== 'sha256:' + hex) throw new Error('Server case changed; reload before saving');
}

// Alternate untouched source text with indices into the displayed branch paths.
// Each path can be referenced once. The server leaves noncanonical text literal.
export async function expandRoutes(network: Network, wire: unknown, compact: boolean) {
	if (!wire || typeof wire !== 'object') throw malformed();
	const { id, pieces } = wire as Record<string, unknown>;
	const branches = network.branches;
	if (
		!Array.isArray(pieces) ||
		pieces.length < 3 ||
		pieces.length % 2 === 0 ||
		pieces.length > branches.length * 2 + 1
	)
		throw malformed();
	let previous = -1;
	let remaining = maxBytes;
	const parts = pieces.map((piece, i) => {
		if (i % 2 === 0) {
			if (typeof piece !== 'string' || piece.length > remaining) throw malformed();
			remaining -= piece.length;
			return piece;
		}
		if (!Number.isInteger(piece) || piece <= previous || piece >= branches.length)
			throw malformed();
		previous = piece;
		const path = branches[piece].path;
		// Check a lower bound before allocating the array. Even {"x":0,"y":0}
		// plus a separator takes 14 bytes in compact JSON.
		if (path.length < 3 || path.length * (compact ? 14 : 64) > remaining) throw malformed();
		const points = path.map(([x, y]) => ({ x, y }));
		const text = compact
			? JSON.stringify(points)
			: JSON.stringify(points, null, 2).replaceAll('\n', '\n          ');
		remaining -= text.length;
		if (remaining < 0) throw malformed();
		return text;
	});
	const source = parts.join('');
	await verify(utf8(source, maxBytes), id);
	return source;
}

// Use UTF-8 byte ranges. Parsing and re-serializing the module would change
// number tokens, whitespace and consequently the identity of a saved study.
async function nested(source: Uint8Array, part: unknown, budget: number) {
	if (!part || typeof part !== 'object') throw malformed();
	const { start, end, head, tail, id } = part as Record<string, unknown>;
	if (
		typeof start !== 'number' ||
		!Number.isInteger(start) ||
		start < 0 ||
		typeof end !== 'number' ||
		!Number.isInteger(end) ||
		end > source.length ||
		end <= start ||
		source[start] !== 123 ||
		source[end - 1] !== 125
	)
		throw malformed();
	const available = budget - (end - start);
	const prefix = utf8(head, available);
	const suffix = utf8(tail, available - prefix.length);
	let size = prefix.length + end - start + suffix.length;
	for (let i = start; i < end; i++) if (source[i] === 10) size += 2;
	if (size > budget) throw malformed();
	const result = new Uint8Array(size);
	result.set(prefix);
	let j = prefix.length;
	for (let i = start; i < end; i++) {
		result[j++] = source[i];
		if (source[i] === 10) {
			result[j++] = 32;
			result[j++] = 32;
		}
	}
	result.set(suffix, j);
	await verify(result, id);
	return result;
}

export async function expandSnapshot(base: string | undefined, wire: unknown) {
	if (!base || !wire || typeof wire !== 'object' || 'base_input' in wire) throw malformed();
	const { base_id, input, solution, view, display_solution } = wire as Record<string, unknown>;
	const source = utf8(base, maxBytes);
	await verify(source, base_id);
	const instance = await nested(source, input, maxBytes - source.length);
	const solved = await nested(instance, solution, maxBytes - source.length - instance.length);
	const decoder = new TextDecoder('utf-8', { fatal: true, ignoreBOM: true });
	return {
		base_input: base,
		input: decoder.decode(instance),
		solution: decoder.decode(solved),
		view,
		display_solution
	};
}
