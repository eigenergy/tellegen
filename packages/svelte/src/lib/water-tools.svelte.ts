import { TellegenToolError } from '@tellegen/webmcp';
import type { WaterCase } from './water.svelte.js';

/** Live, in-memory authority. Replacing a case never transfers its grant. */
export class WaterToolAccess {
	#grant = $state.raw<AbortController | null>(null);
	pending = $state.raw<{ title: string; details: string[]; answer: (yes: boolean) => void } | null>(
		null
	);
	#undo = $state.raw<{ current: () => boolean; restore: () => void } | null>(null);

	get signal() {
		return this.#grant?.signal;
	}
	allow() {
		this.#grant ??= new AbortController();
	}
	revoke() {
		const old = this.#grant;
		this.#grant = null;
		old?.abort();
	}
	get canUndo() {
		return this.#undo?.current() ?? false;
	}
	undo() {
		if (this.#undo?.current()) this.#undo.restore();
		this.#undo = null;
	}
	remember(
		before: ReturnType<typeof waterPoint>,
		after: ReturnType<typeof waterPoint>,
		selection: boolean
	) {
		this.#undo = { current: after.same, restore: () => before.restore(selection) };
	}

	#reviewers = 0;
	attachReview() {
		this.#reviewers++;
		return () => {
			if (--this.#reviewers === 0) this.pending?.answer(false);
		};
	}
	review(title: string, details: string[], signal: AbortSignal): Promise<void> {
		signal.throwIfAborted();
		if (!this.#reviewers)
			throw new TellegenToolError('CASE_UNAVAILABLE', 'This host cannot display the water review.');
		if (this.pending)
			throw new TellegenToolError('BUSY', 'Another water request is awaiting review.');
		return new Promise((resolve, reject) => {
			const cancel = () => answer(false);
			const answer = (yes: boolean) => {
				if (this.pending?.answer !== answer) return;
				this.pending = null;
				signal.removeEventListener('abort', cancel);
				if (yes && !signal.aborted) resolve();
				else reject(new TellegenToolError('CANCELLED', 'Water operation cancelled.'));
			};
			this.pending = { title, details, answer };
			signal.addEventListener('abort', cancel, { once: true });
		});
	}
}

/** Results are immutable snapshots. Only keep the previous display for one
 * action. An intervening manual run or selection invalidates the undo. */
export function waterPoint(c: WaterCase) {
	const {
		runSequence,
		network,
		simulation,
		schedule,
		shown,
		stepIndex,
		followLatest,
		selectedNodeId,
		selectedLinkId,
		simulationMethod
	} = c;
	return {
		same: () =>
			c.runSequence === runSequence &&
			c.network === network &&
			c.simulation === simulation &&
			c.schedule === schedule &&
			c.shown === shown &&
			c.stepIndex === stepIndex &&
			c.followLatest === followLatest &&
			c.selectedNodeId === selectedNodeId &&
			c.selectedLinkId === selectedLinkId &&
			c.simulationMethod === simulationMethod &&
			!c.toolBusy,
		restore: (selection: boolean) => {
			if (selection) Object.assign(c, { selectedNodeId, selectedLinkId });
			else Object.assign(c, { simulation, schedule, shown, stepIndex, followLatest });
		}
	};
}
