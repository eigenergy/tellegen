import type { Assumptions } from './datacenter.js';

/** One figure the demo rests on: its value, the control that changes it where there is
 * one, and where it is published. `source` is null for an assumption no source confirms. */
export interface AssumptionRow {
	label: string;
	/** The value as shown, for a figure with no control. */
	value?: string;
	/** The assumption a control edits. */
	key?: keyof Assumptions;
	unit?: string;
	step?: number;
	source: string | null;
	/** What the source's figure is, shown as the link's text in place of "Source". */
	sourceLabel?: string;
}

/** The 2016 US average cooling water per kWh, which both regions use. */
export const LBNL = 'https://escholarship.org/content/qt84p772fc/qt84p772fc.pdf#page=38';
