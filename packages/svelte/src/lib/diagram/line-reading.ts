import type { NetworkBranch, SolutionFlow } from '@tellegen/engine';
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
