"""Read screen metadata without materializing a full outage matrix."""

from __future__ import annotations

import json
from collections.abc import Callable, Iterator
from copy import deepcopy
from math import isfinite
from typing import Any, TextIO, TypedDict

from ._common import Row, encode
from ._export import csv_table, dataframe

Progress = Callable[[int, int], bool | None]


class RunOptions(TypedDict, total=False):
    threads: int
    chunk: int
    start: int
    count: int | None
    progress: Progress | None


def schedule(threads: int, chunk: int, start: int, count: int | None) -> str:
    return encode({"threads": threads, "chunk": chunk, "start": start, "count": count})


def _loading(mw: float | None, limit: float | None) -> float | None:
    if mw is None or limit is None or limit <= 0:
        return None
    ratio = abs(mw) / limit
    return ratio if isfinite(ratio) else None


class ScreenReport:
    """Summary and row snapshots of a single screen or a slice of it.

    The flat buffer uses one f64 per branch and outage pair. Missing flows
    are NaN there and None in row dictionaries. Row edits are local copies.
    """

    def __init__(self, metadata: str | Row, buffer: bytes):
        self._data: Row = (
            json.loads(metadata) if isinstance(metadata, str) else metadata
        )
        rows = len(self._data.get("flow_table", []))
        columns = len(self._data.get("cases", self._data.get("outages", [])))
        if len(buffer) != rows * columns * 8:
            raise ValueError("flow buffer and screen dimensions disagree")
        self._buffer = bytes(buffer)
        self._shape = rows, columns

    @property
    def flow_values(self) -> memoryview[float]:
        """Read-only native-endian doubles in MW, ordered by branch then case."""
        return memoryview(self._buffer).cast("d")

    @property
    def flow_shape(self) -> tuple[int, int]:
        """Number of requested branches and number of included cases."""
        return self._shape

    def _flows(self) -> Iterator[Row]:
        values = self.flow_values
        _, width = self.flow_shape
        for i, meta in enumerate(self._data.get("flow_table", [])):
            limit = meta["rate_mw"]
            block = values[i * width : (i + 1) * width]
            mw = [v if isfinite(v) else None for v in block]
            loading = [_loading(v, limit) for v in mw]
            yield {**deepcopy(meta), "post_mw": mw, "post_loading": loading}

    @property
    def flow_table(self) -> list[Row]:
        """Expand the optional DC table into rows, including loading ratios."""
        return list(self._flows())

    @property
    def total(self) -> int:
        """Size of the whole study, even when a slice was requested."""
        return self._data["total"]

    @property
    def basis(self) -> str:
        return self._data["basis"]

    @property
    def threshold(self) -> float:
        return self._data["threshold"]

    @property
    def lines(self) -> list[Row]:
        return deepcopy(self._data["lines"])

    @property
    def outages(self) -> list[Row]:
        return deepcopy(self._data.get("outages", []))

    @property
    def cases(self) -> list[Row]:
        return deepcopy(self._data.get("cases", []))

    @property
    def violations(self) -> list[Row]:
        return deepcopy(self._data["violations"])

    @property
    def notes(self) -> list[Row]:
        return deepcopy(self._data.get("notes", []))

    def summary(self) -> Row:
        """Coverage and violation counts without reading the flow table."""
        summary = {
            k: v for k, v in self._data.items() if not isinstance(v, (list, dict))
        }
        if "base_flows" in self._data:
            summary["base_flows"] = dict(self._data["base_flows"])
        summary.setdefault("monitored", len(self._data["lines"]))
        for key in (
            "violations",
            "interface_violations",
            "voltage_violations",
            "base_voltage_violations",
            "notes",
        ):
            if key in self._data:
                summary[key] = len(self._data[key])
        # A violated zero limit or an overflowing ratio has no numeric loading.
        no_ratio = {
            row["line"]
            for row in self._data["violations"]
            if row["post_loading"] is None
        }
        summary["lines_above_threshold"] = sum(
            row["branch"] in no_ratio
            or (
                row["worst_loading"] is not None
                and row["worst_loading"] > self.threshold
            )
            for row in self._data["lines"]
        )
        return summary

    @property
    def raw(self) -> Row:
        """Return a detached dictionary, expanding any requested flow table."""
        data = deepcopy(self._data)
        if "flow_table" in data:
            data["flow_table"] = self.flow_table
        return data

    def to_json(self, *, indent: int | None = None) -> str:
        """Serialize the full report. Missing values become JSON nulls."""
        return json.dumps(self.raw, indent=indent, allow_nan=False)

    def to_dataframe(self, table: str = "lines") -> Any:
        """Return a pandas table. The DC flow table shares the owned MW buffer."""
        return dataframe(self._data, table, self.flow_values)

    def to_csv(
        self, output: TextIO | None = None, *, table: str = "lines"
    ) -> str | None:
        """Write to a text stream or return the CSV string when no stream is supplied."""
        return csv_table(self._data, table, output, self.flow_values)
