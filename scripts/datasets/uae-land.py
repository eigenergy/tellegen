#!/usr/bin/env python3
"""Derive apps/web/static/examples/uae/land.geojson, the land around the UAE that
the demo draws when no basemap can be loaded (at a venue whose network blocks or
slows the tile hosts).

usage: python3 -I scripts/datasets/uae-land.py NE_ADMIN0_GEOJSON > \
           apps/web/static/examples/uae/land.geojson

NE_ADMIN0_GEOJSON is ne_10m_admin_0_countries.geojson of Natural Earth v5.1.2
(public domain),
https://raw.githubusercontent.com/nvkelso/natural-earth-vector/v5.1.2/geojson/ne_10m_admin_0_countries.geojson
(sha256 below). It is third-party input: it is parsed as JSON, only Polygon and
MultiPolygon coordinates and ADM0_A3 are read, and nothing in it is executed.

Every country is clipped to the box around the UAE, its rings simplified with
Douglas and Peucker's method to TOLERANCE degrees (about 300 m) and rounded to
four decimals. Each feature keeps one property, `uae`, true for the UAE.
"""
import hashlib
import json
import sys

SHA256 = "239eec57ac17f100a11e2536cffc56752c318b50ae765b0918ff7aab4ce8f255"
# West, south, east, north: the UAE with a margin for any camera the demo uses.
BOX = (49.5, 21.0, 58.5, 27.5)
TOLERANCE = 0.003


def clip(ring):
    """Sutherland and Hodgman: a closed ring clipped to BOX."""
    west, south, east, north = BOX
    edges = [
        (lambda p: p[0] >= west, lambda a, b: cut_x(a, b, west)),
        (lambda p: p[0] <= east, lambda a, b: cut_x(a, b, east)),
        (lambda p: p[1] >= south, lambda a, b: cut_y(a, b, south)),
        (lambda p: p[1] <= north, lambda a, b: cut_y(a, b, north)),
    ]
    points = ring[:-1]
    for inside, cut in edges:
        if not points:
            break
        out = []
        for i, b in enumerate(points):
            a = points[i - 1]
            if inside(b):
                if not inside(a):
                    out.append(cut(a, b))
                out.append(b)
            elif inside(a):
                out.append(cut(a, b))
        points = out
    return points + points[:1] if len(points) >= 3 else []


def cut_x(a, b, x):
    t = (x - a[0]) / (b[0] - a[0])
    return [x, a[1] + t * (b[1] - a[1])]


def cut_y(a, b, y):
    t = (y - a[1]) / (b[1] - a[1])
    return [a[0] + t * (b[0] - a[0]), y]


def simplify(points):
    """Douglas and Peucker, iteratively, keeping both ends."""
    if len(points) < 3:
        return points
    keep = [False] * len(points)
    keep[0] = keep[-1] = True
    stack = [(0, len(points) - 1)]
    while stack:
        first, last = stack.pop()
        (x1, y1), (x2, y2) = points[first], points[last]
        dx, dy = x2 - x1, y2 - y1
        norm = (dx * dx + dy * dy) ** 0.5
        best, index = 0.0, None
        for i in range(first + 1, last):
            px, py = points[i]
            d = abs(dy * px - dx * py + x2 * y1 - y2 * x1) / norm if norm else ((px - x1) ** 2 + (py - y1) ** 2) ** 0.5
            if d > best:
                best, index = d, i
        if index is not None and best > TOLERANCE:
            keep[index] = True
            stack += [(first, index), (index, last)]
    return [p for p, k in zip(points, keep) if k]


def ring_out(ring):
    clipped = clip(ring)
    if not clipped:
        return None
    simple = simplify(clipped)
    rounded = []
    for x, y in simple:
        p = [round(x, 4), round(y, 4)]
        if not rounded or rounded[-1] != p:
            rounded.append(p)
    return rounded if len(rounded) >= 4 else None


def main():
    raw = open(sys.argv[1], "rb").read()
    digest = hashlib.sha256(raw).hexdigest()
    if digest != SHA256:
        sys.exit(f"unexpected input sha256 {digest}")
    features = []
    for feature in json.loads(raw)["features"]:
        geometry = feature["geometry"]
        polygons = (
            [geometry["coordinates"]]
            if geometry["type"] == "Polygon"
            else geometry["coordinates"] if geometry["type"] == "MultiPolygon" else []
        )
        out = []
        for polygon in polygons:
            outer = ring_out(polygon[0])
            if outer:
                out.append([outer] + [r for r in map(ring_out, polygon[1:]) if r])
        if out:
            code = feature["properties"]["ADM0_A3"]
            features.append(
                {
                    "type": "Feature",
                    "properties": {"uae": code == "ARE"},
                    "geometry": {"type": "MultiPolygon", "coordinates": out},
                }
            )
    features.sort(key=lambda f: f["properties"]["uae"])
    json.dump(
        {
            "type": "FeatureCollection",
            "source": "Natural Earth v5.1.2, 1:10m admin 0 countries (public domain), clipped and simplified by scripts/datasets/uae-land.py",
            "features": features,
        },
        sys.stdout,
        separators=(",", ":"),
    )
    sys.stdout.write("\n")


if __name__ == "__main__":
    main()
