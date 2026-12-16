"""Factor a DC network once and study changes at the selected schedule."""

from __future__ import annotations

import json
from collections.abc import Sequence
from pathlib import Path
from typing import TypedDict, Unpack

from .. import _tellegen
from .._guard import guard_class
from ._common import (
    DEFAULT_PREPARATION,
    ContingencyList,
    Dispatch,
    Monitoring,
    Preparation,
    Row,
    Source,
    Study,
    Target,
    basis,
    branch_filter,
    encode,
    snapshot,
)
from ._report import Progress, RunOptions, ScreenReport, schedule


class DCOptions(TypedDict, total=False):
    threshold: float
    block: int
    islands: str
    rating: str
    kv: tuple[float, float] | None
    areas: Sequence[int] | None
    monitoring: Monitoring | None


class ScreenOptions(RunOptions, DCOptions, total=False):
    flow_table: bool


def _options(
    *,
    threshold: float = 1.0,
    block: int = 64,
    islands: str = "drop",
    rating: str = "a",
    kv: tuple[float, float] | None = None,
    areas: Sequence[int] | None = None,
    monitoring: Monitoring | None = None,
    flow_table: bool = False,
) -> tuple[str, str]:
    settings = encode(
        {
            "threshold": threshold,
            "block": block,
            "islands": islands,
            "rating": rating,
            "monitor": branch_filter(kv, areas),
            "flow_table": flow_table,
        }
    )
    return settings, "" if monitoring is None else monitoring._files()


@guard_class
class Screener(Study):
    """Snapshot a Case or PowerIO module. Generator and branch rows start at one."""

    _native: _tellegen._DcScreener

    def __init__(
        self,
        source: Source,
        *,
        dispatch: Dispatch | None = None,
        prepare: Preparation = DEFAULT_PREPARATION,
        flows: str = "dc",
        losses: str = "none",
        susceptance: str = "nominal",
    ):
        setup = encode(
            {
                "prepare": prepare._options(),
                "flows": flows,
                "losses": losses,
                "susceptance": susceptance,
            }
        )
        self._native = _tellegen._DcScreener(*snapshot(source), basis(dispatch), setup)

    @property
    def factor(self) -> str:
        return self.info["factor"]

    def set_dispatch(self, dispatch: Dispatch | None = None) -> None:
        """Replace generator schedules in MW. No arguments restores setpoints."""
        self._native.set_dispatch(basis(dispatch))

    def screen(self, **options: Unpack[ScreenOptions]) -> ScreenReport:
        """Screen automatic outages. start and count slice the selected ordering."""
        return self._screen(None, **options)

    def screen_list(
        self,
        contingencies: ContingencyList | str | Path,
        **options: Unpack[ScreenOptions],
    ) -> ScreenReport:
        """Screen the expanded list in order, including unresolved positions."""
        if not isinstance(contingencies, ContingencyList):
            contingencies = ContingencyList(contingencies)
        return self._screen(contingencies, **options)

    def _screen(
        self,
        contingencies: ContingencyList | None,
        *,
        threads: int = 1,
        chunk: int = 256,
        start: int = 0,
        count: int | None = None,
        progress: Progress | None = None,
        flow_table: bool = False,
        **options: Unpack[DCOptions],
    ) -> ScreenReport:
        result = self._native.screen(
            *_options(flow_table=flow_table, **options),
            schedule(threads, chunk, start, count),
            None if contingencies is None else contingencies._native,
            progress,
        )
        return ScreenReport(*result)

    def operating_point(self, **options: Unpack[DCOptions]) -> Row:
        return json.loads(self._native.operating_point(*_options(**options)))

    def detail(self, target: Target, **options: Unpack[DCOptions]) -> Row:
        """Return post-outage flows for a branch row, UID or a named case dictionary."""
        return json.loads(
            self._native.detail(encode(target), False, *_options(**options))
        )

    def brute_force(self, target: Target, **options: Unpack[DCOptions]) -> list[Row]:
        """Rebuild and solve the selected outage independently."""
        return json.loads(
            self._native.detail(encode(target), True, *_options(**options))
        )
