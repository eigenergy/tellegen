"""Tests for the tellegen Python package.

These run against the INSTALLED wheel, not the source tree: `python/tellegen`
cannot satisfy `import tellegen` on its own because the compiled extension is
dropped into the package at build time. The CI gate installs the wheel and runs
pytest from a directory where the repo tree cannot shadow it.
"""

from __future__ import annotations

import copy
import json
import math
import os
import pickle
import signal
import subprocess
import sys
import time
from concurrent.futures import ThreadPoolExecutor
from importlib.metadata import requires
from pathlib import Path
from threading import Barrier, Event
from typing import get_type_hints

import pytest
import tellegen
from packaging.requirements import Requirement

# validation/evidence/studies/case3.m: a three-bus MATPOWER case already in the repo, small
# enough to reason about and congested once demand moves.
CASE3 = (
    Path(__file__).resolve().parents[2] / "validation" / "evidence" / "studies" / "case3.m"
)


@pytest.fixture(scope="module")
def case3_path() -> Path:
    if not CASE3.exists():  # pragma: no cover - a source checkout always has it
        pytest.skip(f"fixture missing: {CASE3}")
    return CASE3


@pytest.fixture
def case(case3_path: Path) -> tellegen.Case:
    return tellegen.load(case3_path)


# -- packaging ---------------------------------------------------------------


def test_the_base_import_pulls_in_no_numeric_stack():
    """`import tellegen` must stay dependency free; arrays are an extra."""
    subprocess.run(
        [sys.executable, "-I", "-c", "import sys, tellegen; "
         "assert all(name not in sys.modules for name in ('numpy', 'scipy', 'powerio'))"],
        check=True,
    )


def test_installed_mcp_extra_requires_the_qualified_reader():
    requirements = [Requirement(item) for item in requires("tellegen") or []]
    assert not any(
        item.marker is None or item.marker.evaluate({"extra": ""})
        for item in requirements
    )
    readers = [
        item for item in requirements
        if item.name == "powerio"
        and item.marker is not None
        and item.marker.evaluate({"extra": "mcp"})
    ]
    assert len(readers) == 1
    assert "0.12.7" in readers[0].specifier
    assert "0.12.6" not in readers[0].specifier
    assert "0.13.0" not in readers[0].specifier


def test_versions_separates_the_binding_from_the_engine(expected_ir_version):
    versions = tellegen.versions()
    assert set(versions) == {"tellegen", "engine", "powerio_ir"}
    # The two can drift: nothing bumps the binding automatically, so they are
    # reported separately rather than conflated into one number.
    assert versions["powerio_ir"] == f"pio-ir/{expected_ir_version}"


def test_wheel_exposes_acopf_capabilities():
    by_name = {entry["formulation"]: entry for entry in tellegen.capabilities()}
    assert by_name["acopf"]["available"]
    assert set(tellegen.formulations()) == {"dcpf", "dcopf", "acpf", "socwr", "acopf"}
    assert tellegen.FORMULATIONS == tellegen.formulations()


# -- loading -----------------------------------------------------------------


def test_load_infers_the_format_from_the_extension(case3_path: Path, expected_ir_version):
    case = tellegen.load(case3_path)
    module = json.loads(case.module_json)
    assert module["schema"] == "pio-ir"
    assert module["version"] == expected_ir_version
    assert module["value"]["type"] == "powerio.BalancedNetwork"


def test_powerio_module_solves_without_manual_serialization(case3_path: Path):
    powerio = pytest.importorskip("powerio")
    module = powerio.parse(case3_path)
    case = tellegen.Case(module)
    expected = tellegen.load(case3_path).solve()
    assert case.solve() == tellegen.solve(module) == expected
    case.update(demand={2: 5.0})
    assert tellegen.solve(module) == expected


def test_controlled_solve_accepts_powerio_networks(case3_path: Path):
    powerio = pytest.importorskip("powerio")
    network = powerio.parse(case3_path)
    request = '{"formulation":"acopf"}'
    with pytest.raises(tellegen.SolveStopped) as error:
        tellegen.solve(network, request, solver={"max_iterations": 1})
    assert error.value.reason == "iteration_limit"
    events = []
    result = tellegen.solve(
        network, request, callback=events.append, opf_start="dc_opf",
        soft_limits={"voltage": False, "angle": False}, time_limit=30,
    )
    assert any(event["event"] == "iteration" for event in events)
    assert result["objective"] > 0
    assert result["limit_violations"] == []


def test_open_a_saved_case_with_the_same_file_api(case, tmp_path: Path):
    path = tmp_path / "saved.pio.json"
    path.write_text(case.module_json)
    assert tellegen.load(path).solve() == case.solve()
    assert tellegen.load_ir(case.module_json).solve() == case.solve()


def test_open_a_typed_powerio_case(case3_path: Path, tmp_path: Path):
    powerio = pytest.importorskip("powerio")
    module = powerio.parse(case3_path).to_dc_opf_instance()
    path = tmp_path / "dispatch.pio.json"
    text = powerio.serialize(module).text
    path.write_bytes(text.encode())
    case = tellegen.load(path)
    assert case.module_json == text
    assert case.solve() == tellegen.solve(module)


@pytest.mark.parametrize("function", [
    tellegen.solve, tellegen.Case.__init__, tellegen.solve_ots, tellegen.solve_lacots_gap,
])
def test_module_argument_annotations_resolve(function):
    assert "module_json" in get_type_hints(function)


def test_powerio_infers_the_reader_without_the_local_name(case3_path: Path, tmp_path: Path):
    path = tmp_path / "site-identifier.M"
    path.write_bytes(case3_path.read_bytes())
    case = tellegen.load(path)
    assert "site-identifier" not in case.module_json
    assert case.solve() == tellegen.load(path, format="matpower").solve()
    assert case.solve() == tellegen.load(case3_path).solve()


def test_explicit_reader_does_not_receive_a_filename(case3_path: Path, tmp_path: Path):
    path = tmp_path / "local.site-identifier"
    path.write_bytes(case3_path.read_bytes())
    case = tellegen.load(path, format="matpower")
    assert "site-identifier" not in case.module_json
    assert case.solve() == tellegen.load(case3_path).solve()


def test_wrong_module_type_without_the_optional_reader(monkeypatch):
    monkeypatch.setitem(sys.modules, "powerio", None)
    with pytest.raises(TypeError, match="PowerIO"):
        tellegen.solve({})


def test_unknown_input_preserves_the_powerio_diagnostic(tmp_path: Path):
    stray = tmp_path / "case.unknown"
    stray.write_bytes(b"not a case")
    with pytest.raises(tellegen.TellegenInputError, match="cannot infer") as error:
        tellegen.load(stray)
    assert error.value.code == "FORMAT.UNKNOWN"


def test_load_ir_refuses_a_non_string():
    with pytest.raises(tellegen.TellegenInputError, match="must be a str"):
        tellegen.load_ir({"schema": "pio-ir"})  # type: ignore[arg-type]


def test_a_bad_format_token_is_an_input_error_with_a_code(case3_path: Path):
    with pytest.raises(tellegen.TellegenError) as caught:
        tellegen.load(case3_path, format="no-such-format")
    assert caught.value.code == "FORMAT.UNKNOWN"


# -- solving -----------------------------------------------------------------


def test_the_base_case_solves_as_dc_opf(case: tellegen.Case):
    solution = case.solve()
    assert solution["formulation"] == "dcopf"
    assert solution["status"] == "optimal"
    assert solution["objective"] == pytest.approx(626.9487, abs=1e-3)
    # Uncongested, so one price clears the whole network.
    prices = [bus["value"] for bus in solution["lmp"]]
    assert prices == pytest.approx([prices[0]] * len(prices))


def test_a_demand_edit_congests_the_network_and_splits_prices(case: tellegen.Case):
    before = [bus["value"] for bus in case.solve()["lmp"]]
    after = [bus["value"] for bus in case.update(demand={2: 30.0})["lmp"]]
    assert len(set(round(p, 6) for p in after)) > 1, "expected prices to separate"
    assert max(after) > max(before)


def test_edits_are_absolute_not_cumulative(case: tellegen.Case):
    """Applying the same edit twice is the same state, as in the browser."""
    once = case.update(demand={2: 30.0})["objective"]
    twice = case.update(demand={2: 30.0})["objective"]
    assert once == pytest.approx(twice)
    assert case.edits["demand"] == {"2": 30.0}


def test_a_zero_delta_removes_the_edit(case: tellegen.Case):
    case.update(demand={2: 30.0})
    assert case.edits["demand"] == {"2": 30.0}
    case.update(demand={2: 0.0})
    assert case.edits["demand"] == {}


def test_reset_returns_to_the_base_case(case: tellegen.Case):
    base = case.solve()["objective"]
    case.update(demand={2: 30.0})
    assert case.reset()["objective"] == pytest.approx(base)
    assert case.edits == {"demand": {}, "ratings": {}}


def test_update_needs_something_to_do(case: tellegen.Case):
    with pytest.raises(tellegen.TellegenInputError, match="demand"):
        case.update()


def test_a_non_finite_delta_is_refused(case: tellegen.Case):
    with pytest.raises(tellegen.TellegenInputError, match="finite"):
        case.update(demand={2: float("nan")})


def test_an_unknown_bus_is_an_edit_error_with_a_code(case: tellegen.Case):
    with pytest.raises(tellegen.TellegenError) as caught:
        case.update(demand={99999: 10.0})
    assert isinstance(caught.value, tellegen.TellegenInputError)
    assert caught.value.code == "EDIT.UNKNOWN_ELEMENT"


def test_demand_cannot_go_negative(case: tellegen.Case):
    """An engine invariant, enforced by the engine and surfaced with a code."""
    with pytest.raises(tellegen.TellegenError) as caught:
        case.update(demand={2: -1e9})
    assert caught.value.code == "EDIT.OUT_OF_RANGE"


# -- formulations ------------------------------------------------------------


def test_switching_formulation_reuses_the_network(case: tellegen.Case):
    dcopf = case.solve()["objective"]
    case.formulation = "socwr"
    socwr = case.solve()
    assert socwr["formulation"] == "socwr"
    assert socwr["status"] == "optimal"
    # A relaxation of a different problem: close to, but not equal to, DC OPF.
    assert socwr["objective"] != pytest.approx(dcopf, abs=1e-6)


def test_ac_power_flow_returns_voltages_and_no_prices(case: tellegen.Case):
    case.formulation = "acpf"
    solution = case.solve()
    assert solution["status"] == "feasible"
    assert "vm" in solution and solution["vm"]
    assert solution.get("lmp") is None, "AC power flow has no prices"


def test_acpf_start_applies_to_one_solve(case: tellegen.Case):
    case.formulation = "acpf"
    warm = case.solve(start="case")
    assert warm["initialization"]["requested"] == "case"
    assert case.solution is warm
    assert case.solve()["initialization"]["requested"] == "flat"
    assert case.solve(start="flat")["initialization"]["requested"] == "flat"

    with pytest.raises(tellegen.TellegenInputError, match="unknown variant") as error:
        case.solve(start="warm")
    assert error.value.code == "REQUEST.MALFORMED"


def test_public_solve_accepts_a_json_request(case: tellegen.Case):
    response = tellegen.solve(case.module_json, '{"formulation":"acpf","start":"case"}')
    assert response["status"] == "feasible"
    assert response["initialization"]["requested"] == "case"


def test_acpf_q_limits_and_total_work(case3_path: Path, tmp_path: Path):
    # Bus 3 needs about 16 MVAr to hold 1 pu. Give it a 1 MVAr ceiling.
    path = tmp_path / "case3test.m"
    path.write_text(case3_path.read_text().replace("3 60 0 300 -300", "3 60 0 1 -300"))
    case = tellegen.load(path)
    case.formulation = "acpf"
    limited = case.solve()
    options = tellegen.AcPfOptions(
        enforce_q_limits=True, max_q_rounds=1, restarts=0, fallback_to_flat=False
    )
    with pytest.raises(tellegen.TellegenSolveError, match="reactive limits") as error:
        case.solve(ac_options=options)
    assert error.value.code == "SOLVE.NOT_CONVERGED"
    held = case.solve(ac_options=options, enforce_q_limits=False)
    assert options["enforce_q_limits"] is True
    assert held["vm"][2]["value"] == 1.0
    assert limited["vm"][2]["value"] < 1.0
    assert limited["iterations"]["count"] > held["iterations"]["count"] > 0
    assert case.solve(q_limit_tolerance=0.2, max_q_rounds=1) == held
    assert case.solve() == limited
    request = json.dumps({"formulation": "acpf", "ac_options": {"enforce_q_limits": False}})
    assert tellegen.solve(case.module_json, request) == held


def test_acpf_sensitivity_replays_the_cached_solve(case3_path: Path, tmp_path: Path):
    path = tmp_path / "case3test.m"
    path.write_text(case3_path.read_text().replace("3 60 0 300 -300", "3 60 0 1 -300"))
    case = tellegen.load(path)
    case.formulation = "acpf"
    voltage, reactive = {"Voltage": "Magnitude"}, {"Demand": "Reactive"}
    cell = {"operand": voltage, "parameter": reactive}
    options = tellegen.AcPfOptions(enforce_q_limits=True, tolerance=1e-11)
    held = case.solve(start="case", ac_options=options, enforce_q_limits=False)
    direct = case.solve(
        start="case", ac_options=options, enforce_q_limits=False, sensitivities=[cell]
    )
    options["max_iterations"] = 1
    matrix = case.sensitivity(voltage, reactive)
    assert matrix == direct["sensitivities"][0]
    assert len(matrix["rows"]) == 1
    assert case.solution is held
    restored = pickle.loads(pickle.dumps(case))
    assert restored.solution == held
    assert restored.sensitivity(voltage, reactive) == matrix

    assert case.solve()["initialization"]["requested"] == "flat"
    assert len(case.sensitivity(voltage, reactive)["rows"]) == 2
    case.solve(enforce_q_limits=False)
    case.reset()
    assert len(case.sensitivity(voltage, reactive)["rows"]) == 2
    case.solve(enforce_q_limits=False)
    case.formulation = "dcopf"
    assert case.sensitivity({"Price": "Active"}, {"Demand": "Active"})["rows"]


def test_acpf_newton_settings_apply_to_one_solve(case: tellegen.Case):
    case.formulation = "acpf"
    exact = case.solve(tolerance=1e-11)
    assert exact["iterations"]["residual"] < 1e-11
    with pytest.raises(tellegen.TellegenSolveError, match="1 total Newton step"):
        case.solve(start="case", max_iterations=1, fallback_to_flat=False, restarts=0)
    assert case.solve(tolerance=1.0, max_iterations=1)["iterations"]["count"] == 0
    assert case.solve()["iterations"]["count"] > 1


# Two islands, each stating one reference that hosts a generator: bus 1 at
# 0 degrees and bus 6 at 10 degrees. Bus 3 holds its voltage with another.
TWO_ISLANDS = """function mpc = two_islands
mpc.version = '2';
mpc.baseMVA = 100;
mpc.bus = [
 1 3 0  0  0 0 1 1.02 0  230 1 1.1 0.9;
 2 1 60 10 0 0 1 1    0  230 1 1.1 0.9;
 3 2 20 5  0 0 1 1    0  230 1 1.1 0.9;
 4 1 0  0  0 0 1 1    0  230 1 1.1 0.9;
 5 1 40 10 0 0 1 1    0  230 1 1.1 0.9;
 6 3 0  0  0 0 1 1.01 10 230 1 1.1 0.9;
];
mpc.gen = [
 1 0  0 300 -300 1.02 100 GEN1 250 0 0 0 0 0 0 0 0 0 0 0 0;
 3 20 0 300 -300 1    100 1    250 0 0 0 0 0 0 0 0 0 0 0 0;
 6 0  0 300 -300 1.01 100 1    250 0 0 0 0 0 0 0 0 0 0 0 0;
];
mpc.branch = [
 1 2 0.01 0.1 0 250 250 250 0 0 1 -360 360;
 1 3 0.01 0.1 0 250 250 250 0 0 1 -360 360;
 2 3 0.01 0.1 0 250 250 250 0 0 1 -360 360;
 4 5 0.01 0.1 0 250 250 250 0 0 1 -360 360;
 4 6 0.01 0.1 0 250 250 250 0 0 1 -360 360;
 5 6 0.01 0.1 0 250 250 250 0 0 1 -360 360;
];
"""


def _islands(tmp_path: Path, bus1_generator_status: int) -> tellegen.Case:
    path = tmp_path / "two_islands.m"
    path.write_text(TWO_ISLANDS.replace("GEN1", str(bus1_generator_status)))
    case = tellegen.load(path)
    case.formulation = "acpf"
    return case


def test_acpf_stated_reference_policy_solves_each_island_on_its_own(tmp_path: Path):
    case = _islands(tmp_path, 1)
    for policy in ("designate", "stated"):
        solution = case.solve(reference_policy=policy)
        assert solution["reference_policy"] == policy
        assert "diagnostics" not in solution
        angles = {row["bus"]: math.degrees(row["value"]) for row in solution["va"]}
        assert angles[1] == pytest.approx(0.0, abs=1e-9)
        assert angles[6] == pytest.approx(10.0, abs=1e-9)
    assert case.solve()["reference_policy"] == "designate"
    request = json.dumps(
        {"formulation": "acpf", "ac_options": {"reference_policy": "stated"}}
    )
    assert tellegen.solve(case.module_json, request)["reference_policy"] == "stated"


def test_acpf_stated_reference_policy_refuses_an_out_of_service_reference(
    tmp_path: Path,
):
    # Bus 1, the first island's only reference, has its generator out of service.
    case = _islands(tmp_path, 0)
    designated = case.solve()
    assert [(d["code"], d["buses"]) for d in designated["diagnostics"]] == [
        ("island_reference_designated", [3])
    ]
    with pytest.raises(tellegen.IslandReferenceError, match="out of service") as error:
        case.solve(reference_policy="stated")
    assert isinstance(error.value, tellegen.TellegenInputError)
    assert error.value.code == "ISLAND.REFERENCE"
    assert error.value.island_references == [
        {"reason": "out_of_service", "island": [1, 2, 3], "buses": [1]}
    ]
    with pytest.raises(tellegen.TellegenInputError, match="unknown variant"):
        case.solve(reference_policy="strict")  # type: ignore[arg-type]


def test_acpf_stated_reference_policy_holds_several_references_in_an_island(
    tmp_path: Path,
):
    # Bus 3 becomes a second reference of the first island, stated at 5 degrees.
    path = tmp_path / "two_references.m"
    path.write_text(
        TWO_ISLANDS.replace("GEN1", "1").replace(
            " 3 2 20 5  0 0 1 1    0  230", " 3 3 20 5  0 0 1 1    5  230"
        )
    )
    case = tellegen.load(path)
    case.formulation = "acpf"
    designated = case.solve()
    assert [(d["code"], d["buses"]) for d in designated["diagnostics"]] == [
        ("island_extra_reference", [3])
    ]
    stated = case.solve(reference_policy="stated")
    assert "diagnostics" not in stated
    angles = {row["bus"]: math.degrees(row["value"]) for row in stated["va"]}
    assert angles[1] == pytest.approx(0.0, abs=1e-9)
    assert angles[3] == pytest.approx(5.0, abs=1e-9)
    assert angles[6] == pytest.approx(10.0, abs=1e-9)


def _out(case: str, *branches: str) -> str:
    for branch in branches:
        row = f" {branch} 0.01 0.1 0 250 250 250 0 0 1 -360 360;"
        assert row in case, row
        case = case.replace(row, row.replace(" 0 0 1 -360", " 0 0 0 -360"))
    return case


def test_acpf_stated_reference_policy_refuses_an_island_made_only_of_references(
    tmp_path: Path,
):
    # Bus 6 loses both its lines: a one-bus island whose only bus is a
    # reference hosting a generator. Buses 4 and 5 are left unsupplied.
    one_bus = tmp_path / "one_bus.m"
    one_bus.write_text(_out(TWO_ISLANDS.replace("GEN1", "1"), "4 6", "5 6"))
    # Bus 3 becomes a second reference and bus 2 is cut off: buses 1 and 3
    # form a two-bus island of two references.
    two_bus = tmp_path / "two_bus.m"
    two_bus.write_text(
        _out(
            TWO_ISLANDS.replace("GEN1", "1").replace(
                " 3 2 20 5  0 0 1 1    0  230", " 3 3 20 5  0 0 1 1    5  230"
            ),
            "1 2",
            "2 3",
        )
    )
    for path, island in ((one_bus, [6]), (two_bus, [1, 3])):
        case = tellegen.load(path)
        case.formulation = "acpf"
        case.solve()
        with pytest.raises(tellegen.IslandReferenceError, match="as a reference") as error:
            case.solve(reference_policy="stated")
        assert error.value.island_references == [
            {"reason": "all_reference", "island": island, "buses": island}
        ]


@pytest.mark.parametrize("options", [
    {"unknown": 1}, {"tolerance": 0.0}, {"q_limit_tolerance": -1e-6},
    {"max_iterations": 0}, {"restarts": -1}, {"max_q_rounds": 0},
    {"fallback_to_flat": 1}, {"enforce_q_limits": "no"}, [],
])
def test_acpf_rejects_invalid_options(case: tellegen.Case, options):
    case.formulation = "acpf"
    with pytest.raises(tellegen.TellegenInputError):
        case.solve(ac_options=options)


@pytest.mark.parametrize("formulation", ["dcopf", "dcpf", "socwr", "acopf"])
def test_other_formulations_refuse_acpf_options(case: tellegen.Case, formulation):
    case.formulation = formulation
    with pytest.raises(tellegen.TellegenInputError, match="ac_options") as error:
        case.solve(enforce_q_limits=False)
    assert error.value.code == "REQUEST.UNSUPPORTED"


def test_public_solve_converts_native_panics(case: tellegen.Case, monkeypatch):
    from tellegen import _tellegen

    def panic(module, request, callback=None):
        raise _tellegen._PanicException("test panic")

    monkeypatch.setattr(_tellegen, "solve_module_controlled", panic)
    with pytest.raises(tellegen.TellegenError) as error:
        tellegen.solve(case.module_json, "{}")
    assert error.value.code == tellegen.PANIC_CODE


# -- progress and stopping -----------------------------------------------------


def test_an_ac_opf_reports_progress_to_its_callback(case: tellegen.Case):
    case.formulation = "acopf"
    events = []
    solution = case.solve(callback=events.append)
    assert solution["objective"] > 0
    assert events[0] == {"event": "phase", "label": "base solve"}
    iterations = [e["iteration"] for e in events if e["event"] == "iteration"]
    assert iterations and iterations == sorted(iterations)
    assert {"primal_infeasibility", "barrier", "elapsed_s"} <= set(events[-1])


@pytest.mark.parametrize("how", ["false", "stop_iteration"])
def test_a_callback_stops_a_solve_and_keeps_its_last_point(case: tellegen.Case, how):
    case.formulation = "acopf"

    def callback(event):
        if event["event"] == "iteration" and event["iteration"] >= 2:
            if how == "false":
                return False
            raise StopIteration
        return None

    with pytest.raises(tellegen.SolveStopped) as caught:
        case.solve(callback=callback)
    stopped = caught.value
    assert isinstance(stopped, tellegen.TellegenSolveError)
    assert stopped.reason == "requested"
    assert stopped.code == "SOLVE.CANCELLED"
    assert stopped.result["iterations"] >= 2
    point = stopped.result["response"]
    assert point["status"] == "stopped"
    assert len(point["vm"]) == 3 and point["flows"] and point["dispatch"]
    assert {"lmp", "kkt", "sensitivities"}.isdisjoint(point)


def test_a_callbacks_own_error_is_raised_again(case: tellegen.Case):
    case.formulation = "acopf"

    def callback(event):
        raise RuntimeError("from the callback")

    with pytest.raises(RuntimeError, match="from the callback"):
        case.solve(callback=callback)


@pytest.mark.parametrize("exception", [RuntimeError, StopIteration, KeyboardInterrupt])
def test_event_conversion_preserves_python_exceptions(case, monkeypatch, exception):
    case.formulation = "acopf"
    decode = json.loads
    error = exception("decoding an iteration")

    def fail_on_iteration(text):
        value = decode(text)
        if value.get("event") == "iteration":
            raise error
        return value

    events = []
    with monkeypatch.context() as patch:
        patch.setattr(json, "loads", fail_on_iteration)
        with pytest.raises(exception) as caught:
            case.solve(callback=events.append)
    assert [event["event"] for event in events] == ["phase"]
    if exception is KeyboardInterrupt:
        assert isinstance(caught.value, tellegen.SolveInterrupted)
        assert caught.value.result["reason"] == "requested"
    else:
        assert caught.value is error


def test_limits_raise_with_their_reason(case: tellegen.Case):
    request = json.dumps({"formulation": "acopf", "solver": {"max_iterations": 3}})
    with pytest.raises(tellegen.SolveStopped) as caught:
        tellegen.solve(case.module_json, request)
    assert caught.value.reason == "iteration_limit"
    assert caught.value.code == "SOLVE.NOT_CONVERGED"
    assert caught.value.result["iterations"] == 3
    assert caught.value.result["feasible"] is False

    def slow(event):
        if event["event"] == "iteration":
            time.sleep(0.3)

    with pytest.raises(tellegen.SolveStopped) as caught:
        case.formulation = "acopf"
        case.solve(callback=slow, time_limit=0.2)
    assert caught.value.reason == "time_limit"


def test_deadline_before_first_point_has_no_residual_or_cached_result(case):
    case.formulation = "acopf"
    previous = case.solve(soft_limits=True)
    with pytest.raises(tellegen.SolveStopped, match="no point available") as caught:
        case.solve(time_limit=1e-15)
    assert caught.value.result == {
        "reason": "time_limit", "iterations": 0, "max_violation": None,
        "feasible": None, "response": None,
    }
    assert case.solution is not previous
    assert "limit_violations" not in case.solution


def test_a_callback_can_change_the_case_without_caching_a_stale_result(case):
    case.formulation = "acopf"

    def change_case(event):
        if event["event"] == "phase":
            case.formulation = "dcopf"
            case.update(demand={2: 5.0})

    assert case.solve(callback=change_case)["formulation"] == "acopf"
    assert case.solution["formulation"] == "dcopf"
    assert case.edits["demand"] == {"2": 5.0}


def test_ctrl_c_raises_a_keyboard_interrupt_with_the_last_point(case: tellegen.Case):
    case.formulation = "acopf"

    def interrupt(event):
        if event["event"] == "iteration" and event["iteration"] >= 2:
            os.kill(os.getpid(), signal.SIGINT)

    with pytest.raises(tellegen.SolveInterrupted) as caught:
        case.solve(callback=interrupt)
    assert isinstance(caught.value, KeyboardInterrupt)
    assert caught.value.result["reason"] == "requested"


def test_an_ac_opf_starts_where_asked_and_softens_limits(case: tellegen.Case):
    case.formulation = "acopf"
    base = case.solve()
    for start in ["flat", "power_flow", "dc_opf"]:
        assert case.solve(opf_start=start)["objective"] == pytest.approx(base["objective"])
    previous = {"from": "solution", "vm": base["vm"], "va": base["va"], "dispatch": base["dispatch"]}
    assert case.solve(opf_start=previous)["objective"] == pytest.approx(base["objective"])
    soft = case.solve(soft_limits=True)
    assert soft["limit_violations"] == []
    assert soft["objective"] == pytest.approx(base["objective"], rel=1e-5)


def test_an_ac_opf_takes_its_limits_objective_and_solver_settings(case: tellegen.Case):
    case.formulation = "acopf"
    base = case.solve()
    losses = case.solve(objective="losses")
    assert losses["objective_kind"] == "losses"
    assert "lmp" not in losses
    assert 0 < losses["objective"] < sum(d["pg"] for d in base["dispatch"]) - 90
    free = case.solve(limits={"thermal": {"branches": []}, "angle_difference": False})
    assert free["objective"] <= base["objective"] + 1e-6
    logged = case.solve(
        solver={
            "accuracy": "tight",
            "recovery": False,
            "threads": 1,
            "print_level": 5,
            "pounce_options": {"bound_push": 0.001},
        }
    )
    assert logged["objective"] == pytest.approx(base["objective"], rel=1e-6)
    assert "inf_pr" in logged["solver_log"]
    assert logged["pounce_options"] == {"bound_push": "1e-3"}
    default = case.solve()
    assert "solver_log" not in default
    assert "pounce_options" not in default
    with pytest.raises(tellegen.TellegenInputError, match="not an option a request may set"):
        case.solve(solver={"pounce_options": {"linear_solver": "ma57"}})
    case.formulation = "dcopf"
    with pytest.raises(tellegen.TellegenInputError, match="apply only to acopf"):
        case.solve(objective="losses")


def test_a_callback_stops_only_on_false(case: tellegen.Case):
    case.formulation = "acopf"
    assert case.solve(callback=lambda event: 0)["objective"] > 0
    assert case.solve(soft_limits={})["limit_violations"] == []


@pytest.mark.parametrize("buses", [[999], [1, 1]])
def test_unknown_or_duplicate_solution_seed_is_an_input_error(case, buses):
    case.formulation = "acopf"
    start = {"from": "solution", "vm": [{"bus": bus, "value": 1.0} for bus in buses]}
    with pytest.raises(tellegen.TellegenInputError, match="opf_start") as caught:
        case.solve(opf_start=start)
    assert caught.value.code == "REQUEST.MALFORMED"


@pytest.mark.parametrize("overrides", [{"solver": {}}, {"soft_limits": False}])
def test_controls_do_not_hide_malformed_requests(case, overrides):
    for request in (
        '{"formulation":"acpf","formulation":"acopf"}',
        '{"formulation":"acopf","solver":{"max_iterations":-1,"max_iterations":10}}',
    ):
        with pytest.raises(tellegen.TellegenInputError, match="duplicate") as exc:
            tellegen.solve(case.module_json, request, **overrides)
        assert exc.value.code == "REQUEST.MALFORMED"


@pytest.mark.parametrize("option", ["solver", "limits", "soft_limits", "opf_start"])
@pytest.mark.parametrize("value", [[], [("wrong", 1)]])
def test_ac_opf_rejects_sequences_in_place_of_control_mappings(case, option, value):
    case.formulation = "acopf"
    with pytest.raises(tellegen.TellegenInputError, match=option) as exc:
        case.solve(**{option: value})
    assert exc.value.code == "REQUEST.MALFORMED"


def test_invalid_python_control_values_use_the_input_error_contract(case):
    for kwargs in (
        {"solver": {"tolerance": object()}},
        {"sensitivities": [{"operand": object()}]},
        {"time_limit": float("nan")},
    ):
        with pytest.raises(tellegen.TellegenInputError) as exc:
            case.solve(**kwargs)
        assert exc.value.code == "REQUEST.MALFORMED"


def test_public_solve_overrides_json_controls_and_preserves_other_settings(case):
    request = json.dumps({
        "formulation": "acopf", "opf_start": {"from": "unknown"},
        "solver": {"max_iterations": 2, "time_limit_s": 1e-15},
    })
    with pytest.raises(tellegen.SolveStopped) as caught:
        tellegen.solve(
            case.module_json, request, time_limit=60, opf_start="flat",
            solver={"tolerance": 1e-8},
        )
    assert caught.value.reason == "iteration_limit"
    assert caught.value.result["iterations"] == 2
    soft = tellegen.solve(
        case.module_json, '{"formulation":"acopf"}',
        opf_start={"from": "dc_opf"}, soft_limits={"angle": False},
    )
    assert soft["limit_violations"] == []
    hard = tellegen.solve(
        case.module_json, '{"formulation":"acopf","soft_limits":{}}', soft_limits=False,
    )
    assert "limit_violations" not in hard
    case.formulation = "acopf"
    with pytest.raises(tellegen.SolveStopped) as caught:
        case.solve(solver={"max_iterations": 1})
    assert caught.value.result["iterations"] == 1


@pytest.mark.parametrize("request_json", ["{", "[]", '{"solver":0}'])
def test_control_overrides_preserve_malformed_request_errors(case, request_json):
    with pytest.raises(tellegen.TellegenInputError) as caught:
        tellegen.solve(case.module_json, request_json, time_limit=5)
    assert caught.value.code == "REQUEST.MALFORMED"


def test_solver_settings_reach_only_acopf(case: tellegen.Case):
    with pytest.raises(tellegen.TellegenInputError, match="apply only to acopf"):
        tellegen.solve(case.module_json, json.dumps({"solver": {"max_iterations": 5}}))


def test_an_unavailable_formulation_is_refused_before_solving(case: tellegen.Case):
    with pytest.raises(tellegen.TellegenInputError, match="formulation must be"):
        case.formulation = "unrecognized"


def test_rating_edits_are_rejected_by_dc_power_flow(case: tellegen.Case):
    case.formulation = "dcpf"
    with pytest.raises(tellegen.TellegenInputError) as caught:
        case.update(ratings={1: -5.0})
    assert caught.value.code == "EDIT.OUT_OF_RANGE"


# -- sensitivities -----------------------------------------------------------


def test_the_price_demand_column_comes_back_with_units_and_metadata(
    case: tellegen.Case,
):
    matrix = case.sensitivity({"Price": "Active"}, {"Demand": "Active"})
    assert matrix["units"] == "(objective_unit/MW)/MW"
    assert len(matrix["values"]) == len(matrix["rows"])
    assert len(matrix["values"][0]) == len(matrix["cols"])
    # Column metadata is how a caller maps a dense index back to an identity.
    assert "element" in matrix["cols"][0]
    assert "index" in matrix["cols"][0]


def test_a_sensitivity_request_does_not_disturb_the_committed_solution(
    case: tellegen.Case,
):
    before = case.solution["objective"]
    case.sensitivity({"Price": "Active"}, {"Demand": "Active"})
    assert case.solution["objective"] == pytest.approx(before)


def test_ac_power_flow_has_no_price_sensitivity(case: tellegen.Case):
    case.formulation = "acpf"
    with pytest.raises(tellegen.TellegenInputError) as caught:
        case.sensitivity({"Price": "Active"}, {"Demand": "Active"})
    assert caught.value.code == "SENS.UNSUPPORTED"


def test_repr_says_what_the_case_is_holding(case: tellegen.Case):
    assert "dcopf" in repr(case)
    case.update(demand={2: 10.0})
    assert "edits=1" in repr(case)


# -- error classification ----------------------------------------------------
#
# Python retains its published codes and exception classes while the engine
# gains broader typed categories. Check the compatibility table and exercise real
# failures below so categories cannot silently replace existing codes. Tested through the loaded extension because a
# cdylib-only pyo3 crate has no portable cargo-test harness (see `_classify`'s
# docstring).

CLASSIFICATIONS = [
    ("DC OPF solve infeasible", "SOLVE.INFEASIBLE"),
    ("DC OPF solve unbounded", "SOLVE.UNBOUNDED"),
    ("DC OPF solve did not converge", "SOLVE.NOT_CONVERGED"),
    ("DC OPF solve cancelled", "SOLVE.CANCELLED"),
    ("bad request JSON: trailing comma", "REQUEST.MALFORMED"),
    ("unknown demand delta bus 42", "EDIT.UNKNOWN_ELEMENT"),
    ("unknown rating delta branch 7", "EDIT.UNKNOWN_ELEMENT"),
    ("edit would make demand negative", "EDIT.OUT_OF_RANGE"),
    ("edit would make the line limit non-positive", "EDIT.OUT_OF_RANGE"),
    ("branch rating edits are not supported by dcpf", "EDIT.OUT_OF_RANGE"),
    ("acpf does not support d(Price)/d(Demand)", "SENS.UNSUPPORTED"),
    (
        "acopf (full nonlinear AC OPF) is not available in this build",
        "FORMULATION.UNAVAILABLE",
    ),
    ("socwr requires the `conic` feature", "FORMULATION.UNAVAILABLE"),
    (
        "PowerIO module holds powerio.TimeSeries, which this solve entry does not support",
        "MODULE.UNSUPPORTED",
    ),
]


def test_solve_errors_take_their_class_and_code_from_the_engine(case: tellegen.Case):
    """One request per engine code a solve of this case can raise."""
    from tellegen import _tellegen

    module = case.module_json
    expectations = [
        ("{not json", tellegen.TellegenInputError, "REQUEST.MALFORMED"),
        (
            '{"edits":{"deltas":{"99999":10.0}}}',
            tellegen.TellegenInputError,
            "EDIT.UNKNOWN_ELEMENT",
        ),
        (
            '{"edits":{"deltas":{"2":-1e9}}}',
            tellegen.TellegenInputError,
            "EDIT.OUT_OF_RANGE",
        ),
        (
            '{"formulation":"dcpf","sensitivities":[{"operand":{"Price":"Active"},'
            '"parameter":{"Demand":"Active"}}]}',
            tellegen.TellegenInputError,
            "REQUEST.UNSUPPORTED",
        ),
    ]
    for request, kind, code in expectations:
        with pytest.raises(kind) as caught:
            _tellegen.solve_module(module, request)
        assert caught.value.code == code, request
    with pytest.raises(tellegen.TellegenError) as caught:
        _tellegen.solve_module("not a module", "")
    assert type(caught.value) is tellegen.TellegenError
    assert caught.value.code == "ENGINE.FAILED"


def test_an_opf_solution_says_what_its_objective_is(case: tellegen.Case):
    assert case.solve()["objective_kind"] == "cost"
    case.formulation = "acpf"
    assert "objective_kind" not in case.solve()


@pytest.mark.parametrize(("message", "code"), CLASSIFICATIONS)
def test_every_documented_engine_message_classifies(message: str, code: str):
    from tellegen import _tellegen

    assert _tellegen._classify(message) == code


def test_an_unrecognized_message_is_a_generic_engine_failure():
    from tellegen import _tellegen

    assert _tellegen._classify("something new went wrong") == "ENGINE.FAILED"


@pytest.mark.parametrize("seconds", [-1.0, float("nan"), float("inf"), 1e300])
def test_a_bad_study_timeout_is_refused_before_any_work(tmp_path, seconds):
    """`Duration::from_secs_f64` panics on these; the binding must refuse them
    as input errors instead, and before it touches the store."""
    from tellegen import TellegenInputError, _tellegen

    missing = str(tmp_path / "absent.study.json")
    with pytest.raises(TellegenInputError) as caught:
        _tellegen.study_run(
            missing,
            '{"expected_revision": 0, "operation": {"kind": "inspect", "state": "s"}}',
            seconds,
        )
    assert caught.value.code == "REQUEST.MALFORMED"
    assert "timeout_seconds" in str(caught.value)


@pytest.mark.parametrize("formula", tellegen.DC_FORMULAS)
def test_explicit_dc_formula_survives_edits_and_reset(formula):
    source = (
        Path(__file__).resolve().parents[2]
        / "crates/tellegen/tests/data/dc_variants/case3_variants.m"
    )
    case = tellegen.load(source, branch_susceptance_formula=formula)
    assert case.solve()["branch_susceptance_formula"] == formula
    assert case.update(demand={2: 0.01})["branch_susceptance_formula"] == formula
    assert case.reset()["branch_susceptance_formula"] == formula
    case.formulation = "acpf"
    with pytest.raises(tellegen.TellegenError, match="only supported"):
        case.solve()


def test_dc_formula_change_invalidates_cached_result(case):
    case.solve()
    case.branch_susceptance_formula = "tap_adjusted_reactance"
    assert case.solution["branch_susceptance_formula"] == "tap_adjusted_reactance"
    with pytest.raises(tellegen.TellegenInputError, match="unknown"):
        case.branch_susceptance_formula = "not_a_formula"


def test_lacots_gap_converts_native_panic(monkeypatch):
    from tellegen import _tellegen

    def panic(module_json):
        raise _tellegen._PanicException("test panic")

    monkeypatch.setattr(_tellegen, "lacots_perspective_data", panic)
    with pytest.raises(tellegen.TellegenError, match="test panic") as caught:
        tellegen.solve_lacots_gap("unused")
    assert caught.value.code == tellegen.PANIC_CODE


@pytest.mark.parametrize("limit", [0, -1, True, 1.5, 2 * sys.maxsize + 2])
def test_ots_rejects_invalid_topology_limits_with_a_stable_code(limit):
    with pytest.raises(tellegen.TellegenInputError, match="topology_limit") as caught:
        tellegen.solve_ots("unused", topology_limit=limit)
    assert caught.value.code == "REQUEST.MALFORMED"


# -- repeated and overlapping solves ------------------------------------------


@pytest.mark.parametrize("formulation", ["dcpf", "dcopf", "acpf", "socwr", "acopf"])
def test_repeated_solves_match_fresh_requests_after_edits_and_reset(case, formulation):
    case.formulation = formulation
    text = case.module_json

    def fresh(**options):
        return tellegen.solve(text, json.dumps({"formulation": formulation, **options}))

    base = fresh()
    # Dict equality would miss changes to key order and int/float types.
    assert json.dumps(case.solve()) == json.dumps(base)
    first = case.solve()
    assert case.solution is first
    first["flows"].clear()
    assert case.solve() == base  # A returned dict cannot edit the retained network.
    edits = {"deltas": {"2": 2.0}}
    kwargs = {"demand": {2: 2.0}}
    if formulation in ("dcopf", "socwr", "acopf"):
        edits["rates"] = {"3": 5.0}
        kwargs["ratings"] = {3: 5.0}
    expected = fresh(edits=edits)
    assert case.update(**kwargs) == expected
    assert case.update(**kwargs) == expected
    with pytest.raises(tellegen.TellegenInputError) as caught:
        case.update(demand={9999: 1})
    assert caught.value.code == "EDIT.UNKNOWN_ELEMENT"
    with pytest.raises(tellegen.TellegenInputError):
        _ = case.solution  # A failed edit cannot expose the older solution.
    assert case.reset() == base
    assert case.module_json == text


def test_case_uses_one_handle_even_when_the_formulation_changes(case, monkeypatch):
    from tellegen import _tellegen

    original = _tellegen._ParsedCase
    handles = []

    def create(text):
        handles.append(original(text))
        return handles[-1]

    def unexpected(*args):
        pytest.fail("a Case routed through the text-only solve entry")

    monkeypatch.setattr(_tellegen, "_ParsedCase", create)
    monkeypatch.setattr(_tellegen, "solve_module_controlled", unexpected)
    retained = tellegen.load_ir(case.module_json)
    retained.solve()
    retained.update(demand={2: 1})
    retained.sensitivity({"Price": "Active"}, {"Demand": "Active"})
    retained.formulation = "dcpf"
    retained.reset()
    assert len(handles) == 1


def test_replacing_module_text_invalidates_model_and_solution(case, case3_path):
    from tellegen import _tellegen

    original = case.solution
    changed = case3_path.read_bytes().replace(b"2 1 90 30", b"2 1 95 30")
    case._module_json = _tellegen.parse_case(changed, "matpower")
    assert case.solution == tellegen.solve(case.module_json, "{}")
    assert case.solution["objective"] != original["objective"]
    case._module_json = "bad IR"
    invalid = tellegen.load_ir("bad IR")
    for bad in [case, invalid, invalid]:
        with pytest.raises(tellegen.TellegenError) as error:
            _ = bad.solution
        assert error.value.code == "ENGINE.FAILED"


def test_cases_can_still_be_copied_and_pickled(case):
    case.update(demand={2: 1.0})
    _, slots = case.__getstate__()
    assert set(slots) == {
        "_module_json", "_formulation", "_demand", "_ratings",
        "_solution", "_branch_susceptance_formula",
    }
    for other in (copy.deepcopy(case), pickle.loads(pickle.dumps(case))):
        assert other.solution == case.solution
        assert other.solve() == case.solution
        assert other.reset() != case.solution
        assert case.edits["demand"] == {"2": 1.0}


def test_implicit_solves_respect_case_subclass(case):
    class CaseStart(tellegen.Case):
        def solve(self, **kwargs):
            return super().solve(start="case", **kwargs)

    specialized = CaseStart(case.module_json, formulation="acpf")
    expected = tellegen.Case(case.module_json, formulation="acpf").solve(start="case")
    assert specialized.solution == expected
    changed = specialized.update(demand={2: 8.0})
    assert changed["initialization"] == expected["initialization"]
    assert changed["va"] != expected["va"]
    assert specialized.solution is changed
    assert specialized.reset() == expected


def test_restore_case_saved_before_the_dc_line_option(case):
    case.formulation = "dcpf"
    expected = case.update(demand={2: 1.0})
    attrs, slots = case.__getstate__()
    del slots["_branch_susceptance_formula"]
    restored = type(case).__new__(type(case))
    restored.__setstate__((attrs, slots))
    assert restored.branch_susceptance_formula is None
    assert restored.solution == expected
    assert restored.solve() == expected


def test_concurrent_first_use_and_demand_updates_get_independent_results(case):
    case.formulation = "dcpf"
    deltas = list(range(1, 9))
    barrier = Barrier(len(deltas))

    def update(delta):
        barrier.wait(timeout=10)
        return case.update(demand={2: delta})

    with ThreadPoolExecutor(max_workers=len(deltas)) as pool:
        results = list(pool.map(update, deltas))
    for delta, result in zip(deltas, results, strict=True):
        request = {"formulation": "dcpf", "edits": {"deltas": {"2": delta}}}
        assert result == tellegen.solve(case.module_json, json.dumps(request))
    newest = case.edits["demand"]["2"]
    assert case.solution is results[deltas.index(newest)]


@pytest.mark.parametrize("stop", [True, False])
def test_older_solve_cannot_replace_a_new_result_or_cancel_a_peer(case, stop):
    entered, resume = Event(), Event()
    case.formulation = "acopf"

    def pause(event):
        if event["event"] == "phase":
            entered.set()
            assert resume.wait(timeout=10)
            return not stop
        return None

    with ThreadPoolExecutor(max_workers=1) as pool:
        first = pool.submit(case.solve, callback=pause)
        try:
            assert entered.wait(timeout=10)
            peer = case.solve()
            assert peer["status"] == "feasible"
            case.formulation = "dcopf"
            current = case.update(demand={2: 5.0})
        finally:
            resume.set()
        if stop:
            with pytest.raises(tellegen.SolveStopped) as caught:
                first.result(timeout=10)
            assert caught.value.reason == "requested"
        else:
            assert first.result(timeout=10) == peer
    assert case.solution is current


def test_case_converts_prepared_solve_panics(case, monkeypatch):
    from tellegen import _tellegen

    class PanickingCase:
        def solve(self, request, callback):
            raise _tellegen._PanicException("prepared solve")

    monkeypatch.setattr(case, "_parsed", PanickingCase())
    with pytest.raises(tellegen.TellegenError, match="prepared solve") as caught:
        case.solve()
    assert caught.value.code == tellegen.PANIC_CODE


@pytest.mark.parametrize("formulation", ["dcpf", "acpf"])
def test_direct_rows_keep_unicode_and_omit_missing_ratings(case, formulation):
    module = json.loads(case.module_json)
    branch = module["value"]["data"]["branches"][0]
    branch.update(uid="α/宮崎", rate_a=0.0)
    text = json.dumps(module, ensure_ascii=False)
    result = tellegen.Case(text, formulation).solve()
    fresh = tellegen.solve(text, json.dumps({"formulation": formulation}))
    assert json.dumps(result) == json.dumps(fresh)
    flow = result["flows"][0]
    assert flow["uid"] == "α/宮崎"
    assert "rating" not in flow["loading_info"]


@pytest.mark.parametrize("formulation", ["acpf", "dcpf"])
def test_branch_flows_distinguish_an_open_circuit_from_zero_power(case, formulation):
    module = json.loads(case.module_json)
    data = module["value"]["data"]
    data["buses"].append(dict(data["buses"][1], id=4, uid="leaf"))
    lines = data["branches"]
    lines[1]["in_service"] = False
    lines.append(dict(lines[0], uid="parallel"))
    lines.append(dict(lines[0], to=4, uid="unloaded"))
    text = json.dumps(module)

    rows = tellegen.Case(text, formulation).solve()["flows"]
    assert rows == tellegen.solve(text, json.dumps({"formulation": formulation}))["flows"]
    assert [(row["branch"], row["uid"]) for row in rows] == [
        (i, line["uid"]) for i, line in enumerate(lines, 1) if line["in_service"]
    ]
    first, reverse, parallel, unloaded = rows
    assert first["pf"] == pytest.approx(parallel["pf"])
    assert first["pf"] > 0 > reverse["pf"]
    assert unloaded["pf"] == 0
    if formulation == "acpf":
        assert first["pt"] < 0 < reverse["pt"]
        assert first["pf"] + first["pt"] > 0
        assert unloaded["qf"] == unloaded["pt"] == unloaded["qt"] == 0
    else:
        assert all(row.keys().isdisjoint({"qf", "pt", "qt"}) for row in rows)


def test_case_skips_json_round_trips_for_large_tables(case, monkeypatch):
    decode = json.loads

    def check_payload(text):
        value = decode(text)
        if isinstance(value, dict) and value.get("outcome") == "solved":
            for key in ("lmp", "va", "flows", "dispatch", "branch_constraints"):
                assert not value.get(key), key
        return value

    monkeypatch.setattr(json, "loads", check_payload)
    solution = case.solve()
    assert solution["lmp"] and solution["va"] and solution["flows"]
    assert solution["dispatch"] and solution["branch_constraints"]


@pytest.mark.parametrize(("factory", "formulation"), [
    ("to_dc_opf_instance", "dcopf"),
    ("to_ac_pf_instance", "acpf"),
    ("to_ac_opf_instance", "socwr"),
    ("to_ac_opf_instance", "acopf"),
])
def test_typed_powerio_input_matches_one_shot_after_a_formulation_error(
    case3_path, factory, formulation,
):
    powerio = pytest.importorskip("powerio")
    module = powerio.parse(str(case3_path))
    text = powerio.serialize(getattr(module, factory)()).text
    case = tellegen.load_ir(text)
    case.formulation = formulation
    expected = tellegen.solve(text, json.dumps({"formulation": formulation}))
    assert case.solve() == expected
    case.formulation = "dcpf"
    with pytest.raises(tellegen.TellegenInputError) as wrong:
        case.solve()
    assert wrong.value.code == "REQUEST.UNSUPPORTED"
    case.formulation = formulation
    assert case.solve() == expected
