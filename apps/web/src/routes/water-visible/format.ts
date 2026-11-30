export function amount(value: number | null | undefined, digits = 0): string {
	if (value == null || !Number.isFinite(value)) return '—';
	const rounded = Math.abs(value) < 0.5 * 10 ** -digits ? 0 : value;
	return rounded.toLocaleString('en-US', {
		maximumFractionDigits: digits,
		minimumFractionDigits: digits
	});
}

export function cubic(value: number): string {
	return amount(value, value !== 0 && Math.abs(value) < 10 ? 2 : 0);
}

export function timeLabel(hour: number): string {
	return String(hour).padStart(2, '0') + ':00';
}

export function usd(value: number | null, digits = 0): string {
	return value === null
		? 'Unavailable'
		: (value < 0 ? '−$' : '$') + amount(Math.abs(value), digits);
}
