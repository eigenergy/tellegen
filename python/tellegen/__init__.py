"""Solve a network with Tellegen.

    >>> import powerio
    >>> import tellegen
    >>> case = tellegen.Case(powerio.parse("case30.m"))
    >>> result = case.solve()
"""

from __future__ import annotations

import json
import os
import sys
from threading import RLock
from typing import (
    Any,
    Callable,
    Dict,
    Iterable,
    Literal,
    Mapping,
    Optional,
    Sequence,
    TypedDict,
    Union,
    cast,
)

from . import _tellegen
from ._guard import guard, guard_class
from ._module import ModuleInput, module_text
from ._switching import solve_lacots_gap

TellegenError = _tellegen.TellegenError
TellegenInputError = _tellegen.TellegenInputError
IslandReferenceError = _tellegen.IslandReferenceError
TellegenSolveError = _tellegen.TellegenSolveError
PANIC_CODE = _tellegen.PANIC_CODE


class SolveStopped(TellegenSolveError):
    """A time limit, iteration limit or callback stopped the solve.

    `.reason` is `"time_limit"`, `"iteration_limit"` or `"requested"`.
    `.result` includes the iteration count. Its `response` holds the last
    voltages, flows and dispatch without prices. If no point was available,
    `response`, `max_violation` and `feasible` are all None.
    """

    def __init__(self, message: str, reason: str, result: Dict[str, Any]) -> None:
        super().__init__(message)
        self.reason = reason
        self.result = result
        self.code = "SOLVE.CANCELLED" if reason == "requested" else "SOLVE.NOT_CONVERGED"


class SolveInterrupted(KeyboardInterrupt):
    """Ctrl-C stopped a solve. This interrupts a loop over cases as usual.

    `.result` is the same report as on `SolveStopped`, or `None` if the
    interrupt occurred outside the solver's progress checks.
    """

    def __init__(self, result: Optional[Dict[str, Any]] = None) -> None:
        super().__init__("solve interrupted")
        self.result = result


__version__ = _tellegen.__version__

__all__ = [
    "DC_FORMULAS",
    "PANIC_CODE",
    "AcPfOptions",
    "Case",
    "IslandReferenceError",
    "SolveInterrupted",
    "SolveStopped",
    "TellegenError",
    "TellegenInputError",
    "TellegenSolveError",
    "__version__",
    "capabilities",
    "formulations",
    "load",
    "load_ir",
    "resolve_format",
    "solve",
    "solve_lacots_gap",
    "solve_ots",
    "versions",
]

#: Formulations supported by the compiled engine.
FORMULATIONS = tuple(
    entry["formulation"]
    for entry in json.loads(_tellegen.capabilities_json())
    if entry["available"]
)
DC_FORMULAS = (
    "series_susceptance",
    "series_susceptance_no_phase_shift",
    "tap_adjusted_reactance",
    "tap_adjusted_series_susceptance",
    "reactance_only",
)

_PathLike = Union[str, "os.PathLike[str]"]


@guard
def resolve_format(token: str) -> Optional[str]:
    """The canonical spelling of a PowerIO format token, or None if unknown."""
    return _tellegen.resolve_format(token)


@guard
def capabilities() -> Any:
    """What this build supports, per formulation.

    A list of `{formulation, available, blocks, operands, parameters}`. Any
    (operand, parameter) pair listed for a formulation is a valid sensitivity
    request against it.
    """
    return json.loads(_tellegen.capabilities_json())


@guard
def formulations() -> tuple:
    """The formulations this build can actually solve, in capability order."""
    return tuple(
        entry["formulation"] for entry in capabilities() if entry.get("available")
    )


@guard
def versions() -> Dict[str, str]:
    """Versions behind this wheel: the binding, the engine crate, and PowerIO IR."""
    return {
        "tellegen": _tellegen.__version__,
        "engine": _tellegen.ENGINE_VERSION,
        "powerio_ir": f"pio-ir/{_tellegen.POWERIO_IR_VERSION}",
    }


#: A progress callback: receives each progress event as a dict (`{"event":
#: "phase", "label": ...}` or `{"event": "iteration", "iteration": ...,
#: "objective": ..., "primal_infeasibility": ..., "dual_infeasibility": ...,
#: "barrier": ..., "restoration": ..., "elapsed_s": ...}`). Returning `False`
#: or raising `StopIteration` stops the solve.
ProgressCallback = Callable[[Dict[str, Any]], Optional[bool]]
_OpfStart = Union[str, Mapping[str, Any]]
_SoftLimits = Union[bool, Mapping[str, Any]]


def _request_object(pairs: list[tuple[str, Any]]) -> Dict[str, Any]:
    result: Dict[str, Any] = {}
    for key, value in pairs:
        if key in result:
            raise ValueError(f"duplicate request field {key!r}")
        result[key] = value
    return result


def _encode_request(request: Dict[str, Any]) -> str:
    try:
        return json.dumps(request, allow_nan=False)
    except (ValueError, TypeError, OverflowError) as exc:
        error = TellegenInputError(f"bad request JSON: {exc}")
        error.code = "REQUEST.MALFORMED"
        raise error from exc


def _solver_settings(
    solver: Optional[Mapping[str, Any]], time_limit: Optional[float]
) -> Dict[str, Any]:
    try:
        if solver is not None and not isinstance(solver, Mapping):
            raise TypeError("solver must be a mapping")
        settings = {} if solver is None else dict(solver)
        if time_limit is not None:
            settings["time_limit_s"] = float(time_limit)
        return settings
    except (ValueError, TypeError, OverflowError) as exc:
        error = TellegenInputError(f"bad solver settings: {exc}")
        error.code = "REQUEST.MALFORMED"
        raise error from exc

class AcPfOptions(TypedDict, total=False):
    """Per-call AC power flow options. Missing keys use the engine defaults."""

    tolerance: float
    max_iterations: int
    fallback_to_flat: bool
    restarts: int
    enforce_q_limits: bool
    q_limit_tolerance: float
    max_q_rounds: int
    reference_policy: Literal["designate", "stated"]


def _with_controls(
    request_json: str,
    time_limit: Optional[float],
    opf_start: Optional[_OpfStart],
    soft_limits: Optional[_SoftLimits],
    solver: Optional[Mapping[str, Any]],
    limits: Optional[Mapping[str, Any]],
    objective: Optional[str],
) -> str:
    if all(x is None for x in (time_limit, opf_start, soft_limits, solver, limits, objective)):
        return request_json
    overrides = _solver_settings(solver, time_limit)
    try:
        request = (
            json.loads(request_json, object_pairs_hook=_request_object)
            if request_json.strip() else {}
        )
        if not isinstance(request, dict):
            raise ValueError("expected a JSON object")
        if solver is not None or time_limit is not None:
            settings = request.get("solver")
            if settings is None:
                settings = {}
            if not isinstance(settings, dict):
                raise ValueError("solver must be a JSON object")
            settings.update(overrides)
            request["solver"] = settings
        if opf_start is not None:
            if not isinstance(opf_start, (str, Mapping)):
                raise TypeError("opf_start must be a name or a mapping")
            request["opf_start"] = (
                {"from": opf_start} if isinstance(opf_start, str) else dict(opf_start)
            )
        if limits is not None:
            if not isinstance(limits, Mapping):
                raise TypeError("limits must be a mapping")
            request["limits"] = dict(limits)
        if objective is not None:
            request["objective"] = objective
        if soft_limits is False:
            request.pop("soft_limits", None)
        elif soft_limits is not None:
            if soft_limits is not True and not isinstance(soft_limits, Mapping):
                raise TypeError("soft_limits must be a boolean or a mapping")
            request["soft_limits"] = {} if soft_limits is True else dict(soft_limits)
    except (ValueError, TypeError, OverflowError) as exc:
        error = TellegenInputError(f"bad request JSON: {exc}")
        error.code = "REQUEST.MALFORMED"
        raise error from exc
    return _encode_request(request)


@guard
def solve(
    module_json: ModuleInput,
    request_json: str = "",
    *,
    callback: Optional[ProgressCallback] = None,
    time_limit: Optional[float] = None,
    opf_start: Optional[_OpfStart] = None,
    soft_limits: Optional[_SoftLimits] = None,
    limits: Optional[Mapping[str, Any]] = None,
    objective: Optional[str] = None,
    solver: Optional[Mapping[str, Any]] = None,
) -> Dict[str, Any]:
    """Solve a PowerIO module. The default calculation is DC OPF.

    For AC power flow, put `start` and an `ac_options` object in the request.
    Its keys are the fields of `AcPfOptions`.

    AC OPF accepts the same `callback`, `time_limit`, `opf_start`,
    `soft_limits`, `limits`, `objective` and `solver` options as `Case.solve`. Keyword arguments
    override the corresponding request fields. `solver` updates individual
    settings and `time_limit` takes precedence over `solver.time_limit_s`.
    A stop raises `SolveStopped`. Ctrl-C raises `SolveInterrupted`.
    """
    return _solve(
        lambda request, observer: _tellegen.solve_module_controlled(
            module_text(module_json), request, observer
        ),
        request_json,
        callback=callback,
        time_limit=time_limit,
        opf_start=opf_start,
        soft_limits=soft_limits,
        limits=limits,
        objective=objective,
        solver=solver,
    )


def _solve(
    run: Callable[[str, Optional[ProgressCallback]], tuple[Union[str, Dict[str, Any]], bool]],
    request_json: str,
    *,
    callback: Optional[ProgressCallback] = None,
    time_limit: Optional[float] = None,
    opf_start: Optional[_OpfStart] = None,
    soft_limits: Optional[_SoftLimits] = None,
    limits: Optional[Mapping[str, Any]] = None,
    objective: Optional[str] = None,
    solver: Optional[Mapping[str, Any]] = None,
) -> Dict[str, Any]:
    try:
        request = _with_controls(request_json, time_limit, opf_start, soft_limits, solver, limits, objective)
        result, interrupted = run(request, callback)
        outcome = json.loads(result) if isinstance(result, str) else result
    except SolveInterrupted:
        raise
    except KeyboardInterrupt as exc:
        # Ctrl-C ended a solve that left no point to report.
        raise SolveInterrupted(None) from exc
    kind = outcome.pop("outcome")
    if kind == "solved":
        if interrupted:
            raise SolveInterrupted(None)
        return outcome
    if interrupted:
        raise SolveInterrupted(outcome)
    reason = outcome["reason"]
    words = {
        "time_limit": "stopped at its time limit",
        "iteration_limit": "stopped at its iteration limit",
    }.get(reason, "stopped on request")
    residual = outcome["max_violation"]
    detail = (
        "no point available"
        if residual is None
        else f"largest residual {residual:.3e} per unit"
    )
    raise SolveStopped(
        f"AC OPF solve {words} after {outcome['iterations']} total iterations ({detail})",
        reason,
        outcome,
    )


@guard
def solve_ots(
    module_json: ModuleInput, *, model: str = "lacots", topology_limit: int = 1000,
    restore: bool = True,
    callback: Optional[ProgressCallback] = None,
    time_limit: Optional[float] = None,
    solver: Optional[Mapping[str, Any]] = None,
) -> Dict[str, Any]:
    """Search a PowerIO network, AC OPF or AC OTS module for a switching plan.

    A typed instance retains its branch choices, costs, limits and islanding
    policy. The search visits status vectors
    in increasing number of changes. `topology_limit` bounds work and
    `exhausted` reports whether the search finished. A local AC failure is
    counted in `failed`. Inspect both fields before interpreting the incumbent.

    `best` contains the selected status vector and dispatch or is None. DCOTS
    and LACOTS attempt AC redispatch when requested. A successful restoration
    or direct ACOTS solution supplies a PowerIO AcOtsSolution in `ac_solution_ir`.

    `callback` receives the progress events (see `ProgressCallback`): a phase
    per topology, and the AC solves' phases (prefixed with the topology or
    the restoration attempt) and iterations. `time_limit` seconds (the
    `solver` mapping's `time_limit_s`) cover the search and the restoration.
    A stopped search keeps its incumbent in `best` and skips restoration.
    It sets `stopped` to `"time_limit"` or `"requested"` and `exhausted`
    to False. A skipped or interrupted AC redispatch reports
    `{"status": "stopped", "reason": ...}`. `solver`'s `max_iterations` and
    tolerances apply to each AC solve alone, and an AC dispatch that runs
    out of iterations is counted in `failed`. The standalone AC OPF options
    `accuracy`, `recovery`, `threads`, `print_level` and `pounce_options` are
    unavailable for switching. Ctrl-C raises
    `SolveInterrupted` with the report on `.result`.
    """
    # The native ABI accepts a Rust usize, whose maximum is 2 * sys.maxsize + 1.
    if (isinstance(topology_limit, bool) or not isinstance(topology_limit, int)
            or not 0 < topology_limit <= 2 * sys.maxsize + 1):
        error = TellegenInputError("topology_limit must be a positive integer that fits in usize")
        error.code = "REQUEST.MALFORMED"
        raise error
    settings = _solver_settings(solver, time_limit)
    try:
        report_json, interrupted = _tellegen.solve_ots_module(
            module_text(module_json), model, topology_limit, restore, callback,
            _encode_request(settings) if settings else "",
        )
    except SolveInterrupted:
        raise
    except KeyboardInterrupt as exc:
        raise SolveInterrupted(None) from exc
    report = json.loads(report_json)
    if interrupted:
        raise SolveInterrupted(report)
    return report


@guard
def load(
    source: _PathLike,
    *,
    format: Optional[str] = None,
    branch_susceptance_formula: Optional[str] = None,
) -> "Case":
    """Open a file with the bundled PowerIO reader and return an unsolved case."""
    path = os.fspath(source)
    suffix = os.path.splitext(os.fsdecode(path))[1] if format is None else ""
    with open(path, "rb") as handle:
        text = _tellegen.parse_case(handle.read(), format, suffix=suffix)
    return Case(text, branch_susceptance_formula=branch_susceptance_formula)


@guard
def load_ir(
    module_json: str, *, branch_susceptance_formula: Optional[str] = None
) -> "Case":
    """Create a case from serialized PowerIO module text."""
    if not isinstance(module_json, str):
        raise TellegenInputError("module_json must be a str of PowerIO IR")
    return Case(module_json, branch_susceptance_formula=branch_susceptance_formula)


@guard_class
class Case:
    """A PowerIO module and its current operating point.

    Demand and rating edits are absolute deltas from the base case, the way the
    browser's protocol treats them: `update(demand={2: 50})` twice is the same
    state as once, not 100 MW. `reset()` returns to the base case.
    """

    __slots__ = (
        "_lock",
        "_parsed",
        "_formulation",
        "_demand",
        "_ratings",
        "_solution",
        "_solution_revision",
        "_solution_ac_controls",
        "_branch_susceptance_formula",
    )

    def __init__(
        self,
        module_json: ModuleInput,
        formulation: str = "dcopf",
        *,
        branch_susceptance_formula: Optional[str] = None,
    ) -> None:
        self._lock = RLock()
        self._parsed = _tellegen._ParsedCase(module_text(module_json))
        self._formulation = self._checked_formulation(formulation)
        self._demand: Dict[str, float] = {}
        self._ratings: Dict[str, float] = {}
        self._solution: Optional[Dict[str, Any]] = None
        self._solution_revision = 0
        self._solution_ac_controls: Dict[str, Any] = {}
        self.branch_susceptance_formula = branch_susceptance_formula

    def __getstate__(self) -> tuple[Any, Dict[str, Any]]:
        # Keep the original slot-based pickle format for multiprocessing.
        # Each copy prepares its own native model on demand.
        with self._lock:
            attrs, slots = cast(tuple[Any, Dict[str, Any]], super().__getstate__())
            del slots["_lock"], slots["_solution_revision"]
            if not slots["_solution_ac_controls"]:
                del slots["_solution_ac_controls"]
            slots["_module_json"] = slots.pop("_parsed").module_json
            return attrs, slots

    def __setstate__(self, state: tuple[Any, Dict[str, Any]]) -> None:
        attrs, slots = state
        self._lock = RLock()
        self._parsed = _tellegen._ParsedCase(slots["_module_json"])
        self._solution_ac_controls = {}
        self._solution_revision = 0  # Older pickles have no in-flight solve counter.
        self._branch_susceptance_formula: Optional[str] = None  # Absent in early saved cases.
        if attrs:
            vars(self).update(attrs)
        for key, value in slots.items():
            if key != "_module_json":
                setattr(self, key, value)

    @staticmethod
    def _checked_formulation(name: str) -> str:
        if name not in FORMULATIONS:
            raise TellegenInputError(
                f"formulation must be one of {list(FORMULATIONS)}, not {name!r}"
            )
        return name

    # -- state ---------------------------------------------------------------

    def _invalidate_solution(self) -> None:
        self._solution_revision += 1
        self._solution = None
        self._solution_ac_controls = {}

    @property
    def formulation(self) -> str:
        """The formulation the next solve will use."""
        return self._formulation

    @formulation.setter
    def formulation(self, name: str) -> None:
        name = self._checked_formulation(name)
        with self._lock:
            if name != self._formulation:
                self._formulation = name
                self._invalidate_solution()

    @property
    def branch_susceptance_formula(self) -> Optional[str]:
        """DC convention; None inherits the instance or the legacy network default."""
        return self._branch_susceptance_formula

    @branch_susceptance_formula.setter
    def branch_susceptance_formula(self, name: Optional[str]) -> None:
        if name is not None and name not in DC_FORMULAS:
            raise TellegenInputError(f"unknown branch_susceptance_formula {name!r}")
        with self._lock:
            self._branch_susceptance_formula = name
            self._invalidate_solution()

    @property
    def module_json(self) -> str:
        """The stored PowerIO module, as the engine received it."""
        return self._parsed.module_json

    @property
    def _module_json(self) -> str:
        return self.module_json

    @_module_json.setter
    def _module_json(self, text: str) -> None:
        # Some callers replace the private source string between solves.
        with self._lock:
            self._parsed = _tellegen._ParsedCase(text)
            self._invalidate_solution()

    @property
    def edits(self) -> Dict[str, Dict[str, float]]:
        """The current absolute edit set, as MW deltas from the base case."""
        with self._lock:
            return {"demand": dict(self._demand), "ratings": dict(self._ratings)}

    # -- solving -------------------------------------------------------------

    def _request(self, start: Optional[str]) -> Dict[str, Any]:
        request: Dict[str, Any] = {"formulation": self._formulation}
        if start is not None:
            request["start"] = start
        if self._branch_susceptance_formula is not None:
            request["branch_susceptance_formula"] = self._branch_susceptance_formula
        edits: Dict[str, Any] = {}
        if self._demand:
            edits["deltas"] = self._demand
        if self._ratings:
            edits["rates"] = self._ratings
        if edits:
            request["edits"] = edits
        return request

    def solve(
        self,
        *,
        sensitivities: Optional[Sequence[Mapping[str, Any]]] = None,
        start: Optional[str] = None,
        ac_options: Optional[AcPfOptions] = None,
        tolerance: Optional[float] = None,
        max_iterations: Optional[int] = None,
        fallback_to_flat: Optional[bool] = None,
        restarts: Optional[int] = None,
        enforce_q_limits: Optional[bool] = None,
        q_limit_tolerance: Optional[float] = None,
        max_q_rounds: Optional[int] = None,
        reference_policy: Optional[Literal["designate", "stated"]] = None,
        callback: Optional[ProgressCallback] = None,
        time_limit: Optional[float] = None,
        opf_start: Optional[_OpfStart] = None,
        soft_limits: Optional[_SoftLimits] = None,
        limits: Optional[Mapping[str, Any]] = None,
        objective: Optional[str] = None,
        solver: Optional[Mapping[str, Any]] = None,
    ) -> Dict[str, Any]:
        """Solve at the current edit set and return the response.

        For AC power flow, `start="case"` starts Newton from the voltages
        stored in the module. Omitting `start` or passing `"flat"` uses a
        flat start. Pass `ac_options` as a dict or use individual keyword
        arguments, which override matching entries for this call.

        * `tolerance` bounds the largest absolute power mismatch (pu).
          `max_iterations` caps Newton steps per reactive limit round.
        * `fallback_to_flat` enables the flat fallback after a failed case
          start. `restarts` caps further deterministic perturbations.
        * `enforce_q_limits` switches PV buses to PQ beyond
          `q_limit_tolerance` (pu). `max_q_rounds` counts the initial
          solve and each subsequent round per start.
        * `reference_policy="stated"` holds every reference bus the case
          states at its stated voltage and angle, several per island if the
          case states them, and raises `IslandReferenceError` before
          iterating when an energized island states no in-service reference
          or is made only of references, or a reference hosts no in-service
          generator. The default,
          `"designate"`, picks a reference where needed and reports it in
          `diagnostics`. The result's `reference_policy` records the policy.

        The response carries only the blocks the formulation defines, so read
        `capabilities()` rather than assuming `lmp` is present: AC power flow has
        no prices, and DC power flow has neither prices nor dispatch.

        For AC OPF, `callback` receives each phase and iteration. Return
        `False` or raise `StopIteration` to stop. A callback stop or a limit
        raises `SolveStopped`. Ctrl-C raises `SolveInterrupted`.

        * `solver` accepts `time_limit_s`, `max_iterations`, `tolerance`,
          `constraint_tolerance` and `acceptable_tolerance`. `time_limit`
          overrides the wall clock limit in seconds.
          Use `solver={"accuracy": "tight"}` for a maximum bus mismatch of
          1e-8 per unit. Add `"recovery": False` to disable retries or
          `"print_level": 5` to log iterations.
        * `objective` selects `"cost"`, `"losses"` (MW), or `"feasibility"`.
        * `limits` selects thermal and angle-difference constraints.
        * `opf_start` is where it starts: `"case"` (the default), `"flat"`,
          `"power_flow"`, `"dc_opf"`, or a previous solution as
          `{"from": "solution", "vm": ..., "va": ..., "dispatch": ...}` taken
          from a response.
        * `soft_limits=True` (or `{"penalty": ..., "thermal": ...,
          "voltage": ..., "angle": ...}`) allows violations at a cost and
          lists each one in `limit_violations`.
        """
        return self._run(
            sensitivities=sensitivities,
            start=start,
            ac_options=ac_options,
            overrides={
                "tolerance": tolerance,
                "max_iterations": max_iterations,
                "fallback_to_flat": fallback_to_flat,
                "restarts": restarts,
                "enforce_q_limits": enforce_q_limits,
                "q_limit_tolerance": q_limit_tolerance,
                "max_q_rounds": max_q_rounds,
                "reference_policy": reference_policy,
            },
            callback=callback,
            time_limit=time_limit,
            opf_start=opf_start,
            soft_limits=soft_limits,
            limits=limits,
            objective=objective,
            solver=solver,
        )

    def _run(
        self,
        *,
        demand: Optional[Dict[str, float]] = None,
        ratings: Optional[Dict[str, float]] = None,
        sensitivities: Optional[Sequence[Mapping[str, Any]]] = None,
        start: Optional[str] = None,
        reuse: bool = False,
        replay: bool = False,
        ac_options: Optional[Mapping[str, Any]] = None,
        overrides: Optional[Dict[str, Any]] = None,
        **controls: Any,
    ) -> Dict[str, Any]:
        # Publish edits together with the snapshot that will be solved.
        # We replace the edit dicts wholesale, so older snapshots remain valid.
        with self._lock:
            if reuse and self._solution is not None:
                return self._solution
            if demand is not None:
                self._demand = demand
            if ratings is not None:
                self._ratings = ratings
            if sensitivities is None:
                self._invalidate_solution()
            revision = self._solution_revision
            parsed = self._parsed
            # Implicit solves historically dispatch through a subclass override.
            implicit = reuse or demand is not None or ratings is not None
            override = implicit and type(self).solve is not Case.solve
            if replay:
                start = self._solution_ac_controls.get("start")
                ac_options = self._solution_ac_controls.get("ac_options")
            request = {} if override else self._request(start)

        if override:
            return self.solve()
        # Neither the solver nor caller code (including callbacks) needs the lock.
        if ac_options is not None and not isinstance(ac_options, Mapping):
            error = TellegenInputError("ac_options must be a mapping")
            error.code = "REQUEST.MALFORMED"
            raise error
        options = dict(ac_options) if ac_options is not None else {}
        if overrides:
            options.update({k: v for k, v in overrides.items() if v is not None})
        if options or ac_options is not None:
            request["ac_options"] = options
        if sensitivities:
            request["sensitivities"] = list(sensitivities)
        solution = _solve(parsed.solve, _encode_request(request), **controls)
        with self._lock:
            if sensitivities is None and revision == self._solution_revision:
                self._solution = solution
                if self._formulation == "acpf":
                    self._solution_ac_controls = {"start": start, "ac_options": options}
        return solution

    @property
    def solution(self) -> Dict[str, Any]:
        """The solved response at the current edit set, solving if needed."""
        return self._run(reuse=True)

    def update(
        self,
        *,
        demand: Optional[Mapping[Any, float]] = None,
        ratings: Optional[Mapping[Any, float]] = None,
    ) -> Dict[str, Any]:
        """Set demand and rating deltas absolutely, then re-solve exactly.

        Keys are bus or branch identities: an integer id, or a PowerIO uid
        string such as `"buses:1"`. A delta of 0 removes the edit.
        """
        if demand is None and ratings is None:
            raise TellegenInputError("pass demand=..., ratings=..., or both")
        return self._run(
            demand=self._checked_deltas(demand) if demand is not None else None,
            ratings=self._checked_deltas(ratings) if ratings is not None else None,
        )

    @staticmethod
    def _checked_deltas(deltas: Mapping[Any, float]) -> Dict[str, float]:
        checked: Dict[str, float] = {}
        for key, value in deltas.items():
            number = float(value)
            if number != number or number in (float("inf"), float("-inf")):
                raise TellegenInputError(f"delta for {key!r} must be finite")
            if number == 0.0:
                continue
            checked[str(key)] = number
        return checked

    def reset(self) -> Dict[str, Any]:
        """Drop every edit, returning to the base case, and re-solve."""
        return self._run(demand={}, ratings={})

    def sensitivity(
        self,
        operand: Mapping[str, Any],
        parameter: Union[str, Mapping[str, Any]],
        *,
        indices: Optional[Iterable[int]] = None,
        mode: str = "Auto",
    ) -> Dict[str, Any]:
        """One sensitivity cell against the current operating point.

        AC power flow reuses the cached solution's start and Newton options.

        `operand` and `parameter` use the engine's externally tagged spelling,
        e.g. `{"Price": "Active"}` and `{"Demand": "Active"}`, or the bare string
        `"LineLimit"`. Any pair `capabilities()` lists for this formulation is
        valid.

        Note `indices` are DENSE zero-based positions along the parameter axis
        over in-service elements, not source bus or branch ids. Read the
        returned `cols[].element` to map a column back to an identity.
        """
        cell: Dict[str, Any] = {"operand": dict(operand), "mode": mode}
        cell["parameter"] = parameter if isinstance(parameter, str) else dict(parameter)
        if indices is not None:
            cell["indices"] = [int(i) for i in indices]
        response = self._run(sensitivities=[cell], replay=True)
        matrices = response.get("sensitivities") or []
        if not matrices:
            raise TellegenError(
                "the engine returned no sensitivity matrix for that cell; "
                "check capabilities() for this formulation"
            )
        return matrices[0]

    def __repr__(self) -> str:
        edits = len(self._demand) + len(self._ratings)
        return (
            f"<tellegen.Case formulation={self._formulation!r} "
            f"edits={edits} solved={self._solution is not None}>"
        )
