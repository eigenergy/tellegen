import { MISSING } from '@tellegen/svelte';

const formats = new Map<number, Intl.NumberFormat>();
function fixed(digits: number) {
	let format = formats.get(digits);
	if (!format) {
		format = new Intl.NumberFormat('en-US', {
			minimumFractionDigits: digits,
			maximumFractionDigits: digits
		});
		formats.set(digits, format);
	}
	return format;
}
const ok = (n: number | null | undefined): n is number => n != null && Number.isFinite(n);

/** A whole number with thousands separators. */
export const whole = (n: number | null | undefined) => (ok(n) ? fixed(0).format(n) : MISSING);

/** A number with `digits` decimals. */
export const decimals = (n: number | null | undefined, digits: number) =>
	ok(n) ? fixed(digits).format(n) : MISSING;

/** Dollars: whole dollars, or thousands with one decimal (`$113.7k`) when `short`. */
export function money(n: number | null | undefined, short = false): string {
	if (!ok(n)) return MISSING;
	const sign = n < 0 ? '−' : '';
	const abs = Math.abs(n);
	if (short && abs >= 1e6) return `${sign}$${fixed(2).format(abs / 1e6)}M`;
	if (short && abs >= 1e3) return `${sign}$${fixed(1).format(abs / 1e3)}k`;
	return `${sign}$${fixed(0).format(abs)}`;
}

/** Megawatts: one decimal below 10, whole numbers above. */
export const mw = (n: number | null | undefined) =>
	ok(n) ? fixed(n !== 0 && Math.abs(n) < 10 ? 1 : 0).format(n) : MISSING;
