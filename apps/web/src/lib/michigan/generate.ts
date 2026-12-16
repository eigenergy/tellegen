import { generateSynthetic } from '@tellegen/engine';
import { exampleIntegrity, publicRequest } from '../public-cache.js';
import type { Generated } from './geography.js';
import { defaultSeed, michiganRequest } from './request.js';

declare const __TELLEGEN_MICHIGAN__: string | null;

export async function generateMichigan(
	seed: number,
	first: boolean,
	signal: AbortSignal
): Promise<Generated> {
	const path = __TELLEGEN_MICHIGAN__;
	const integrity = first && seed === defaultSeed && path && exampleIntegrity(path);
	if (path && integrity) {
		try {
			const response = await fetch(publicRequest(path, integrity), { signal });
			if (response.ok) {
				const { ingest, report, solution }: Omit<Generated, 'moduleJson'> = await response.json();
				if (report.provenance.seed === seed && ingest.module_json)
					return { ingest, report, solution, moduleJson: ingest.module_json };
			}
		} catch {
			// A missing or stale preset must not prevent local generation.
			signal.throwIfAborted();
		}
	}
	return generateSynthetic(michiganRequest(seed), { signal });
}
