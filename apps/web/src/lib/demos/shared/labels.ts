import { CompositeLayer, type UpdateParameters } from '@deck.gl/core';
import { TextLayer, type TextLayerProps } from '@deck.gl/layers';

/** A label on the map, `dx` and `dy` pixels from its point; where two would overlap,
 * the one with the higher `priority` is drawn. */
export interface MapLabel {
	lon: number;
	lat: number;
	text: string;
	dx: number;
	dy: number;
	priority: number;
	color: [number, number, number];
}

type Props = TextLayerProps<MapLabel> & {
	data: MapLabel[];
	/** Pixels at each edge of the map that panels cover; a label reaching into them is left out. */
	covered?: { left: number; right: number; top: number; bottom: number };
	/** Marks no label may cover: a point and half the size of its square, in pixels. */
	obstacles?: { lon: number; lat: number; half: number }[];
};

/** Text labels that never overlap: on every view change the labels are laid out
 * from the highest priority down, and one that would cover a label already
 * placed is left out. Sizes are estimated from the font size and the text. */
export class UnclutteredTextLayer extends CompositeLayer<Props> {
	static layerName = 'UnclutteredTextLayer';
	declare state: { shown: MapLabel[] };

	shouldUpdateState({ changeFlags }: UpdateParameters<this>) {
		return changeFlags.somethingChanged || Boolean(changeFlags.viewportChanged);
	}

	updateState() {
		const { data, getSize, backgroundPadding } = this.props;
		const size = typeof getSize === 'number' ? getSize : 15;
		const [padX, padY] = backgroundPadding ?? [0, 0];
		const viewport = this.context.viewport;
		const covered = this.props.covered ?? { left: 0, right: 0, top: 0, bottom: 0 };
		const free = [
			covered.left,
			covered.top,
			viewport.width - covered.right,
			viewport.height - covered.bottom
		];
		const boxes: [number, number, number, number][] = (this.props.obstacles ?? []).map((o) => {
			const [x, y] = viewport.project([o.lon, o.lat]);
			return [x - o.half, y - o.half, x + o.half, y + o.half];
		});
		const shown: MapLabel[] = [];
		for (const label of [...data].sort((a, b) => b.priority - a.priority)) {
			const [x, y] = viewport.project([label.lon, label.lat]);
			const half = (label.text.length * size * 0.56) / 2 + padX + 3;
			const tall = (size * 1.25) / 2 + padY + 2;
			const box: [number, number, number, number] = [
				x + label.dx - half,
				y + label.dy - tall,
				x + label.dx + half,
				y + label.dy + tall
			];
			const inside =
				box[0] >= free[0] && box[1] >= free[1] && box[2] <= free[2] && box[3] <= free[3];
			if (!inside) continue;
			if (boxes.some((b) => box[0] < b[2] && b[0] < box[2] && box[1] < b[3] && b[1] < box[3]))
				continue;
			boxes.push(box);
			shown.push(label);
		}
		this.setState({ shown });
	}

	renderLayers() {
		return new TextLayer<MapLabel>({
			...this.props,
			id: `${this.props.id}-text`,
			data: this.state.shown,
			getPosition: (d) => [d.lon, d.lat],
			getText: (d) => d.text,
			getPixelOffset: (d) => [d.dx, d.dy],
			getColor: (d) => d.color,
			updateTriggers: {
				...this.props.updateTriggers,
				getPixelOffset: this.state.shown,
				getColor: this.state.shown
			}
		});
	}
}
