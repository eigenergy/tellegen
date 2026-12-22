"""Type stub for the compiled extension.

Hand-written to match `crates/tellegen-py/src/lib.rs`. CI checks the installed
wheel against this file with `mypy.stubtest`.
"""

from typing import Any, Callable, Dict, List, Optional, Self, Tuple, final

__all__ = [
    "ENGINE_VERSION",
    "PANIC_CODE",
    "POWERIO_IR_VERSION",
    "IslandReferenceError",
    "TellegenError",
    "TellegenInputError",
    "TellegenSolveError",
    "_AcScreener",
    "_ContingencyList",
    "_DcScreener",
    "_PanicException",
    "_ParsedCase",
    "__version__",
    "_classify",
    "_contingency_power_flow",
    "_contingency_report",
    "_grid_extensions",
    "capabilities_json",
    "lacots_perspective_data",
    "parse_case",
    "plan_capacity",
    "resolve_format",
    "solve_module",
    "solve_module_controlled",
    "solve_module_to_solution",
    "solve_ots_module",
    "study_create",
    "study_export",
    "study_import",
    "study_inspect",
    "study_run",
]
"""Public names registered by the PyO3 module."""

__version__: str
"""The binding crate's version, from CARGO_PKG_VERSION."""

ENGINE_VERSION: str
"""The `tellegen` engine crate's version. Can differ from `__version__`."""

POWERIO_IR_VERSION: str
"""The PowerIO IR `version` this build writes, e.g. `0.12.3`."""

PANIC_CODE: str
_grid_extensions: List[str]
"""The `.code` value carried by a TellegenError raised from a Rust panic."""

_PanicException: type[BaseException]
"""PyO3 panic type registered by this extension."""

class TellegenError(ValueError):
    """Base engine error. Carries a `.code` naming the failure class."""

    code: str

class TellegenInputError(TellegenError):
    """A malformed request, an unknown element, or an out-of-range edit."""

class IslandReferenceError(TellegenInputError):
    """The AC power flow's `stated` reference policy refused the case.

    `.code` is `ISLAND.REFERENCE`. `.island_references` lists each refused
    island as `{"reason": ..., "island": [...], "buses": [...]}`, where
    `reason` is `"none"`, `"all_reference"` or `"out_of_service"`.
    """

    island_references: List[Dict[str, Any]]

class TellegenSolveError(TellegenError):
    """The solver ran without producing an answer."""

@final
class _ParsedCase:
    def __new__(cls, module_json: str) -> Self: ...
    @property
    def module_json(self) -> str: ...
    def solve(
        self,
        request_json: str = ...,
        callback: Optional[Callable[[Dict[str, Any]], Optional[bool]]] = ...,
    ) -> Tuple[Dict[str, Any], bool]: ...

def solve_module(module_json: str, request_json: str = ...) -> str:
    """Solve a stored PowerIO `pio-ir` module. Returns a SolveResponse as JSON."""

def solve_module_controlled(
    module_json: str,
    request_json: str = ...,
    callback: Optional[Callable[[Dict[str, Any]], Optional[bool]]] = ...,
) -> Tuple[str, bool]:
    """Solve under a progress callback and Ctrl-C. Returns the SolveOutcome
    JSON and whether Ctrl-C stopped the solve."""

def capabilities_json() -> str:
    """The formulation/operand/parameter support matrix of this build, as JSON."""

def parse_case(bytes: bytes, format: Optional[str] = ..., *, suffix: str = ...) -> str:
    """Parse case-file bytes into a stored PowerIO `pio-ir` module."""

def resolve_format(token: str) -> Optional[str]:
    """The canonical spelling of a PowerIO format token, or None."""

def solve_module_to_solution(module_json: str) -> str:
    """Solve a stored module's DC OPF instance. Returns the solution module as IR."""

def plan_capacity(module_json: str, spec_json: str) -> str:
    """Run the bounded capacity search. Returns {"plan", "solution_module"} as JSON."""

def study_create(path: str, request_json: str) -> str:
    """Create a durable Study at `path`. Returns its summary as JSON."""

def study_inspect(path: str) -> str:
    """The saved Study's summary, as JSON."""

def study_export(path: str) -> str:
    """The saved Study as a portable bundle, as JSON."""

def study_import(path: str, bundle_json: str) -> str:
    """Import a portable bundle into a new Study. Returns its summary as JSON."""

def study_run(
    path: str, request_json: str, timeout_seconds: Optional[float] = ...
) -> str:
    """Execute one Study operation and commit it.

    Returns {"result", "progress"} as JSON. `timeout_seconds` cancels at the
    next exact-trial checkpoint, letting the trial in flight finish.
    """

def _classify(message: str) -> str:
    """The `.code` an engine message without a coded error would carry. Diagnostics only."""

def solve_ots_module(
    module_json: str,
    model: str,
    topology_limit: int,
    restore: bool,
    callback: Optional[Callable[[Dict[str, Any]], Optional[bool]]] = ...,
    solver_json: str = ...,
) -> Tuple[str, bool]:
    """Search for a switching plan under a progress callback, solver settings
    and Ctrl-C. Returns the report JSON and whether Ctrl-C stopped it."""

def lacots_perspective_data(module_json: str) -> str: ...

@final
class _ContingencyList:
    def __new__(cls, text: str, dialect: str, sub: str) -> Self: ...
    def data(self) -> str: ...
    def __len__(self) -> int: ...

@final
class _DcScreener:
    def __new__(cls, text: str, edits: str, basis: str, setup: str) -> Self: ...
    def info(self) -> str: ...
    @property
    def contingencies(self) -> int: ...
    def set_dispatch(self, basis: str) -> None: ...
    def restrict_outages(self, filter: str) -> int: ...
    def screen(
        self,
        settings: str,
        files: str,
        schedule: str,
        list: Optional[_ContingencyList],
        progress: Optional[Callable[[int, int], Optional[bool]]],
    ) -> Tuple[str, bytes]: ...
    def operating_point(self, settings: str, files: str) -> str: ...
    def detail(
        self, target: str, brute_force: bool, settings: str, files: str
    ) -> str: ...
    def expand(self, list: _ContingencyList) -> _ContingencyList: ...

def _contingency_report(text: str) -> Tuple[str, bytes]: ...
def _contingency_power_flow(
    text: str, edits: str, basis: str, setup: str, rating: str
) -> Tuple[str,str]: ...

@final
class _AcScreener:
    def __new__(cls, text: str, edits: str, basis: str, setup: str) -> Self: ...
    def info(self) -> str: ...
    @property
    def contingencies(self) -> int: ...
    def base(self, rating: str) -> str: ...
    def restrict_outages(self, filter: str) -> int: ...
    def screen(
        self,
        settings: str,
        files: str,
        schedule: str,
        list: Optional[_ContingencyList],
        progress: Optional[Callable[[int, int], Optional[bool]]],
    ) -> Tuple[str, bytes]: ...
    def continuation(self, case: str, cpf: str, settings: str, files: str) -> str: ...
    def detail(
        self, target: str, brute_force: bool, settings: str, files: str
    ) -> str: ...
    def expand(self, list: _ContingencyList) -> _ContingencyList: ...
