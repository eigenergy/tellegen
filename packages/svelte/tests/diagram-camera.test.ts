import { describe, expect, it } from 'vitest';
import {
	busBounds,
	fitBounds,
	zoomAtCenter,
	freeInsets,
	openingCamera,
	maxZoomFor,
	MAX_ZOOM,
	revealPoint,
	showsAnyPosition,
	toScreen,
	type DiagramCamera
} from '../src/lib/diagram/index.js';

const view = { width: 1000, height: 600 };
const none = { left: 0, right: 0, top: 0, bottom: 0 };

describe('diagram camera', () => {
	it('fits bounds into the free area, centred between the panels', () => {
		const cam = fitBounds([0, 0, 100, 50], view, none);
		expect(cam.zoom).toBeCloseTo(Math.log2(10), 9);
		expect(cam.target.slice(0, 2)).toEqual([50, 25]);
		// A left dock shifts the drawing right on screen: the target moves left.
		const docked = fitBounds([0, 0, 100, 50], view, { ...none, left: 200 });
		expect(docked.target[0]).toBeLessThan(50);
		const [sx] = toScreen([50, 25], docked, view);
		expect(sx).toBeCloseTo(200 + (1000 - 200) / 2, 6);
	});

	it('keeps the unobscured center fixed through repeated zooms, including a clamped step', () => {
		for (const free of [
			{ ...none, right: 312, top: 48 },
			{ ...none, left: 256, bottom: 112 },
			{ ...none, top: 120, bottom: 260 }
		]) {
			const fit = fitBounds([0, 0, 100, 50], view, free);
			const point: [number, number] = [50, 25];
			const [x, y] = toScreen(point, fit, view);
			let camera = fit;
			for (const step of [0.5, 1, 2, 12, -2, -1, -0.5]) {
				camera = zoomAtCenter(camera, step, free);
				const [sx, sy] = toScreen(point, camera, view);
				expect(sx).toBeCloseTo(x, 7);
				expect(sy).toBeCloseTo(y, 7);
			}
		}
	});

	it('fits fractional drawing coordinates, even along a single axis', () => {
		for (const span of [0.25, 1, 40]) {
			const camera = fitBounds([0, 0, span, span], view, none, 16);
			expect(toScreen([span, span], camera, view)[1]).toBeCloseTo(view.height, 6);
		}
		const flat = fitBounds([0, 0, 0.25, 0], view, none, 16);
		expect(toScreen([0.25, 0], flat, view)[0]).toBeCloseTo(view.width, 6);
		expect(fitBounds([0, 0, 0, 0], view, none, 11).zoom).toBe(11);
	});

	it('caps the zoom', () => {
		expect(fitBounds([0, 0, 1, 1], view, none, 2).zoom).toBe(2);
	});

	it('reveals a point only when it is off screen or too small', () => {
		const cam = { target: [0, 0, 0] as [number, number, number], zoom: 0 };
		expect(revealPoint([10, 10], cam, view, none)).toBeNull();
		const moved = revealPoint([2000, 0], cam, view, none)!;
		expect(moved.target[0]).toBe(2000);
		const zoomed = revealPoint([10, 10], cam, view, none, 3)!;
		expect(zoomed.zoom).toBe(3);
		expect(revealPoint([NaN, 0], cam, view, none)).toBeNull();
	});

	it('tells whether a camera shows any position', () => {
		const positions = Float32Array.from([0, 0, 0, 5000, 0, 0]);
		const cam = { target: [5000, 0, 0] as [number, number, number], zoom: 0 };
		expect(showsAnyPosition(positions, cam, view)).toBe(true);
		expect(showsAnyPosition(positions, cam, view, { ...none, top: view.height / 2 + 1 })).toBe(
			false
		);
		expect(showsAnyPosition(positions, cam, view, { ...none, left: view.width / 2 + 1 })).toBe(
			false
		);
		expect(showsAnyPosition(positions, { ...cam, target: [9000, 9000, 0] }, view)).toBe(false);
	});

	it('bounds a set of buses with padding', () => {
		const positions = Float32Array.from([0, 0, 0, 10, 4, 0, NaN, 1, 0]);
		expect(busBounds(positions, [0, 1, 2], 1)).toEqual([-1, -1, 11, 5]);
		expect(busBounds(positions, [2])).toBeNull();
	});

	it('leaves room for docked panels and the compact sheet', () => {
		const docked = freeInsets({ compact: false, top: 10, dockWidth: () => 300, sheetInset: 0 });
		expect(docked).toEqual({ left: 344, right: 344, top: 74, bottom: 88 });
		const sheet = freeInsets({ compact: true, top: 0, dockWidth: () => 300, sheetInset: 200 });
		expect(sheet.bottom).toBe(224);
	});
});

describe('opening camera', () => {
	const fitted = { target: [0, 0, 0] as [number, number, number], zoom: 4 };
	const shows = () => true;

	it('keeps the map view when it shows the drawing at a useful size', () => {
		const closer = { target: [5, 5, 0] as [number, number, number], zoom: 6 };
		expect(openingCamera(closer, fitted, shows)).toBe(closer);
		const slightlyOut = { ...closer, zoom: 3.5 };
		expect(openingCamera(slightlyOut, fitted, shows)).toBe(slightlyOut);
	});

	it('fits when the map view would draw the case small, off screen or not at all', () => {
		expect(openingCamera({ ...fitted, zoom: 2 }, fitted, shows)).toBe(fitted);
		expect(openingCamera({ ...fitted, zoom: 6 }, fitted, () => false)).toBe(fitted);
		expect(openingCamera(null, fitted, shows)).toBe(fitted);
	});
});

describe('zoom limit', () => {
	it('keeps the fixed limit for drawings in metres', () => {
		expect(maxZoomFor([0, 0, 500_000, 300_000])).toBe(MAX_ZOOM);
	});

	it('lets a unit-box drawing fit a large canvas and zoom in', () => {
		const zoom = maxZoomFor([0, 0, 1, 1]);
		expect(zoom).toBe(16);
		const fitted = fitBounds([0, 0, 1, 1], view, none, zoom);
		// 600 px of height for one unit: well past the old 256 px cap.
		expect(2 ** fitted.zoom).toBeCloseTo(600);
	});

	it('falls back to the fixed limit for empty bounds', () => {
		expect(maxZoomFor([0, 0, 0, 0])).toBe(MAX_ZOOM);
	});
});

const viewport = { width: 1000, height: 800 };
const insets = { left: 300, right: 40, top: 100, bottom: 80 };
const fit: DiagramCamera = { target: [0, 0, 0], zoom: 1 };

describe('opening a schematic in its free area', () => {
	it('fits a feeder even when the distant map contains one of its buses', () => {
		const distant = { ...fit, zoom: -5 };
		expect(showsAnyPosition([0, 0, 0], distant, viewport, insets)).toBe(true);
		expect(openingCamera(distant, fit, () => true)).toBe(fit);
	});

	it('fits when the only bus is behind a dock or toolbar', () => {
		const from = { ...fit, zoom: 0 };
		for (const positions of [
			[-250, 0, 0],
			[0, -350, 0],
			[480, 0, 0],
			[0, 350, 0]
		]) {
			expect(showsAnyPosition(positions, from, viewport, insets)).toBe(false);
			expect(
				openingCamera(from, fit, (c) => showsAnyPosition(positions, c, viewport, insets))
			).toBe(fit);
		}
	});

	it('keeps a close view of part of a large feeder and allows one zoom step of slack', () => {
		for (const zoom of [0, 1, 6]) {
			const from = { ...fit, zoom };
			expect(
				openingCamera(from, fit, (c) => showsAnyPosition([0, 0, 0], c, viewport, insets))
			).toBe(from);
		}
	});

	it('centers a small drawing in the free area after capping its zoom', () => {
		const camera = fitBounds([-1, -1, 1, 1], viewport, insets, 1);
		expect(camera.zoom).toBe(1);
		const x = viewport.width / 2 - camera.target[0] * 2 ** camera.zoom;
		const y = viewport.height / 2 - camera.target[1] * 2 ** camera.zoom;
		expect(x).toBe((insets.left + viewport.width - insets.right) / 2);
		expect(y).toBe((insets.top + viewport.height - insets.bottom) / 2);
	});
});
