import { createRawSnippet } from 'svelte';
import { render } from 'svelte/server';
import { describe, expect, it, vi } from 'vitest';
import PanelCard from '../src/lib/components/PanelCard.svelte';
import { PanelLayout, type PanelRegistration } from '../src/lib/panels.svelte.js';

const state = vi.hoisted(() => ({ layout: null as unknown }));
vi.mock('../src/lib/panels.svelte.js', async (original) => ({
	...(await original<typeof import('../src/lib/panels.svelte.js')>()),
	getPanelLayout: () => state.layout
}));

function panel(fitContent?: boolean): PanelRegistration {
	return {
		id: 'region',
		title: 'Region',
		side: 'left',
		order: 0,
		width: 320,
		open: true,
		setOpen: () => {},
		children: createRawSnippet(() => ({ render: () => '<p>Body</p>' })),
		fitContent
	};
}

/** The classes on the panel's frame. */
function frame(registration: PanelRegistration, floating: boolean): string[] {
	const layout = new PanelLayout();
	layout.register(registration);
	layout.placements.region = { x: 40, y: 80, width: 320, height: 480, position: 'floating' };
	state.layout = layout;
	const { body } = render(PanelCard, { props: { panel: registration, floating } });
	return body.match(/<aside[^>]*class="([^"]*)"/)![1].split(/\s+/);
}

describe('PanelFrame fitContent', () => {
	it('caps a floating panel at its content when asked', () => {
		expect(frame(panel(true), true)).toContain('fit-content');
	});

	it('keeps the stored height by default and leaves docked panels alone', () => {
		expect(frame(panel(), true)).not.toContain('fit-content');
		expect(frame(panel(true), false)).not.toContain('fit-content');
		expect(frame(panel(true), false)).toContain('panel-frame');
	});
});
