"""AC base powers, controller settings, named events and continuation."""

from __future__ import annotations

import json
from collections.abc import Sequence
from copy import deepcopy
from dataclasses import asdict, dataclass
from pathlib import Path
from typing import Any, TextIO, TypedDict, Unpack

from .. import _tellegen
from .._guard import guard, guard_class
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
from ._export import csv_table, dataframe
from ._report import Progress, RunOptions, ScreenReport, schedule


@dataclass(frozen=True)
class PowerFlowOptions:
    """Newton settings. A numeric q_limits defers switching to a pu mismatch."""

    tolerance: float = 1e-8
    max_iterations: int = 20
    start: str = "auto"
    q_limits: str | float = "immediately"
    q_switching: str = "all"
    switched_shunts: str = "case"
    taps: str = "case"
    phase_shifters: str = "case"
    step: str = "halving"
    slack: str = "single"

    def _options(self) -> Row:
        settings = asdict(self)
        settings["q_limits"] = (
            {"kind": self.q_limits}
            if isinstance(self.q_limits, str)
            else {"kind": "after_mismatch", "mismatch": self.q_limits}
        )
        settings["controls"] = {
            k: settings.pop(k) for k in ("switched_shunts", "taps", "phase_shifters")
        }
        return settings


@dataclass(frozen=True)
class ContinuationOptions:
    """Step lengths, correction budgets and weak-bus selection."""

    first_step: float = 0.25
    max_step: float = 0.25
    min_step: float = 1 / 1024
    step_iterations: int = 10
    max_controlled_steps: int = 4096
    arc_step: float = 0.02
    min_arc_step: float = 1e-6
    max_arc_step: float = 0.2
    max_arc_steps: int = 400
    past_fold: int = 3
    weakest: int = 10
    ehv_kv: float = 300.0


_DEFAULT_PF = PowerFlowOptions()
_DEFAULT_CPF = ContinuationOptions()


@dataclass(frozen=True)
class PowerFlowResult:
    """One AC result in MW, MVAr and degrees. Inspect status before using rows."""

    raw: Row
    info: Row

    @property
    def status(self) -> str:
        return self.raw["status"]

    @property
    def converged(self) -> bool:
        return self.status == "converged"

    @property
    def controls_settled(self) -> bool:
        return self.raw["controls_settled"]

    @property
    def iterations(self) -> int:
        return self.raw["iterations"]

    @property
    def buses(self) -> list[Row]:
        return self.raw["buses"]

    @property
    def generators(self) -> list[Row]:
        return self.raw["generators"]

    @property
    def branches(self) -> list[Row]:
        return self.raw["branches"]

    def summary(self) -> Row:
        tables = {"buses", "branches", "generators", "switched_shunts"}
        return {k: v for k, v in self.raw.items() if k not in tables}

    def to_dataframe(self, table: str = "buses") -> Any:
        return dataframe(self.raw, table)

    def to_csv(
        self, output: TextIO | None = None, *, table: str = "buses"
    ) -> str | None:
        return csv_table(self.raw, table, output)

    def to_json(self, *, indent: int | None = None) -> str:
        return json.dumps(self.raw, indent=indent, allow_nan=False)


@guard
def power_flow(
    source: Source,
    *,
    dispatch: Dispatch | None = None,
    prepare: Preparation = DEFAULT_PREPARATION,
    pf: PowerFlowOptions = _DEFAULT_PF,
    rating: str = "a",
) -> PowerFlowResult:
    """Solve once, retaining the final status even when Newton fails."""
    setup = encode({"prepare": prepare._options(), **pf._options()})
    data, info = _tellegen._contingency_power_flow(
        *snapshot(source), basis(dispatch), setup, encode(rating)
    )
    return PowerFlowResult(json.loads(data), json.loads(info))


class AcScreenReport(ScreenReport):
    @property
    def voltage_violations(self) -> list[Row]:
        return deepcopy(self._data["voltage_violations"])

    @property
    def base_voltage_violations(self) -> list[Row]:
        return deepcopy(self._data.get("base_voltage_violations", []))

    @property
    def base(self) -> Row:
        return deepcopy(self._data["base"])

    def summary(self) -> Row:
        return {**super().summary(), "base": self.base}


class ACOptions(TypedDict, total=False):
    threshold: float
    islands: str
    pf: PowerFlowOptions
    base_rating: str
    rating: str
    voltage: str | tuple[float, float]
    max_voltage_change: float | None
    line_loading: str
    transformer_loading: str
    min_flow_change: tuple[float, float] | None
    min_voltage_change: float | None
    prefilter: float | None
    kv: tuple[float, float] | None
    areas: Sequence[int] | None
    monitoring: Monitoring | None


class ScreenOptions(RunOptions, ACOptions):
    pass


def _options(**options: Unpack[ACOptions]) -> tuple[str, str]:
    if options.get("monitoring") is not None and (
        "voltage" in options or options.get("max_voltage_change") is not None
    ):
        error = _tellegen.TellegenInputError(
            "monitoring defines voltage limits. Omit voltage and max_voltage_change."
        )
        error.code = "REQUEST.MALFORMED"
        raise error
    return _encode_options(**options)


def _encode_options(
    *,
    threshold: float = 1.0,
    islands: str = "drop",
    pf: PowerFlowOptions = _DEFAULT_PF,
    base_rating: str = "a",
    rating: str = "b",
    voltage: str | tuple[float, float] = "emergency",
    max_voltage_change: float | None = None,
    line_loading: str = "power",
    transformer_loading: str = "power",
    min_flow_change: tuple[float, float] | None = None,
    min_voltage_change: float | None = None,
    prefilter: float | None = None,
    kv: tuple[float, float] | None = None,
    areas: Sequence[int] | None = None,
    monitoring: Monitoring | None = None,
) -> tuple[str, str]:
    band: Row
    if isinstance(voltage, str):
        band = {"kind": voltage}
    else:
        low, high = voltage
        band = {"kind": "fixed", "low": low, "high": high}
    change = None
    if min_flow_change is not None:
        mva, fraction = min_flow_change
        change = {"mva": mva, "of_rating": fraction}
    settings = encode(
        {
            "threshold": threshold,
            "islands": islands,
            "pf": pf._options(),
            "base_rating": base_rating,
            "rating": rating,
            "voltage": band,
            "max_voltage_change": max_voltage_change,
            "line_loading": line_loading,
            "transformer_loading": transformer_loading,
            "min_flow_change": change,
            "min_voltage_change": min_voltage_change,
            "prefilter": prefilter,
            "monitor": branch_filter(kv, areas),
        }
    )
    return settings, "" if monitoring is None else monitoring._files()


@guard_class
class AcScreener(Study):
    """Prepare and solve one AC base. Each screen takes its own solver options."""

    _native: _tellegen._AcScreener

    def __init__(
        self,
        source: Source,
        *,
        dispatch: Dispatch | None = None,
        prepare: Preparation = DEFAULT_PREPARATION,
        pf: PowerFlowOptions = _DEFAULT_PF,
        base: str = "case",
        min_mva: float | None = None,
    ):
        mode: Row = {"kind": base}
        if min_mva is not None:
            if base != "stored":
                raise ValueError("min_mva requires base='stored'")
            mode["min_mva"] = min_mva
        setup = encode({"prepare": prepare._options(), "base": mode, **pf._options()})
        self._native = _tellegen._AcScreener(*snapshot(source), basis(dispatch), setup)

    @property
    def bring_up(self) -> Row | None:
        """Held injections and control stages for a stored-state base."""
        return self.info["bring_up"]

    def base(self, rating: str = "a") -> PowerFlowResult:
        return PowerFlowResult(json.loads(self._native.base(encode(rating))), self.info)

    def screen(self, **options: Unpack[ScreenOptions]) -> AcScreenReport:
        return self._screen(None, **options)

    def screen_list(
        self,
        contingencies: ContingencyList | str | Path,
        **options: Unpack[ScreenOptions],
    ) -> AcScreenReport:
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
        **options: Unpack[ACOptions],
    ) -> AcScreenReport:
        result = self._native.screen(
            *_options(**options),
            schedule(threads, chunk, start, count),
            None if contingencies is None else contingencies._native,
            progress,
        )
        return AcScreenReport(*result)

    def detail(self, target: Target, **options: Unpack[ACOptions]) -> Row:
        return json.loads(
            self._native.detail(encode(target), False, *_options(**options))
        )

    def brute_force(self, target: Target, **options: Unpack[ACOptions]) -> Row:
        return json.loads(
            self._native.detail(encode(target), True, *_options(**options))
        )

    def continuation(
        self,
        case: Row,
        *,
        cpf: ContinuationOptions = _DEFAULT_CPF,
        **options: Unpack[ACOptions],
    ) -> Row:
        """Trace a connected branch-opening case and return the stopping reason."""
        return json.loads(
            self._native.continuation(
                encode(case), encode(asdict(cpf)), *_options(**options)
            )
        )
