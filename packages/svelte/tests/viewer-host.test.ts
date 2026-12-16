import { render } from 'svelte/server';
import { describe, expect, it, vi } from 'vitest';
import TellegenViewer from '../src/lib/TellegenViewer.svelte';
import * as context from '../src/lib/context.svelte.js';
import { ownsFileDrop } from '../src/lib/drop-target.js';

describe('embedded viewers', () => {
	it('forwards the configured water assets and action observers to the provider', () => {
		const options = {
			waterWasmUrl: '/solver.wasm',
			waterExamples: [
				{ id: 'hill', label: 'Hill', region: 'Water', url: '/hill.inp', fileName: 'hill.inp' }
			],
			onAction: vi.fn(),
			onFileImport: vi.fn()
		};
		const config = vi.spyOn(context, 'resolveTellegenUiConfig');
		try {
			expect(render(TellegenViewer, { props: options }).body).toContain('class="tellegen"');
			expect(config).toHaveBeenCalledWith(expect.objectContaining(options));
		} finally {
			config.mockRestore();
		}
	});

	it('routes nested and sibling drops to one viewer and leaves other hosts alone', () => {
		class Target {
			constructor(readonly viewer = false) {}
			classList = { contains: (name: string) => this.viewer && name === 'tellegen' };
			get ownerDocument() {
				return doc;
			}
		}
		const left = new Target(true);
		const right = new Target(true);
		const roots = [left, right];
		const doc = { body: new Target(), querySelectorAll: () => roots };
		function accepts(host: Target | null, ...path: Target[]) {
			const event = { target: path[0], composedPath: () => path };
			return ownsFileDrop(event as unknown as DragEvent, host as unknown as HTMLElement | null);
		}
		vi.stubGlobal('Element', Target);
		try {
			const child = new Target();
			expect(accepts(left, child, left, doc.body)).toBe(true);
			expect(accepts(right, child, left, doc.body)).toBe(false);
			expect(accepts(right, child, left, right, doc.body)).toBe(false);
			expect(accepts(left, child, doc.body)).toBe(false);
			expect(accepts(left, doc.body)).toBe(false);
			expect(accepts(null, doc.body)).toBe(false);
			roots.pop();
			expect(accepts(left, doc.body)).toBe(true);
			expect(accepts(left, child, doc.body)).toBe(false);
		} finally {
			vi.unstubAllGlobals();
		}
	});
});
