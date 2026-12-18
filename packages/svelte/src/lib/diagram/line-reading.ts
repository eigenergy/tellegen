import type { NetworkBranch, SolutionFlow } from '@tellegen/engine';
import { flowSize, type NetworkMarks } from '../network-marks.js';
import { readable } from '../format.js';
import { assessLoading, gaugeText, isRated, loadingStateText } from './transmission-results.js';
import { transferDirectionText, transferReading } from './transmission-transfer.js';

/** Describe the solved branch. An editable network rating can belong to a different solve. */
export function lineReading(
	branch: Pick<NetworkBranch, 'from' | 'to' | 'status'>,
	flow: SolutionFlow | undefined,
	dc: boolean
) {
	const inService = branch.status === 1;
	const state = assessLoading(flow, inService);
	const info = flow?.loading_info;
	const transfer = transferReading(inService ? flow : undefined, dc);
	const direction = transferDirectionText(transfer, branch);
	const power = readable(transfer.magnitude, 'MW');
	const unit = info?.basis === 'mva' ? 'MVA' : 'MW';
	const rating = isRated(state) ? info?.rating : undefined;
	const load = rating !== undefined ? flow?.loading : undefined;
	const remaining = rating !== undefined && load !== undefined ? rating * (1 - load) : undefined;
	const end = info?.limiting_end;
	const limitingBus = end === 'from' ? branch.from : end === 'to' ? branch.to : undefined;
	return {
		state,
		direction,
		power,
		transfer,
		load,
		limitingBus,
		loading: load !== undefined ? gaugeText(load) : loadingStateText[state],
		rating: readable(rating, unit),
		margin: readable(remaining, unit)
	};
}

/** Text shared by the geographic map and the single-line diagram. */
export function inspectedLineText(
	branch: Pick<NetworkBranch, 'id' | 'from' | 'to' | 'status'>,
	point: NetworkMarks
): string[] {
	const mark = point.branches.get(branch.id);
	const name = point.point!;
	if (mark?.state === 'out' || !branch.status) return [name, 'Out of service'];
	if (!mark?.reading) return [name, 'No result'];
	const { flow, before } = mark.reading;
	const dc = point.unit === 'MW';
	const r = lineReading(branch, flow, dc);
	const lines = [name + (point.ratingSet ? ', rating ' + point.ratingSet : '')];
	if (r.transfer.magnitude !== undefined) lines.push(r.power.text + ', ' + r.direction);
	if (!dc)
		lines.push(
			readable(flowSize(flow), 'MVA').text +
				(r.limitingBus != null ? ' at bus ' + r.limitingBus : '')
		);
	const rating = flow.loading_info?.rating;
	lines.push(
		r.load !== undefined
			? r.loading + ' of ' + r.rating.text
			: rating == null
				? dc
					? 'Unrated'
					: 'Unmonitored'
				: rating === 0
					? 'Zero rating'
					: r.loading
	);
	if (before !== null) {
		const basis =
			point.baseRatingSet && point.baseRatingSet !== point.ratingSet
				? ' on rating ' + point.baseRatingSet
				: '';
		lines.push('Base case ' + gaugeText(before) + basis);
	}
	return lines;
}

export function inspectedBusText(bus: number, point: NetworkMarks): string[] {
	const v = point.voltages?.get(bus);
	return v
		? [point.point!, readable(v.vm, 'pu').text + ', ' + readable(v.va_deg, '°').text]
		: [point.point!];
}
