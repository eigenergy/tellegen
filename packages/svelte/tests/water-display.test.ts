import { render } from 'svelte/server';
import { describe, expect, it, vi } from 'vitest';
import WaterTooltip from '../src/lib/components/WaterTooltip.svelte';
import WaterDetails from '../src/lib/components/WaterDetails.svelte';
import WaterTimeline from '../src/lib/components/WaterTimeline.svelte';

const app = vi.hoisted(() => ({ activeWater: null as unknown, compactLayout: true }));
vi.mock('../src/lib/context.svelte.js', () => ({
	getAppState: () => app,
	getController: () => ({ water: { available: true } })
}));

// The disconnected junction's placeholder equals its elevation. Only the
// per-instant mask distinguishes it from a real zero pressure.
const instant = (time: number, head: number | null) => ({
	time,
	heads: [head ?? 20],
	flows: [0.01],
	solver: 'Gga',
	...(head === null ? { undefined_heads: [0] } : {})
});

function show(
	steps: ReturnType<typeof instant>[],
	index: number,
	duration: number,
	schedule = false
) {
	const node = { id: 'J', kind: 'junction', elevation: 20, demand: 0 };
	const kind = schedule ? 'schedule' : 'simulation';
	const run = { kind, steps, duration, status: 'done', events: [], notes: [] };
	app.activeWater = {
		tools: {},
		label: 'Test',
		network: { nodes: [node], links: [], duration, hydraulic_step: 45, pumps: ['B'] },
		coordsKind: 'geographic',
		selectedNode: node,
		simulationMethod: 'Gga',
		scheduleForm: {
			speeds: [],
			minPressure: 0,
			prices: 'Unit',
			bound: true,
			formulation: 'nc',
			tanksRecover: true
		},
		[kind]: run,
		shown: kind,
		run,
		runIndex: { nodes: new Map([['J', 0]]) },
		stepIndex: index,
		step: steps[index]
	};
}

describe('water display', () => {
	it('uses the same exact time in the slider, readout and inspector', () => {
		show([instant(0, 50), instant(45, 48), instant(59, 46)], 1, 59);
		const timeline = render(WaterTimeline).body;
		expect(timeline).toContain('aria-valuetext="Day 1 00:00:45 of 59 s"');
		expect(timeline).toContain('value="45"');
		expect(timeline).toContain('max="59"');
		const details = render(WaterDetails).body;
		expect(details).toContain('Head at Day 1 00:00:45');
		expect(details).toContain('59 s / 45 s');
	});

	it('breaks the trace at disconnection, retaining the valid range and the time of recovery', () => {
		show(
			[instant(0, 50), instant(45, null), instant(90, null), instant(135, 60), instant(180, 50)],
			1,
			180
		);
		const details = render(WaterDetails).body;
		expect(details.match(/>Undefined</g)).toHaveLength(2);
		expect(details).toMatch(/Pressure\s+30\.00 m – 40\.00 m/);
		expect(details).toContain('Gaps indicate undefined values');
		// A quarter and three quarters of the plot's width, with 2 px padding.
		expect(details).toContain('M2,41H61M179,3H238V41');
	});

	it('omits a fully undefined trace and disables scheduling for a steady state', () => {
		show([instant(0, null)], 0, 0);
		const details = render(WaterDetails).body;
		expect(details).not.toContain('<svg');
		expect(details).toContain('Pump scheduling requires a duration greater than zero');
		expect(details).toMatch(/<button[^>]*disabled[^>]*data-testid="water-schedule"/);
		const timeline = render(WaterTimeline).body;
		expect(timeline).toContain('aria-valuetext="Day 1 00:00 of 0 s"');
		expect(timeline).toMatch(/<input[^>]*disabled[^>]*data-testid="water-scrubber"/);
		expect(timeline).not.toMatch(/NaN|Infinity/);
	});

	it('holds the last scheduled value to the partial end of the horizon', () => {
		show([instant(0, 20), instant(45, 40)], 1, 60, true);
		const details = render(WaterDetails).body;
		expect(details).toContain('aria-label="Pressure over the schedule"');
		expect(details).toContain('M2,41H179V3H238');
	});
});

it('marks changed settings and names the denominator of the bound gap', () => {
	show([instant(0, 20)], 0, 900, true);
	const c = app.activeWater as {
		schedule: Record<string, unknown>;
		scheduleForm: { minPressure: number };
	};
	const summary = {
		cost: 10,
		bound: 3,
		prices: 'Unit',
		energy_kwh: 10,
		tanks: [],
		formulation: 'Nc',
		iterations: 3
	};
	Object.assign(c.schedule, { options: { ...c.scheduleForm }, schedule: summary });
	expect(render(WaterDetails).body).toContain('gap of 70% of the schedule energy');
	expect(render(WaterDetails).body).not.toContain('Options changed');
	c.scheduleForm.minPressure = 50;
	expect(render(WaterDetails).body).toContain('The last run used a 0 m pressure floor');
	c.scheduleForm.minPressure = 0;
	summary.bound = 12;
	const result = render(WaterDetails).body;
	expect(result).not.toContain('Options changed');
	expect(result).toContain('exceeds this schedule');
});

it('escapes file text in map and diagram tooltips', () => {
	const tooltip = {
		title: '<node & "J">',
		lines: ['<J>', '<curve>'],
		x: 0,
		y: 0,
		translate: '0 0'
	};
	const html = render(WaterTooltip, { props: { tooltip } }).body;
	expect(html).toContain('&lt;node &amp;');
	expect(html).not.toContain('<node');
	expect(html).toContain('&lt;J');
	expect(html).toContain('&lt;curve');
});
