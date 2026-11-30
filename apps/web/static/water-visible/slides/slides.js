const slides = [...document.querySelectorAll('.slide')];
const notes = [
	'Ask the room to choose a constraint before showing a model result. A municipal utility and a grid planner may choose different measures. The map locates the discussion using Natural Earth boundaries.',
	'Hold computing demand fixed. The wet design has PUE 1.25 and direct water use of 1.2 L per IT kWh. Dry cooling has PUE 1.40. The dedicated source can deliver 600 m³/day at 4 kWh/m³. Pumping and treatment sit outside facility power.',
	'Distinguish data provenance. OpenStreetMap provides geographic evidence. MapToGrid infers electrical parameters and adds connections. The water network is the LANL/Zamzam benchmark with assumed service connections. Neither facility is an actual proposed project.',
	'The line subtracts the no-facility price from the facility price at each hour, at one connection. Open the demo to compare the baseline and scenario in dollars per megawatt-hour and examine water service at the same time. These are model outcomes, not electricity market forecasts.',
	'Ask which utility data would change the decision: measured pressures, actual service connections or validated transmission ratings. An electricity-only break-even uses system dispatch costs; capital cost and retail tariffs require other evidence.'
];
const prev = document.querySelector('#prev'),
	next = document.querySelector('#next'),
	notesBox = document.querySelector('#notes'),
	notesButton = document.querySelector('#notes-button');
function selectedIndex() {
	const index = slides.findIndex((s) => s.id === location.hash.slice(1));
	return index < 0 ? 0 : index;
}
function show() {
	const i = selectedIndex();
	slides.forEach((slide, n) => (slide.hidden = n !== i));
	prev.disabled = i === 0;
	next.disabled = i === slides.length - 1;
	document.querySelector('output').textContent = i + 1 + ' / ' + slides.length;
	notesBox.querySelector('p').textContent = notes[i];
}
function move(n) {
	const s = slides[Math.max(0, Math.min(slides.length - 1, n))];
	location.hash = s.id;
}
function toggleNotes() {
	notesBox.hidden = !notesBox.hidden;
	notesButton.setAttribute('aria-expanded', String(!notesBox.hidden));
}
prev.onclick = () => move(selectedIndex() - 1);
next.onclick = () => move(selectedIndex() + 1);
notesButton.onclick = toggleNotes;
document.querySelector('#full').onclick = async () => {
	try {
		if (document.fullscreenElement) await document.exitFullscreen();
		else await document.documentElement.requestFullscreen();
	} catch {
		document.querySelector('#full').textContent = 'Use browser full screen';
	}
};
addEventListener('hashchange', show);
addEventListener('keydown', (e) => {
	if (e.metaKey || e.ctrlKey || e.altKey) return;
	const i = selectedIndex();
	if (
		e.key === 'ArrowRight' ||
		e.key === 'PageDown' ||
		(e.key === ' ' && !e.target.closest('a,button'))
	) {
		e.preventDefault();
		move(i + 1);
	} else if (e.key === 'ArrowLeft' || e.key === 'PageUp') {
		e.preventDefault();
		move(i - 1);
	} else if (e.key === 'Home') {
		e.preventDefault();
		move(0);
	} else if (e.key === 'End') {
		e.preventDefault();
		move(slides.length - 1);
	} else if (e.key.toLowerCase() === 'n') {
		toggleNotes();
	}
});
show();
const svg = document.querySelector('#price-plot');
const ns = 'http://www.w3.org/2000/svg';
function el(tag, attrs, txt) {
	const e = document.createElementNS(ns, tag);
	for (const [k, v] of Object.entries(attrs)) e.setAttribute(k, v);
	if (txt !== undefined) e.textContent = txt;
	svg.append(e);
	return e;
}
try {
	const response = await fetch('./price-day.json');
	if (!response.ok) throw new Error('data unavailable');
	const day = await response.json();
	const values = day.map((h) => h.withFacility - h.baseline);
	const max = Math.ceil(Math.max(...values) / 100) * 100,
		left = 64,
		right = 888,
		top = 14,
		bottom = 180;
	const x = (h) => left + ((right - left) * h) / 24,
		y = (v) => bottom - ((bottom - top) * v) / max;
	for (const tick of [0, max / 2, max]) {
		el('line', { x1: left, y1: y(tick), x2: right, y2: y(tick), stroke: '#c6d0c4' });
		el('text', { x: left - 10, y: y(tick) + 5, 'text-anchor': 'end' }, tick);
	}
	for (const h of [0, 6, 12, 18, 24])
		el('text', { x: x(h), y: 211, 'text-anchor': 'middle' }, String(h).padStart(2, '0') + ':00');
	const line = values.map((v, h) => (h ? 'V' : 'M' + x(0) + ' ') + y(v) + 'H' + x(h + 1)).join(' ');
	el('path', { d: line, class: 'plot-line', pathLength: '1' });
	const hi = values.indexOf(Math.max(...values));
	el('circle', { cx: x(hi + 0.5), cy: y(values[hi]), r: 5, fill: '#946224' });
	el('text', { x: x(hi + 0.5) + 10, y: y(values[hi]) - 6 }, '+$' + values[hi].toFixed(2));
	svg.setAttribute(
		'aria-label',
		'Hourly site LMP change for conventional cooling. The maximum is ' +
			values[hi].toFixed(2) +
			' dollars per megawatt-hour at ' +
			hi +
			':00.'
	);
} catch {
	svg.replaceWith(
		Object.assign(document.createElement('p'), { textContent: 'Hourly price data unavailable.' })
	);
}
