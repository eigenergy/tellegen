import type {
	ContingencyDeck,
	ContingencyDetail,
	ContingencyInspection,
	ContingencyOperatingPoint,
	ContingencyResult,
	ContingencyTarget,
	ContingencyRating,
	ContingencyMode,
	ContingencyEquipment
} from '@tellegen/engine';
import type { ContingencyReading } from '@tellegen/svelte';
import type { ContingencyInput } from '@tellegen/webmcp';

export type Screen = Extract<ContingencyInput, { action: 'screen' }>;
export type Rank = Screen['rank_by'];
export type Filter = Screen['filter'];

export function initialChoices() {
	return {
		mode: 'dc' as ContingencyMode,
		rating: '' as ContingencyRating | '',
		baseStart: 'auto' as NonNullable<Screen['base_start']>,
		threshold: 100 as number | undefined,
		islands: 'drop' as 'report' | 'drop',
		prefilter: undefined as number | undefined,
		outages: {
			from: undefined as number | undefined,
			to: undefined as number | undefined,
			areas: ''
		},
		monitors: {
			from: undefined as number | undefined,
			to: undefined as number | undefined,
			areas: ''
		},
		start: 1 as number | undefined,
		length: undefined as number | undefined
	};
}

export type Choices = ReturnType<typeof initialChoices>;

function select({ from, to, areas }: Choices['monitors']) {
	const kv =
		from === undefined && to === undefined
			? undefined
			: { low: from ?? 0, high: to ?? Number.MAX_VALUE };
	if (
		kv &&
		(!Number.isFinite(kv.high) || !Number.isFinite(kv.low) || kv.low < 0 || kv.low > kv.high)
	)
		throw new Error('Enter an increasing kV range with nonnegative endpoints.');
	const values = areas.trim()
		? areas
				.trim()
				.split(/[,\s]+/)
				.map((x) => (/^\d+$/.test(x) ? Number(x) : NaN))
		: undefined;
	if (
		values &&
		(values.length > 32 ||
			values.some((x) => !Number.isSafeInteger(x) || x > 0xffff_ffff) ||
			new Set(values).size !== values.length)
	)
		throw new Error('Use up to 32 distinct area numbers separated by spaces or commas.');
	return { kv, areas: values };
}

export function request(
	c: Choices,
	id: string,
	revision: string,
	attachment?: { revision: string; deck: ContingencyDeck } | null
): Screen {
	if (c.threshold === undefined || !Number.isFinite(c.threshold) || c.threshold < 0)
		throw new Error('Enter a nonnegative loading threshold.');
	if (c.prefilter !== undefined && (!Number.isFinite(c.prefilter) || c.prefilter < 0))
		throw new Error('Enter a nonnegative prefilter or leave it blank.');
	const numbered = [c.start, ...(c.length === undefined ? [] : [c.length])];
	if (numbered.some((v) => v === undefined || !Number.isSafeInteger(v) || v < 1 || v > 0xffff_ffff))
		throw new Error('Start and count must be positive whole numbers.');
	const outages = attachment?.deck.con !== undefined ? undefined : select(c.outages);
	const monitors = select(c.monitors);
	return {
		action: 'screen',
		case_id: id,
		expected_revision: revision,
		deck_revision: attachment?.revision,
		mode: c.mode,
		base_start: c.mode === 'ac' ? c.baseStart : undefined,
		rating: c.rating || (c.mode === 'dc' ? 'a' : 'b'),
		threshold: c.threshold / 100,
		islands: c.islands,
		prefilter: c.mode === 'ac' && c.prefilter !== undefined ? c.prefilter / 100 : undefined,
		outage_kv: outages?.kv,
		outage_areas: outages?.areas,
		monitor_kv: monitors.kv,
		monitor_areas: monitors.areas,
		start: c.start! - 1,
		length: c.length,
		rank_by: 'violations',
		filter: 'all',
		limit: 6,
		offset: 0
	};
}

// Restrict include resolution to the files the person chose. Read and validate
// everything before replacing the previous attachment or its access grant.
export async function readDeck(
	files: File[],
	dialect: 'psse' | 'tara',
	includes: File[] = []
): Promise<ContingencyDeck> {
	const budget = 16 * 1024 * 1024;
	if (!files.length || [...files, ...includes].reduce((s, f) => s + f.size, 0) > budget)
		throw new Error('Select study files totaling at most 16 MiB.');
	const deck: ContingencyDeck = { dialect };
	const decoder = new TextDecoder('utf-8', { fatal: true });
	async function text(f: File) {
		const bytes = await f.arrayBuffer();
		let value;
		try {
			value = decoder.decode(bytes);
		} catch {
			throw new Error('Save the study files as UTF-8 text.');
		}
		if (!value.trim() || value.includes('\0'))
			throw new Error('Each study file must contain text.');
		return value;
	}
	for (const f of files) {
		const key = f.name.split('.').pop()?.toLowerCase();
		if (key !== 'con' && key !== 'sub' && key !== 'mon' && key !== 'exc')
			throw new Error('Select .con, .sub, .mon or .exc files.');
		if (deck[key] !== undefined) throw new Error('Select only one main file of each type.');
		deck[key] = await text(f);
	}
	if (!deck.mon && !deck.con) throw new Error('Include a monitor or contingency file.');
	if (deck.exc && (dialect !== 'tara' || !deck.mon))
		throw new Error('Exclusions need TARA format and a monitor file.');
	if (includes.length) {
		if (!deck.exc || includes.length > 256)
			throw new Error('Supply a main exclusion file and at most 256 includes.');
		const entries: Record<string, string> = Object.create(null);
		for (const f of includes) {
			const name = f.name;
			if (
				!name ||
				name === '.' ||
				name === '..' ||
				name === 'study.exc' ||
				/[:\\/]/.test(name) ||
				name in entries
			)
				throw new Error('Include names must be distinct local filenames.');
			entries[name] = await text(f);
		}
		deck.includes = entries;
	}
	if (new TextEncoder().encode(JSON.stringify(deck)).length > budget)
		throw new Error('The encoded study files exceed 16 MiB.');
	return deck;
}

type Terminals = { p_from_mw: number; q_from_mvar: number; p_to_mw: number; q_to_mvar: number };
// Nonfinite worker results can cross a JSON boundary as null. Math.hypot
// would otherwise interpret a missing measurement as zero.
const finiteTerminals = (f: Terminals) =>
	[f.p_from_mw, f.q_from_mvar, f.p_to_mw, f.q_to_mvar].every(Number.isFinite);
const fromMva = (f: Terminals) => Math.hypot(f.p_from_mw, f.q_from_mvar);
const toMva = (f: Terminals) => Math.hypot(f.p_to_mw, f.q_to_mvar);

/**
 * One contingency as the study solved it. For each branch it reports: the
 * post-contingency flow, the rating the study measured it against, and its
 * size and loading against the study's base-case rating.
 * `branch` is the study's branch row. The table and the map both read this
 * list, so they show the same operating point.
 *
 * A DC flow is in MW against the selected rating set. An AC flow is the
 * larger apparent power of the two terminals against the post-contingency
 * rating. A branch the study gives no rating has a flow and no loading.
 */
export function readings(
	detail: ContingencyDetail,
	base: ContingencyOperatingPoint,
	report: ContingencyResult['report'],
	equipment: ReadonlyMap<number, ContingencyEquipment>
): ContingencyReading[] {
	if (detail.status !== 'screened' && detail.status !== 'island_dropped') return [];
	if (detail.mode !== base.mode || (report.basis === 'ac') !== (detail.mode === 'ac')) return [];
	const valid = (v: number | null | undefined): v is number =>
		v != null && Number.isFinite(v) && v >= 0;
	const results: ContingencyReading[] = [];
	if (detail.mode === 'dc' && base.mode === 'dc') {
		const rated = new Map(base.branches.map((b) => [b.branch, b.rate_mw]));
		for (const f of detail.flows) {
			const rating = rated.get(f.branch);
			if (!Number.isFinite(f.post_mw) || !Number.isFinite(f.pre_mw)) continue;
			if (f.post_loading != null && !valid(f.post_loading)) continue;
			if (rating != null && (!valid(rating) || (rating > 0 && f.post_loading == null))) continue;
			const measured = valid(rating);
			results.push({
				branch: f.branch,
				flow: {
					branch: f.branch,
					mw: f.post_mw,
					pt: -f.post_mw,
					loading: measured ? (f.post_loading ?? 0) : 0,
					...(measured ? { loading_info: { basis: 'mw', rating, rating_source: 'stated' } } : {})
				},
				before: measured && rating > 0 ? Math.abs(f.pre_mw) / rating : null,
				beforeSize: Math.abs(f.pre_mw)
			});
		}
	}
	if (detail.mode === 'ac' && base.mode === 'ac' && report.basis === 'ac') {
		const intact = new Map(base.branches.map((b) => [b.branch, b]));
		const monitored = new Map(report.lines.map((l) => [l.branch, l]));
		for (const f of detail.flows) {
			// The app requests apparent power. Only the physical end of a
			// three-winding transformer leg is rated.
			const line = monitored.get(f.branch);
			const winding = equipment.get(f.branch)?.winding != null;
			if (!finiteTerminals(f)) continue;
			const from = fromMva(f),
				to = toMva(f);
			if (!Number.isFinite(from) || !Number.isFinite(to)) continue;
			const before = intact.get(f.branch);
			const beforeSize =
				line?.pre_mva ??
				(before && finiteTerminals(before)
					? winding
						? fromMva(before)
						: Math.max(fromMva(before), toMva(before))
					: null);
			// AC detail includes unmonitored branches. Keep their terminal
			// values, without inventing a rating from a rounded ratio.
			const rating = line?.rate_mva;
			if (f.loading != null && !valid(f.loading)) continue;
			if (rating != null && (!valid(rating) || (rating > 0 && f.loading == null))) continue;
			const measured = valid(rating);
			results.push({
				branch: f.branch,
				flow: {
					branch: f.branch,
					mw: f.p_from_mw,
					qf: f.q_from_mvar,
					pt: f.p_to_mw,
					qt: f.q_to_mvar,
					loading: measured ? (f.loading ?? 0) : 0,
					loading_info: {
						basis: 'mva',
						limiting_end: winding || from >= to ? 'from' : 'to',
						...(measured ? { rating, rating_source: 'stated' as const } : {})
					}
				},
				before: valid(line?.pre_loading) ? line.pre_loading : null,
				beforeSize: valid(beforeSize) ? beforeSize : null
			});
		}
	}
	return results;
}

export function percent(x: number | null | undefined) {
	if (x == null || !Number.isFinite(x)) return '—';
	// Let the formatter apply the percent scale before rounding large exponents.
	if (Math.abs(x) >= 1e6)
		return x.toLocaleString(undefined, {
			style: 'percent',
			notation: 'scientific',
			maximumFractionDigits: 2
		});
	return (x * 100).toLocaleString(undefined, { maximumFractionDigits: 2 }) + '%';
}
export const num = (x: number | null | undefined, digits = 3) =>
	x == null || !Number.isFinite(x)
		? '—'
		: (Math.abs(x) < 0.5 * 10 ** -digits ? 0 : x).toLocaleString(undefined, {
				maximumFractionDigits: digits
			});
export function label(e?: ContingencyEquipment) {
	if (!e) return 'Unavailable';
	const kind =
		e.switch_row != null
			? 'switch ' + (e.switch_row + 1)
			: e.winding != null
				? 'winding ' + e.winding
				: e.circuit
					? 'circuit ' + e.circuit
					: '';
	return e.from_bus + ' → ' + e.to_bus + (kind ? ', ' + kind : '');
}

export function records(info: ContingencyInspection, result: ContingencyResult) {
	const lines = new Map(info.equipment.map((e) => [e.branch, e]));
	const r = result.report;
	const rows = 'cases' in r ? r.cases : r.outages;
	const counts = new Map<number, number>();
	for (const items of [
		r.violations,
		r.interface_violations ?? [],
		r.basis === 'ac' ? r.voltage_violations : []
	]) {
		for (const v of items) {
			const k = 'case' in v ? v.case : v.outage;
			counts.set(k, (counts.get(k) ?? 0) + 1);
		}
	}
	return rows.map((row, i) => {
		const index = r.start + i;
		const branch = 'branch' in row ? row.branch : undefined;
		const target: ContingencyTarget = branch === undefined ? { case: index } : { branch };
		const status = row.status ?? 'unresolved';
		const settled = !('controls_settled' in row) || row.controls_settled === true;
		const id = branch ?? index;
		return {
			index,
			target,
			id,
			branch,
			status,
			name: 'name' in row ? row.name : label(lines.get(id)),
			reason: 'unresolved' in row ? row.unresolved : undefined,
			affected: 'branches' in row ? row.branches : undefined,
			island: row.island_buses,
			lost: row.island_mw,
			incomplete: status !== 'screened' || !settled,
			unsettled: !settled && (status === 'screened' || status === 'island_dropped'),
			controlsSettled: 'controls_settled' in row ? settled : undefined,
			count: counts.get(id) ?? 0,
			worst: row.worst_line,
			loading: row.worst_loading
		};
	});
}
export type EventRow = ReturnType<typeof records>[number];

export function order(rows: EventRow[], filter: Filter, rank: Rank, query: string) {
	const term = query.trim().toLowerCase();
	return rows
		.filter(
			(r) =>
				(rank !== 'loading' || r.loading != null) &&
				(filter === 'all' || (filter === 'violations' ? r.count > 0 : r.incomplete)) &&
				(!term ||
					[r.name, r.id, r.index + 1, r.status, r.worst].join(' ').toLowerCase().includes(term))
		)
		.sort((a, b) => {
			const primary =
				rank === 'violations'
					? b.count - a.count
					: rank === 'loading'
						? (b.loading ?? -1) - (a.loading ?? -1)
						: 0;
			return primary || a.index - b.index;
		});
}

// Emit only the choices the read-only tool accepts. Long sweeps require several calls.
export function toolCalls(
	input: Screen,
	length: number,
	rank_by: Rank,
	filter: Filter,
	target?: ContingencyTarget,
	verify = false,
	section: 'flows' | 'voltages' = 'flows'
) {
	const {
		action: _action,
		start,
		length: _length,
		rank_by: _rank,
		filter: _filter,
		...args
	} = input;
	const calls = [];
	for (let offset = 0; offset < length; offset += 512)
		calls.push({
			name: 'screen_contingencies',
			arguments: {
				...args,
				rank_by,
				filter,
				start: start + offset,
				length: Math.min(512, length - offset)
			}
		});
	if (target)
		calls.push({
			name: 'inspect_contingency',
			arguments: { ...args, ...target, verify, section }
		});
	return calls;
}
