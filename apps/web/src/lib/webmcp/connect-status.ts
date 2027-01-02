/**
 * What the Agent panel's Connect tab says about agent tools in this browser,
 * and what to do in each case. The panel and the table in docs/src/webmcp.md
 * both come from CONNECT_STATUSES (scripts/webmcp-docs.mjs writes the table).
 */
import type { WebMcpBrowserState } from './browser-support.js';

export type ConnectStatusId =
	'loading' | 'connected' | 'off' | 'update' | 'unsupported' | 'blocked' | 'error';

export const CONNECT_STATUSES: readonly {
	id: ConnectStatusId;
	/** The status line. `{browser}` and `{version}` are filled in for `update`. */
	label: string;
	/** What to do, shown under the status line. Empty when there is nothing to do. */
	next: string;
	/** A longer version for the docs table. */
	docs: string;
}[] = [
	{
		id: 'loading',
		label: 'Loading…',
		next: '',
		docs: 'Wait. It changes within a few seconds.'
	},
	{
		id: 'connected',
		label: 'Tools ready',
		next: 'Select this tab in your WebMCP client. Ask it to list Tellegen tools.',
		docs: 'The page has registered tools. Select this tab in a WebMCP client and ask it to list the Tellegen tools. The page cannot tell whether a client is connected.'
	},
	{
		id: 'off',
		label: 'WebMCP unavailable here',
		next: 'Keep working here, or open this address in a new tab. If the setting exists, enable WebMCP and relaunch.',
		docs: 'This page cannot register tools. You can continue without an agent. To try WebMCP, open the address shown and look for the testing flag. If present, enable it and relaunch.'
	},
	{
		id: 'update',
		label: 'Needs {browser} {version}+',
		next: 'Continue without an agent, or update your browser to try WebMCP.',
		docs: 'Update the browser to the version named.'
	},
	{
		id: 'unsupported',
		label: 'Not available in this browser',
		next: 'Continue without an agent, or open this page in a desktop browser with WebMCP.',
		docs: 'Continue using the workspace here. For agent tools, try a desktop browser that exposes WebMCP.'
	},
	{
		id: 'blocked',
		label: 'WebMCP access blocked',
		next: 'Continue without an agent, or check site permissions in your browser.',
		docs: 'The browser blocked page tools. Keep working here or check site permissions.'
	},
	{
		id: 'error',
		label: 'Tools failed to load',
		next: 'Check Details. Save your work before reloading.',
		docs: 'Check **Details** and save your work before reloading.'
	}
];

export interface ConnectStatus {
	id: ConnectStatusId;
	label: string;
	next: string;
	/** The flag address to copy, for `off`. */
	flagUrl?: string;
}

/** The status for the page's current state. `browser` is null until it is checked. */
export function connectStatus(state: {
	supported: boolean;
	registrationError: string | null;
	browser: WebMcpBrowserState | null;
}): ConnectStatus {
	const { supported, registrationError, browser } = state;
	const row = (id: ConnectStatusId) => CONNECT_STATUSES.find((status) => status.id === id)!;
	const plain = (id: ConnectStatusId): ConnectStatus => {
		const { label, next } = row(id);
		return { id, label, next };
	};
	if (registrationError) return plain('error');
	if (supported) return plain('connected');
	if (!browser || browser.kind === 'ready') return plain('loading');
	if (browser.kind === 'blocked') return plain('blocked');
	if (browser.kind === 'update' || browser.kind === 'legacy') {
		const name = browser.brand === 'Chromium' ? 'this browser' : browser.brand;
		const { label, next } = row('update');
		return {
			id: 'update',
			label: label.replace('{browser}', name).replace('{version}', String(browser.minVersion)),
			next
		};
	}
	if (browser.kind === 'flag') return { ...plain('off'), flagUrl: browser.flagUrl };
	return plain('unsupported');
}

/**
 * Tools the page registers only in some states, with the reason an agent does
 * not see one. `registered` is the list of tool names the tab offers now.
 */
export const CONDITIONAL_TOOLS: readonly { name: string; reason: string }[] = [
	{ name: 'simulate_dynamics', reason: 'Dynamics is off in Settings' },
	// One row for both time simulation tools.
	{
		name: 'simulate_distribution_time',
		reason: 'Time simulation needs Experimental features in Settings'
	},
	// One row for the five water network tools, which come and go together.
	{
		name: 'inspect_water_network',
		reason: 'Water tools need Experimental features in Settings and a build with the water engine'
	},
	{
		name: 'propose_capacity_plan',
		reason: 'Needs read access and a solved DC OPF on the live case'
	}
];

export function unavailableTools(registered: readonly string[]) {
	return CONDITIONAL_TOOLS.filter((tool) => !registered.includes(tool.name));
}
