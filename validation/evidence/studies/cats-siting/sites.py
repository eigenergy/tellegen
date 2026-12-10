"""Print CATS bus IDs covered by the nine county polygons (boundary included)."""
import csv
import json
import sys
from pathlib import Path


def position(x, y, ring):
    winding = 0
    for (ax, ay), (bx, by) in zip(ring, ring[1:]):
        dx, dy = bx - ax, by - ay
        cross = dx * (y - ay) - (x - ax) * dy
        if min(ax, bx) <= x <= max(ax, bx) and min(ay, by) <= y <= max(ay, by):
            precision = 2 * sys.float_info.epsilon * max(1, abs(ax), abs(ay), abs(bx), abs(by))
            if abs(cross) <= precision * (abs(dx) + abs(dy)):
                return 2
        if ay <= y < by and cross > 0:
            winding += 1
        if by <= y < ay and cross < 0:
            winding -= 1
    return 1 if winding else 0


def main():
    counties = json.loads(Path(sys.argv[2]).read_text())
    polygons = []
    for pieces in counties.values():
        for rings in pieces:
            xs, ys = zip(*rings[0])
            polygons.append((min(xs), max(xs), min(ys), max(ys), rings))

    sites = []
    with Path(sys.argv[1]).open() as handle:
        for bus in csv.DictReader(handle):
            x, y = float(bus["Lon"]), float(bus["Lat"])
            for xmin, xmax, ymin, ymax, rings in polygons:
                if xmin <= x <= xmax and ymin <= y <= ymax and position(x, y, rings[0]):
                    if all(position(x, y, hole) != 1 for hole in rings[1:]):
                        sites.append(int(bus["bus_i"]))
                        break
    print(json.dumps(sorted(sites)))


if __name__ == "__main__":
    main()
