"""Power flow and optimal power flow in the browser's engine, from Python.

`load` reads a case file, `Case` holds the solved operating point, and the
edit methods re-solve it. Results come back as plain dicts, so nothing here
imports numpy or scipy.

    >>> import tellegen
    >>> case = tellegen.load("case30.m")
    >>> sol = case.solve()
    >>> sol["objective"]  # doctest: +SKIP
    576.89
"""

from __future__ import annotations

import json
import os
import sys
from typing import Any, Callable, Dict, Iterable, Mapping, Optional, Sequence, Union

from . import _tellegen
from ._guard import guard, guard_class
from ._switching import solve_lacots_gap

TellegenError = _tellegen.TellegenError
TellegenInputError = _tellegen.TellegenInputError
TellegenSolveError = _tellegen.TellegenSolveError
PANIC_CODE = _tellegen.PANIC_CODE


class SolveStopped(TellegenSolveError):
    """A solve stopped before it converged: by its `time_limit`, its
    iteration limit, or its callback.

    `.reason` is `"time_limit"`, `"iteration_limit"` or `"requested"`;
    `.result` is the last point it reached (`iterations`, `max_violation`,
    and the `response` with its voltages, flows and dispatch, without
    prices), which is not a solution. `.code` is the engine's code.
    """

    def __init__(self, message: str, reason: str, result: Dict[str, Any]) -> None:
        super().__init__(message)
        self.reason = reason
        self.result = result
        self.code = "SOLVE.CANCELLED" if reason == "requested" else "SOLVE.NOT_CONVERGED"


class SolveInterrupted(KeyboardInterrupt):
    """Ctrl-C stopped a solve. A `KeyboardInterrupt`, so a loop over cases
    stops as it would anywhere else; `.result` is the last point the solve
    reached, as on `SolveStopped`, or `None` when it had none to report.
    """

    def __init__(self, result: Optional[Dict[str, Any]] = None) -> None:
        super().__init__("solve interrupted")
        self.result = result

__version__ = _tellegen.__version__

__all__ = [
    "DC_FORMULAS",
    "PANIC_CODE",
    "Case",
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

# Extension -> PowerIO format token. `.epc` is PSLF, whose token is not its
# extension; everything else is spelled the same as the suffix.
_EXTENSION_FORMATS = {
    ".m": "matpower",
    ".raw": "psse",
    ".aux": "aux",
    ".epc": "pslf",
    ".pwb": "pwb",
    ".json": "json",
}

_PathLike = Union[str, "os.PathLike[str]"]


def _format_for(path: str, explicit: Optional[str]) -> str:
    if explicit is not None:
        return explicit
    suffix = os.path.splitext(path)[1].lower()
    token = _EXTENSION_FORMATS.get(suffix)
    if token is None:
        raise TellegenInputError(
            f"cannot infer a PowerIO format from {suffix!r}; pass format=..."
        )
    return token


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


def _with_time_limit(request_json: str, time_limit: Optional[float]) -> str:
    if time_limit is None:
        return request_json
    request = json.loads(request_json) if request_json.strip() else {}
    solver = dict(request.get("solver") or {})
    solver["time_limit_s"] = float(time_limit)
    request["solver"] = solver
    return json.dumps(request)


@guard
def solve(
    module_json: str,
    request_json: str,
    *,
    callback: Optional[ProgressCallback] = None,
    time_limit: Optional[float] = None,
) -> Dict[str, Any]:
    """Solve a PowerIO IR module with a JSON request and return the response dict.

    An AC OPF reports each iteration to `callback` (see `ProgressCallback`)
    and stops after `time_limit` seconds (the
    request's `solver.time_limit_s`). A solve stopped by its limits or its
    callback raises `SolveStopped`; Ctrl-C raises `SolveInterrupted`. Both
    carry the last point on `.result`.
    """
    try:
        outcome_json, interrupted = _tellegen.solve_module_controlled(
            module_json, _with_time_limit(request_json, time_limit), callback
        )
    except SolveInterrupted:
        raise
    except KeyboardInterrupt as exc:
        # Ctrl-C ended a solve that left no point to report.
        raise SolveInterrupted(None) from exc
    outcome = json.loads(outcome_json)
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
    raise SolveStopped(
        f"AC OPF solve {words} after {outcome['iterations']} total iterations "
        f"(largest residual {outcome['max_violation']:.3e} per unit)",
        reason,
        outcome,
    )


@guard
def solve_ots(
    module_json: str, *, model: str = "lacots", topology_limit: int = 1000,
    restore: bool = True,
) -> Dict[str, Any]:
    """Search a PowerIO network, AC OPF or AC OTS module for a switching plan.

    Supply `powerio.serialize(module).text`. A typed instance retains its branch
    choices, costs, limits and islanding policy. The search visits status vectors
    in increasing number of changes. `topology_limit` bounds work and
    `exhausted` reports whether the search finished. A local AC failure is
    counted in `failed`. Inspect both fields before interpreting the incumbent.

    `best` contains the selected status vector and dispatch or is None. DCOTS
    and LACOTS attempt AC redispatch when requested. A successful restoration
    or direct ACOTS solution supplies a PowerIO AcOtsSolution in `ac_solution_ir`.
    """
    # The native ABI accepts a Rust usize, whose maximum is 2 * sys.maxsize + 1.
    if (isinstance(topology_limit, bool) or not isinstance(topology_limit, int)
            or not 0 < topology_limit <= 2 * sys.maxsize + 1):
        error = TellegenInputError("topology_limit must be a positive integer that fits in usize")
        error.code = "REQUEST.MALFORMED"
        raise error
    return json.loads(_tellegen.solve_ots_module(module_json, model, topology_limit, restore))


@guard
def load(
    source: _PathLike,
    *,
    format: Optional[str] = None,
    branch_susceptance_formula: Optional[str] = None,
) -> "Case":
    """Read a case file and solve it.

    `source` is a path. The format is inferred from the extension unless
    `format` names a PowerIO token explicitly. Parsing happens in Rust through
    the compiled PowerIO reader, so no `powerio` wheel is required.
    """
    path = os.fspath(source)
    token = _format_for(path, format)
    with open(path, "rb") as handle:
        raw = handle.read()
    return load_ir(
        _tellegen.parse_case(raw, token),
        branch_susceptance_formula=branch_susceptance_formula,
    )


@guard
def load_ir(
    module_json: str, *, branch_susceptance_formula: Optional[str] = None
) -> "Case":
    """Wrap a stored PowerIO `pio-ir` module that is already in hand.

    This is the boundary the engine speaks, so it is also how a module produced
    by the `powerio` wheel (`powerio.serialize(module).text`) enters tellegen.
    """
    if not isinstance(module_json, str):
        raise TellegenInputError("module_json must be a str of PowerIO IR")
    return Case(module_json, branch_susceptance_formula=branch_susceptance_formula)


@guard_class
class Case:
    """A network and its solved operating point.

    Demand and rating edits are absolute deltas from the base case, the way the
    browser's protocol treats them: `update(demand={2: 50})` twice is the same
    state as once, not 100 MW. `reset()` returns to the base case.
    """

    __slots__ = (
        "_module_json",
        "_formulation",
        "_demand",
        "_ratings",
        "_solution",
        "_branch_susceptance_formula",
    )

    def __init__(
        self,
        module_json: str,
        formulation: str = "dcopf",
        *,
        branch_susceptance_formula: Optional[str] = None,
    ) -> None:
        self._module_json = module_json
        self._formulation = self._checked_formulation(formulation)
        self._demand: Dict[str, float] = {}
        self._ratings: Dict[str, float] = {}
        self._solution: Optional[Dict[str, Any]] = None
        self.branch_susceptance_formula = branch_susceptance_formula

    @staticmethod
    def _checked_formulation(name: str) -> str:
        if name not in FORMULATIONS:
            raise TellegenInputError(
                f"formulation must be one of {list(FORMULATIONS)}, not {name!r}"
            )
        return name

    # -- state ---------------------------------------------------------------

    @property
    def formulation(self) -> str:
        """The formulation the next solve will use."""
        return self._formulation

    @formulation.setter
    def formulation(self, name: str) -> None:
        name = self._checked_formulation(name)
        if name != self._formulation:
            self._formulation = name
            self._solution = None

    @property
    def branch_susceptance_formula(self) -> Optional[str]:
        """DC convention; None inherits the instance or the legacy network default."""
        return self._branch_susceptance_formula

    @branch_susceptance_formula.setter
    def branch_susceptance_formula(self, name: Optional[str]) -> None:
        if name is not None and name not in DC_FORMULAS:
            raise TellegenInputError(f"unknown branch_susceptance_formula {name!r}")
        self._branch_susceptance_formula = name
        self._solution = None

    @property
    def module_json(self) -> str:
        """The stored PowerIO module, as the engine received it."""
        return self._module_json

    @property
    def edits(self) -> Dict[str, Dict[str, float]]:
        """The current absolute edit set, as MW deltas from the base case."""
        return {"demand": dict(self._demand), "ratings": dict(self._ratings)}

    # -- solving -------------------------------------------------------------

    def _request(
        self,
        sensitivities: Optional[Sequence[Mapping[str, Any]]],
        start: Optional[str],
        opf_start: Optional[Union[str, Mapping[str, Any]]] = None,
        soft_limits: Optional[Union[bool, Mapping[str, Any]]] = None,
        limits: Optional[Mapping[str, Any]] = None,
        objective: Optional[str] = None,
        solver: Optional[Mapping[str, Any]] = None,
    ) -> str:
        request: Dict[str, Any] = {"formulation": self._formulation}
        if limits is not None:
            request["limits"] = dict(limits)
        if objective is not None:
            request["objective"] = objective
        if solver is not None:
            request["solver"] = dict(solver)
        if start is not None:
            request["start"] = start
        if opf_start is not None:
            request["opf_start"] = (
                {"from": opf_start} if isinstance(opf_start, str) else dict(opf_start)
            )
        if soft_limits is not None and soft_limits is not False:
            request["soft_limits"] = {} if soft_limits is True else dict(soft_limits)
        if self._branch_susceptance_formula is not None:
            request["branch_susceptance_formula"] = self._branch_susceptance_formula
        edits: Dict[str, Any] = {}
        if self._demand:
            edits["deltas"] = self._demand
        if self._ratings:
            edits["rates"] = self._ratings
        if edits:
            request["edits"] = edits
        if sensitivities:
            request["sensitivities"] = list(sensitivities)
        return json.dumps(request)

    def solve(
        self,
        *,
        sensitivities: Optional[Sequence[Mapping[str, Any]]] = None,
        start: Optional[str] = None,
        callback: Optional[ProgressCallback] = None,
        time_limit: Optional[float] = None,
        opf_start: Optional[Union[str, Mapping[str, Any]]] = None,
        soft_limits: Optional[Union[bool, Mapping[str, Any]]] = None,
        limits: Optional[Mapping[str, Any]] = None,
        objective: Optional[str] = None,
        solver: Optional[Mapping[str, Any]] = None,
    ) -> Dict[str, Any]:
        """Solve at the current edit set and return the response.

        For AC power flow, `start="case"` starts Newton from the voltages
        stored in the module. Omitting `start` or passing `"flat"` uses a
        flat start. The choice applies to this call.

        The response carries only the blocks the formulation defines, so read
        `capabilities()` rather than assuming `lmp` is present: AC power flow has
        no prices, and DC power flow has neither prices nor dispatch.

        `callback` and `time_limit` apply to an AC OPF, as in `solve`, and so
        do two more:

        * `opf_start` is where it starts: `"case"` (the default), `"flat"`,
          `"power_flow"`, `"dc_opf"`, or a previous solution as
          `{"from": "solution", "vm": ..., "va": ..., "dispatch": ...}` taken
          from a response.
        * `soft_limits=True` (or `{"penalty": ..., "thermal": ...,
          "voltage": ..., "angle": ...}`) lets it violate limits at a cost;
          the response then lists each one in `limit_violations`.
        * `objective` is what it minimizes: `"cost"` (the default),
          `"losses"` (the network's active losses, in MW) or
          `"feasibility"` (any point within the limits). Neither of the last
          two returns prices.
        * `solver` holds the request's solver settings:
          `{"accuracy": "tight"}` balances every bus to 1e-8 per unit,
          `{"recovery": False}` takes a failed first solve as the answer,
          `{"threads": 1}` keeps each factorisation on the solving thread,
          `{"print_level": 5}` puts a
          solver log with every iteration in `solver_log`, and
          `{"pounce_options": {...}}` sets raw POUNCE options from the
          allowed list, echoed in `pounce_options`. A `time_limit` joins
          them, as do `max_iterations` and the tolerances.

        `limits` chooses the limits it enforces, as for a DC OPF:
        `{"thermal": "rated"}` (or `{"branches": [...]}`, or
        `{"branches": []}` for none) and `{"angle_difference": False}`.
        """
        solution = solve(
            self._module_json,
            self._request(
                sensitivities, start, opf_start, soft_limits, limits, objective, solver
            ),
            callback=callback,
            time_limit=time_limit,
        )
        if sensitivities is None:
            self._solution = solution
        return solution

    @property
    def solution(self) -> Dict[str, Any]:
        """The solved response at the current edit set, solving if needed."""
        if self._solution is None:
            self.solve()
        assert self._solution is not None
        return self._solution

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
        if demand is not None:
            self._demand = self._checked_deltas(demand)
        if ratings is not None:
            self._ratings = self._checked_deltas(ratings)
        self._solution = None
        return self.solve()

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
        self._demand = {}
        self._ratings = {}
        self._solution = None
        return self.solve()

    def sensitivity(
        self,
        operand: Mapping[str, Any],
        parameter: Union[str, Mapping[str, Any]],
        *,
        indices: Optional[Iterable[int]] = None,
        mode: str = "Auto",
    ) -> Dict[str, Any]:
        """One sensitivity cell against the current operating point.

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
        response = self.solve(sensitivities=[cell])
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
