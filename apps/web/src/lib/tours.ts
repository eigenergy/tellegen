import type { TourStep } from '@tellegen/svelte';

const isMac = typeof navigator !== 'undefined' && /Mac|iPhone|iPad/.test(navigator.platform);
// A phone has no keyboard shortcut to mention.
const keyboard = typeof matchMedia !== 'undefined' && matchMedia('(pointer: fine)').matches;

/** The study workspace at `/`. Each step points at a control the library marks
 * with `data-tour`; a step whose control is not on screen is left out. */
export const WORKSPACE_TOUR: readonly TourStep[] = [
	{
		target: '[data-tour="case-menu"]',
		title: 'Choose a grid',
		body: 'Pick a power grid to study from this list, or open a file of your own.'
	},
	{
		target: '[data-tour="map"]',
		title: 'Read the map',
		body: 'Circles mark buses where equipment connects. Use the network key to read their colors.'
	},
	{
		target: '[data-tour="bus-lookup"]',
		title: 'Try a change',
		body: 'Click a circle or line on the map, or type its number here, to see what a change does.',
		placement: 'right'
	},
	{
		target: '[data-tour="calculation"]',
		title: 'Pick a calculation',
		body: 'Choose what the grid is solved for, such as the cheapest way to meet demand.',
		placement: 'right'
	},
	{
		// On a phone the Commands button lives in the menu.
		target: ['[data-tour="commands"]', '[data-tour="app-menu"]'],
		title: 'Find anything',
		body: keyboard
			? `Search every command, case and panel here, or press ${isMac ? '⌘K' : 'Ctrl K'}.`
			: 'Search every command, case and panel here.'
	}
];

/** The UAE power and water page. Its controls carry these `data-tour` names. The
 * place button sits at the bottom of the map, so its card goes above it; the
 * Water panel docks on the right, so the other cards prefer its left. */
export const UAE_TOUR: readonly TourStep[] = [
	{
		target: '[data-tour="place-data-center"]',
		title: 'Place a data center',
		body: 'Choose a substation where a new data center joins the UAE grid.',
		placement: 'top'
	},
	{
		target: '[data-tour="cooling-choices"]',
		title: 'Choose its cooling',
		body: 'Each way of cooling uses a different mix of water and power.',
		placement: 'left'
	},
	{
		target: '[data-tour="results"]',
		title: 'Read the results',
		body: 'These numbers show the water, power and cost the data center adds.',
		placement: 'left'
	},
	{
		target: '[data-tour="learn-more"]',
		title: 'Learn more',
		body: 'Open this to see how each number is worked out.'
	}
];

/** The Texas power and water page: the same controls as the UAE page. */
export const TEXAS_TOUR: readonly TourStep[] = UAE_TOUR.map((step, i) =>
	i === 0
		? { ...step, body: 'Choose a substation where a new data center joins the Texas7k grid.' }
		: step
);
