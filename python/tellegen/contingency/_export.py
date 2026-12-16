"""Optional data frames and streaming CSV exports."""

from __future__ import annotations

import csv
import io
import json
import math
from copy import deepcopy
from importlib import import_module
from typing import Any, TextIO

from ._common import Row


def _rows(data: Row, table: str) -> list[Row]:
    if "buses" in data:
        choices = {"buses", "generators", "branches", "switched_shunts"}
    else:
        choices = {
            "cases" if "cases" in data else "outages",
            "lines",
            "violations",
            "interfaces",
            "interface_violations",
            "notes",
        }
        if data["basis"] == "ac":
            choices.update(("voltage_violations", "base_voltage_violations"))
        else:
            choices.add("flow_table")
    if table not in choices:
        raise ValueError(f"unknown table {table!r}, choose from {sorted(choices)}")
    return data.get(table, [])


def dataframe(data: Row, table: str, values: memoryview[float] | None = None) -> Any:
    rows = _rows(data, table)
    try:
        pd = import_module("pandas")
    except ModuleNotFoundError as exc:
        if exc.name != "pandas":
            raise
        raise ImportError("install tellegen[frames] to use to_dataframe()") from exc
    start = data.get("start", 0)
    if table != "flow_table":
        index = None
        if table == "cases":
            index = pd.RangeIndex(start, start + len(rows), name="case")
        return pd.DataFrame(deepcopy(rows), index=index)
    np = import_module("numpy")
    index = pd.Index([row["branch"] for row in rows], name="branch")
    if "cases" in data:
        names = [case["name"] for case in data["cases"]]
        columns = pd.MultiIndex.from_arrays(
            [range(start, start + len(names)), names], names=["case", "name"]
        )
    else:
        columns = pd.Index([row["branch"] for row in data["outages"]], name="outage")
    matrix = np.frombuffer(values, dtype="=f8").reshape((len(index), len(columns)))
    return pd.DataFrame(matrix, index=index, columns=columns, copy=False)


def _cell(value: Any) -> Any:
    if isinstance(value, (dict, list, bool)):
        return json.dumps(
            value, allow_nan=False, ensure_ascii=False, separators=(",", ":")
        )
    return value


def csv_table(
    data: Row,
    table: str,
    output: TextIO | None,
    values: memoryview[float] | None = None,
) -> str | None:
    """Write one record at a time, including wide DC flow rows."""
    if output is None:
        text = io.StringIO(newline="")
        csv_table(data, table, text, values)
        return text.getvalue()
    rows = _rows(data, table)
    writer = csv.writer(output)
    start = data.get("start", 0)
    if table == "flow_table" and values is not None:
        if "cases" in data:
            labels = [
                f"{i} {case['name']}" for i, case in enumerate(data["cases"], start)
            ]
        else:
            labels = [str(row["branch"]) for row in data["outages"]]
        writer.writerow(["branch", *labels])
        width = len(labels)
        for i, row in enumerate(rows):
            block = values[i * width : (i + 1) * width]
            writer.writerow(
                [row["branch"], *(v if math.isfinite(v) else "" for v in block)]
            )
    elif rows:
        fields = list(dict.fromkeys(key for row in rows for key in row))
        cases = table == "cases"
        writer.writerow(["case", *fields] if cases else fields)
        for i, row in enumerate(rows, start):
            cells = [_cell(row.get(key)) for key in fields]
            writer.writerow([i, *cells] if cases else cells)
    return None
