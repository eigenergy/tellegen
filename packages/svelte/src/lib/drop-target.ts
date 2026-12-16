/** A window listener can see drops in other viewers and in the surrounding page. */
export function ownsFileDrop(event: DragEvent, host: HTMLElement | null | undefined) {
	if (!host) return false;
	const target = event
		.composedPath()
		.find((node) => node instanceof Element && node.classList.contains('tellegen'));
	if (target) return target === host;

	// A standalone page also accepts drops directly on the document background.
	const doc = host.ownerDocument;
	if (
		event.target !== doc.body &&
		event.target !== doc.documentElement &&
		event.target !== doc &&
		event.target !== doc.defaultView
	)
		return false;
	const viewers = doc.querySelectorAll('.tellegen');
	return viewers.length === 1 && viewers[0] === host;
}
