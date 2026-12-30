import type { Component } from 'svelte';
import Part from './Part.svelte';

type Render = (internals: unknown, props: Record<string, unknown>) => unknown;

/** A component module for `vi.mock` whose default export renders `Part` as `name`. */
export function part(name: string): { default: Component } {
	const render = Part as unknown as Render;
	const named: Render = (internals, props) => render(internals, { ...props, part: name });
	return { default: named as unknown as Component };
}

/** The parts a rendered body shows, in order. */
export const parts = (body: string): string[] =>
	[...body.matchAll(/<i data-part="([^"]+)"/g)].map((match) => match[1]);

/** The props a part was given turned off, or null when the body does not show it. */
export const offProps = (body: string, name: string): string[] | null => {
	const match = body.match(new RegExp(`<i data-part="${name}"(?: data-off="([^"]*)")?`));
	return match ? (match[1]?.split(' ') ?? []) : null;
};
