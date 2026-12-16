"""Snapshot source edits, schedules and optional monitoring files."""

from __future__ import annotations

import json
from collections.abc import Mapping, Sequence
from copy import copy
from dataclasses import asdict, dataclass
from pathlib import Path
from typing import Any

from .. import Case, _encode_request, _tellegen
from .._guard import guard, guard_class
from .._module import ModuleInput, module_text

Source = Case | ModuleInput
Dispatch = Mapping[int, float]
Target = int | str | Mapping[str, Any]
Row = dict[str, Any]


@guard
def load_bytes(data: bytes, *, format: str | None = None) -> Case:
    """Parse an in-memory network with the same reader as tellegen.load."""
    return Case(_tellegen.parse_case(data, format))


def encode(value: Any) -> str:
    return _encode_request(value)


def snapshot(source: Source) -> tuple[str, str]:
    if not isinstance(source, Case):
        return module_text(source), encode({"changes": []})
    with source._lock:
        text = source.module_json
        edits = source.edits
        formula = source.branch_susceptance_formula
    changes = [
        {"kind": "add_load", "bus": key, "p_mw": mw}
        for key, mw in edits["demand"].items()
    ]
    changes.extend(
        {"kind": "adjust_branch_rating", "branch": key, "delta_mw": mw}
        for key, mw in edits["ratings"].items()
    )
    return text, encode({"changes": changes, "formula": formula})


def basis(dispatch: Dispatch | None) -> str:
    if dispatch is None:
        return encode({"kind": "setpoints"})
    return encode({"kind": "dispatch", "dispatch": list(dispatch.items())})


@dataclass(frozen=True)
class Preparation:
    """Use a merge rule or a threshold in pu, and an island rule or source bus ID."""

    merge: str | float = "none"
    island: str | int = "reference"
    hvdc: str = "inject"
    impedance_correction: bool = True
    stated_outputs: bool = False
    repair_switched_shunts: bool = False

    def _options(self) -> Row:
        options = asdict(self)
        options["merge"] = (
            {"kind": self.merge}
            if isinstance(self.merge, str)
            else {"kind": "psse_threshold", "threshold": self.merge}
        )
        options["island"] = (
            {"kind": self.island}
            if isinstance(self.island, str)
            else {"kind": "containing", "bus": self.island}
        )
        return options


DEFAULT_PREPARATION = Preparation()


def _text(data: str | Path) -> str:
    return data.read_text(encoding="utf-8-sig") if isinstance(data, Path) else data


@dataclass(frozen=True)
class Monitoring:
    """PSS/E or TARA instructions. A string is literal text. Only a Path reads a file."""

    mon: str | Path
    sub: str | Path = ""
    dialect: str = "psse"
    exc: str | Path | None = None
    includes: Mapping[str, str] | None = None

    def _files(self) -> str:
        return encode(
            {
                "mon": _text(self.mon),
                "sub": _text(self.sub),
                "exc": None if self.exc is None else _text(self.exc),
                "dialect": self.dialect,
                "name": self.exc.name if isinstance(self.exc, Path) else "study.exc",
                "includes": dict(self.includes or {}),
            }
        )


@guard_class
class ContingencyList:
    """Parse CON text, a Path, or ordered case dictionaries for repeated studies."""

    def __init__(
        self,
        source: str | Path | Sequence[Row],
        *,
        dialect: str = "psse",
        sub: str | Path = "",
    ):
        if isinstance(source, (str, Path)):
            self.text = _text(source)
        else:
            self.text = encode(list(source))
            dialect = "cases"
        self.dialect = dialect
        self._native = _tellegen._ContingencyList(self.text, dialect, _text(sub))

    def __len__(self) -> int:
        return len(self._native)

    @property
    def raw(self) -> Row:
        return json.loads(self._native.data())

    @property
    def cases(self) -> list[Row]:
        return self.raw.get("cases", [])

    @property
    def notes(self) -> list[Row]:
        return self.raw.get("notes", [])


def branch_filter(kv: tuple[float, float] | None, areas: Sequence[int] | None) -> Row:
    bounds = None
    if kv is not None:
        low, high = kv
        bounds = {"low": low, "high": high}
    return {"kv": bounds, "areas": None if areas is None else list(areas)}


@guard_class
class Study:
    """Network metadata and automatic outage selection shared by AC and DC."""

    _native: _tellegen._AcScreener | _tellegen._DcScreener

    @property
    def info(self) -> Row:
        """Preparation, diagnostics, rating warnings and study metadata."""
        return json.loads(self._native.info())

    @property
    def n_buses(self) -> int:
        return self.info["n_buses"]

    @property
    def n_branches(self) -> int:
        return self.info["n_branches"]

    @property
    def n_generators(self) -> int:
        return self.info["n_generators"]

    @property
    def base_mva(self) -> float:
        return self.info["base_mva"]

    @property
    def contingencies(self) -> int:
        return self._native.contingencies

    def restrict_outages(
        self,
        *,
        kv: tuple[float, float] | None = None,
        areas: Sequence[int] | None = None,
    ) -> int:
        """Select automatic outages. No arguments restores the full set."""
        return self._native.restrict_outages(encode(branch_filter(kv, areas)))

    def expand(self, contingencies: ContingencyList) -> ContingencyList:
        """Expand implicit outages against this network, retaining parse notes."""
        result = copy(contingencies)
        result._native = self._native.expand(contingencies._native)
        return result
