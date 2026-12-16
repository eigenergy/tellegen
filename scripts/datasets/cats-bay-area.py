"""Extract the nine CATS Bay Area county polygons from the Census KML archive.

Usage: python3 scripts/datasets/cats-bay-area.py cb_2024_us_county_500k.zip
Source: https://www2.census.gov/geo/tiger/GENZ2024/kml/cb_2024_us_county_500k.zip
"""

import json
import sys
import xml.etree.ElementTree as ET
from pathlib import Path
from zipfile import ZipFile

COUNTIES = {"06001", "06013", "06041", "06055", "06075", "06081", "06085", "06095", "06097"}
OUTPUT = Path(__file__).resolve().parents[2] / "apps/web/src/lib/studies/bay-area.json"
KML = {"k": "http://www.opengis.net/kml/2.2"}


def extract(archive: Path) -> dict:
    polygons = {}
    with ZipFile(archive) as source, source.open("cb_2024_us_county_500k.kml") as kml:
        for _, mark in ET.iterparse(kml, events=("end",)):
            if mark.tag != "{http://www.opengis.net/kml/2.2}Placemark":
                continue
            geoid = mark.findtext(".//k:SimpleData[@name='GEOID']", namespaces=KML)
            if geoid in COUNTIES:
                polygons[geoid] = [
                    [
                        [[float(v) for v in point.split(",")[:2]] for point in coords.text.split()]
                        for coords in polygon.findall(".//k:coordinates", KML)
                    ]
                    for polygon in mark.findall(".//k:Polygon", KML)
                ]
            mark.clear()
    if polygons.keys() != COUNTIES:
        raise ValueError("Census archive did not contain all nine counties")
    return polygons


if __name__ == "__main__":
    OUTPUT.write_text(json.dumps(extract(Path(sys.argv[1])), sort_keys=True, separators=(",", ":")) + "\n")
