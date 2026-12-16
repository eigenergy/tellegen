type Exposure = { exposedTo?: string[] };

/** Bind cross-origin discovery to one direct, explicitly configured parent.
 * Native WebMCP has no per-call caller identity. Never offer private grants in frames. */
export function toolExposure(frame: Window, configured: string): Exposure | null {
	if (frame.origin === 'null' || frame.origin !== frame.location.origin) return null;
	if (frame === frame.top) return {};
	if (!frame.parent || frame.parent !== frame.top) return null;
	const parent = frame.location.ancestorOrigins?.[0];
	if (!parent || parent === 'null' || !configured.split(',').includes(parent)) return null;
	return parent === frame.origin ? {} : { exposedTo: [parent] };
}
