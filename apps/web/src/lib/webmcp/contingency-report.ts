import type {
	ContingencyDetail,
	ContingencyEquipment,
	ContingencyInspection,
	ContingencyOperatingPoint,
	ContingencyResult
} from '@tellegen/engine';
import {
	DEFAULT_OUTPUT_BUDGET,
	TellegenToolError,
	type ContingencyInput,
	type ToolPayload
} from '@tellegen/webmcp';

type Screen = Extract<ContingencyInput, { action: 'screen' }>;
type Detail = Extract<ContingencyInput, { action: 'detail' }>;

function context(input: ContingencyInput, info: ContingencyInspection) {
	return {
		case_id: input.case_id,
		revision: input.expected_revision,
		deck_revision: input.deck_revision ?? null,
		mode: input.mode,
		scope: info.scope,
		notes: info.notes.length + info.preparation.notes.length + info.diagnostics.length
	};
}

function page(input: ContingencyInput, base: ToolPayload, rows: ToolPayload[]): ToolPayload {
	if (input.offset > rows.length)
		throw new TellegenToolError('INVALID_INPUT', 'The offset exceeds the matching rows.');
	const result = (count: number): ToolPayload => {
		const end = input.offset + count;
		return {
			...base,
			matched: rows.length,
			rows: rows.slice(input.offset, end),
			next_offset: end < rows.length ? end : null
		};
	};
	for (let n = Math.min(input.limit, rows.length - input.offset); n >= 0; n--) {
		if (n === 0 && input.offset < rows.length) break;
		const data = result(n);
		if (JSON.stringify({ ok: true, data }).length <= DEFAULT_OUTPUT_BUDGET) return data;
	}
	throw new TellegenToolError(
		'OUTPUT_TOO_LARGE',
		'This row exceeds the agent response limit. Inspect the local results.'
	);
}

// Only numeric source identifiers leave the page. Labels, UIDs, deck comments
// and parser diagnostics may contain arbitrary text from a local file.
function location(e: ContingencyEquipment | undefined): ToolPayload {
	if (!e) return {};
	return {
		source_row: e.source_row,
		from_bus: e.from_bus,
		to_bus: e.to_bus,
		...(e.winding === undefined ? {} : { winding: e.winding }),
		...(e.switch_row === undefined ? {} : { switch_row: e.switch_row })
	};
}

export function ranked(input: Screen, info: ContingencyInspection, result: ContingencyResult) {
	const { report, coverage } = result;
	const lines = new Map(info.equipment.map((e) => [e.branch, e]));
	const voltage = report.basis === 'ac' ? report.voltage_violations : [];
	const interfaces = report.interface_violations ?? [];
	const counts = new Map<number, number>();
	function count(rows: ({ outage: number } | { case: number })[]) {
		for (const row of rows) {
			const event = 'case' in row ? row.case : row.outage;
			counts.set(event, (counts.get(event) ?? 0) + 1);
		}
	}
	count(report.violations);
	count(voltage);
	count(interfaces);
	const events = 'cases' in report ? report.cases : report.outages;
	const selected = events
		.map((event, i) => {
			const position = report.start + i;
			const key = 'branch' in event ? event.branch : position;
			const complete =
				event.status === 'screened' && (!('controls_settled' in event) || event.controls_settled);
			const violations = counts.get(key) ?? 0;
			const row: ToolPayload = {
				position,
				...('branch' in event
					? { branch: event.branch, ...location(lines.get(event.branch)) }
					: { case: position }),
				status: event.status ?? 'unresolved',
				violations,
				worst_line: event.worst_line ?? null,
				worst_loading: event.worst_loading ?? null,
				...('controls_settled' in event
					? { controls_settled: event.controls_settled === true }
					: {}),
				...(event.island_buses == null
					? {}
					: { island_buses: event.island_buses, island_mw: event.island_mw ?? null })
			};
			return { position, complete, violations, loading: event.worst_loading, row };
		})
		.filter((e) => {
			if (input.filter === 'violations' && !e.violations) return false;
			if (input.filter === 'incomplete' && e.complete) return false;
			return input.rank_by !== 'loading' || e.loading != null;
		});
	selected.sort((a, b) => {
		const order =
			input.rank_by === 'loading'
				? b.loading! - a.loading!
				: input.rank_by === 'violations'
					? b.violations - a.violations
					: 0;
		return order || a.position - b.position;
	});
	const end = report.start + report.len;
	return page(
		input,
		{
			...context(input, info),
			rating: report.rating,
			threshold: report.threshold,
			coverage: { ...coverage },
			violations: {
				thermal: report.violations.length,
				voltage: voltage.length,
				interfaces: interfaces.length
			},
			next_start: end < report.total ? end : null
		},
		selected.map((e) => e.row)
	);
}

function differences(screen: ContingencyDetail, rebuild: ContingencyDetail): ToolPayload {
	const result: ToolPayload = { screen_status: screen.status ?? 'unresolved', compared: false };
	if (
		screen.status !== rebuild.status ||
		(screen.status !== 'screened' && screen.status !== 'island_dropped')
	)
		return result;
	function maxError<T>(a: T[], b: T[], id: (row: T) => number, values: (row: T) => number[]) {
		if (!a.length || a.length !== b.length) return null;
		const rows = new Map(a.map((row) => [id(row), values(row)]));
		let worst = 0;
		for (const row of b) {
			const expected = rows.get(id(row));
			if (!expected) return null;
			values(row).forEach((value, i) => {
				worst = Math.max(worst, Math.abs(value - expected[i]));
			});
			rows.delete(id(row));
		}
		return rows.size ? null : worst;
	}
	if (screen.mode === 'dc' && rebuild.mode === 'dc') {
		result.max_delta_mw = maxError(
			screen.flows,
			rebuild.flows,
			(r) => r.branch,
			(r) => [r.post_mw]
		);
	} else if (screen.mode === 'ac' && rebuild.mode === 'ac') {
		result.max_delta_mw = maxError(
			screen.flows,
			rebuild.flows,
			(r) => r.branch,
			(r) => [r.p_from_mw, r.p_to_mw]
		);
		result.max_delta_mvar = maxError(
			screen.flows,
			rebuild.flows,
			(r) => r.branch,
			(r) => [r.q_from_mvar, r.q_to_mvar]
		);
		result.max_delta_pu = maxError(
			screen.voltages,
			rebuild.voltages,
			(r) => r.bus,
			(r) => [r.vm]
		);
	}
	result.compared =
		result.max_delta_mw != null &&
		(screen.mode === 'dc' || (result.max_delta_mvar != null && result.max_delta_pu != null));
	return result;
}

export function readings(
	input: Detail,
	info: ContingencyInspection,
	base: ContingencyOperatingPoint,
	post: ContingencyDetail,
	screen?: ContingencyDetail
): ToolPayload {
	const lines = new Map(info.equipment.map((e) => [e.branch, e]));
	const rows: ToolPayload[] = [];
	if (post.mode === 'dc') {
		for (const f of post.flows)
			rows.push({
				branch: f.branch,
				...location(lines.get(f.branch)),
				pre_mw: f.pre_mw,
				post_mw: f.post_mw,
				post_loading: f.post_loading
			});
	} else if (base.mode === 'ac' && input.section === 'voltages') {
		const volts = new Map(base.buses.map((b) => [b.bus, b.vm]));
		for (const b of post.voltages)
			rows.push({
				bus: b.bus,
				pre_pu: volts.get(b.bus) ?? null,
				post_pu: b.vm,
				post_deg: b.va_deg
			});
	} else if (base.mode === 'ac') {
		const branches = new Map(base.branches.map((b) => [b.branch, b]));
		for (const f of post.flows) {
			const pre = branches.get(f.branch);
			rows.push({
				branch: f.branch,
				...location(lines.get(f.branch)),
				pre_mw: pre?.p_from_mw ?? null,
				pre_mvar: pre?.q_from_mvar ?? null,
				post_mw: f.p_from_mw,
				post_mvar: f.q_from_mvar,
				post_to_mw: f.p_to_mw,
				post_to_mvar: f.q_to_mvar,
				post_loading: f.loading
			});
		}
	}
	return page(
		input,
		{
			...context(input, info),
			...('case' in input ? { case: input.case } : { branch: input.branch }),
			status: post.status ?? 'unresolved',
			method: post.method,
			section: input.section,
			...(post.mode === 'ac'
				? { controls_settled: post.controls_settled, iterations: post.iterations }
				: {}),
			...(screen ? { verification: differences(screen, post) } : {})
		},
		rows
	);
}
