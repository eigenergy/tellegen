/** The recorded steps of a time simulation as CSV, in the format of
 * `tellegen simulate-mc --csv`. */
import type { BrowserMcSimulation, McChannel, McStepColumn } from '@tellegen/engine/simulation';

type Recorded = Pick<BrowserMcSimulation, 'info' | 'series' | 'channelsAt' | 'completedSteps'>;

/** The shortest decimal that reads back as the same number. Unlike
 * JavaScript's own, it never has an exponent. A missing value is empty. */
export function plainNumber(value: number): string {
	if (Number.isNaN(value)) return '';
	if (Object.is(value, -0)) return '-0';
	const text = String(value);
	const parts = /^(-?)(\d)(?:\.(\d+))?e([+-]\d+)$/.exec(text);
	if (!parts) return text;
	const digits = parts[2] + (parts[3] ?? '');
	const exponent = Number(parts[4]);
	return (
		parts[1] +
		(exponent < 0 ? `0.${'0'.repeat(-exponent - 1)}${digits}` : digits.padEnd(exponent + 1, '0'))
	);
}

/** For example `voltage_v[b1.2]` or `p_w[line.l1:b1.2]`. */
function channelName(c: McChannel): string {
	const element = c.element === null ? '' : `${c.element}:`;
	const port = c.port === null ? '' : `#${c.port}`;
	const name = `${c.quantity}[${element}${c.bus}.${c.terminal}${port}]`;
	return /[,"\n\r]/.test(name) ? `"${name.replaceAll('"', '""')}"` : name;
}

/** Rows turned into text before the page gets a turn. */
const ROWS_AT_ONCE = 200;

/** One row per completed step. */
export async function timeSimulationCsv(run: Recorded): Promise<Blob> {
	const count = run.completedSteps;
	const columns = run.info.step_columns;
	const values = new Map<McStepColumn, Float64Array>(columns.map((c) => [c, run.series(c)]));
	const header = ['step', ...columns.map((c) => (c === 'retried' ? 'status' : c))];
	// As blobs, the finished parts need not stay in the page's memory.
	const parts: (string | Blob)[] = [
		[...header, ...run.info.channels.map(channelName)].join(',') + '\n'
	];
	for (let from = 0; from < count; from += ROWS_AT_ONCE) {
		let text = '';
		for (let step = from; step < Math.min(count, from + ROWS_AT_ONCE); step++) {
			text += step;
			for (const [column, series] of values)
				text +=
					column === 'retried'
						? series[step]
							? ',converged_with_lower_damping'
							: ',converged'
						: `,${plainNumber(series[step])}`;
			for (const value of run.channelsAt(step)) text += `,${plainNumber(value)}`;
			text += '\n';
		}
		parts.push(new Blob([text]));
		await new Promise((resolve) => setTimeout(resolve, 0));
	}
	return new Blob(parts, { type: 'text/csv' });
}
