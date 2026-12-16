"""Exercise the installed switching wheel across the PowerIO IR boundary."""

import io
from pathlib import Path

import powerio
import pytest
import tellegen

CASE = Path(__file__).resolve().parents[2] / "validation/evidence/studies/case3.m"


@pytest.mark.parametrize("model", ["dcots", "lacots", "acots"])
def test_typed_switching_roundtrip(model):
    instance = powerio.parse(CASE).to_ac_ots_instance(max_switched=0)
    report = tellegen.solve_ots(instance, model=model)
    assert report["exhausted"] and report["visited"] == 1
    assert report["best"]["closed"] == [True] * 3
    assert report["branch_ids"] == [row["id"] for row in instance.value.branches]
    solution = powerio.deserialize(io.StringIO(report["ac_solution_ir"])).value
    assert isinstance(solution, powerio.AcOtsSolution)
    assert solution.branch_closed == report["best"]["closed"]
    assert solution.instance.branch_order == report["branch_ids"]
    assert isinstance(solution.ac_solution, powerio.AcOpfSolution)
    assert solution.instance.initial_closed == [True] * len(report["branch_ids"])
    if model == "acots":
        assert solution.objective == pytest.approx(report["best"]["objective"])
    else:
        assert report["restoration"]["status"] == "ac_feasible"
        assert solution.objective == pytest.approx(report["restoration"]["objective"])


def test_unrestricted_switching_and_limit():
    ir = tellegen.load(CASE).module_json
    complete = tellegen.solve_ots(ir, restore=False)
    assert complete["visited"] == 8 and complete["exhausted"]
    assert complete["best"] and complete["ac_solution_ir"] is None
    short = tellegen.solve_ots(ir, topology_limit=1, restore=False)
    assert short["visited"] == 1 and not short["exhausted"]
    with pytest.raises(tellegen.TellegenInputError):
        tellegen.solve_ots(ir, topology_limit=0)


def test_lacots_relaxation_against_exhaustive_search():
    ir = tellegen.load(CASE).module_json
    gap = tellegen.solve_lacots_gap(ir)
    binary, relaxed = gap["integer"], gap["relaxed"]
    assert binary["status"] == relaxed["status"] == "optimal"
    expected = tellegen.solve_ots(ir, restore=False)["best"]["objective"]
    assert binary["objective"] == pytest.approx(expected, abs=5e-4)
    assert relaxed["objective"] <= binary["objective"] + 5e-4
    assert gap["gap_percent"] == pytest.approx(0, abs=1e-4)
    assert all(min(abs(z), abs(z - 1)) < 1e-6 for z in binary["closed"])


def test_relaxation_preserves_fixed_topology_and_rejects_islanding():
    module = powerio.parse(CASE)
    fixed = module.to_ac_ots_instance(switchable="none")
    report = tellegen.solve_lacots_gap(fixed)
    assert report["integer"]["closed"] == report["relaxed"]["closed"] == [1.0] * 3
    islands = powerio.serialize(module.to_ac_ots_instance(islanding="allowed")).text
    with pytest.raises(tellegen.TellegenError, match="forbidden islanding"):
        tellegen.solve_lacots_gap(islands)


def test_progress_callback_sees_each_topology():
    ir = powerio.parse(CASE)
    events = []
    report = tellegen.solve_ots(ir, model="acots", callback=events.append)
    assert report["exhausted"] and "stopped" not in report
    phases = [e["label"] for e in events if e["event"] == "phase"]
    topologies = [p for p in phases if p.startswith("topology ") and ":" not in p]
    assert len(topologies) == report["visited"] - report["policy_rejected"]
    assert "topology 1: base solve" in phases
    assert any(e["event"] == "iteration" for e in events)


@pytest.mark.parametrize("model", ["dcots", "lacots", "acots"])
@pytest.mark.parametrize("stop", [False, StopIteration, KeyboardInterrupt])
def test_callback_stop_returns_the_incumbent(model, stop):
    case = powerio.parse(CASE)
    events = []

    def stop_after_first(event):
        events.append(event.get("label"))
        if events[-1] == "topology 2":
            if stop is False:
                return False
            raise stop

    if stop is KeyboardInterrupt:
        with pytest.raises(tellegen.SolveInterrupted) as exc:
            tellegen.solve_ots(case, model=model, callback=stop_after_first)
        report = exc.value.result
    else:
        report = tellegen.solve_ots(case, model=model, callback=stop_after_first)
    assert events[-1] == "topology 2"
    assert report["stopped"] == "requested"
    assert not report["exhausted"]
    assert report["visited"] == report["solved"] == 1
    assert report["best"]["closed"] == [True] * 3
    if model == "acots":
        assert report["ac_solution_ir"] and report["restoration"] is None
    else:
        assert report["ac_solution_ir"] is None
        assert report["restoration"] == {"status": "stopped", "reason": "requested"}


def test_time_limit_stops_the_search_and_restoration():
    import time

    ir = powerio.parse(CASE)

    def slow(event):
        if event["event"] == "phase" and event["label"] == "topology 2":
            time.sleep(0.3)

    report = tellegen.solve_ots(ir, model="lacots", callback=slow, time_limit=0.2)
    assert report["stopped"] == "time_limit"
    assert report["visited"] == 1 and report["best"] is not None
    # The restoration shares the deadline the search ran out of.
    assert report["restoration"] == {"status": "stopped", "reason": "time_limit"}


def test_iteration_limit_fails_each_ac_dispatch():
    ir = powerio.parse(CASE)
    report = tellegen.solve_ots(ir, model="acots", solver={"max_iterations": 1})
    assert report["exhausted"] and "stopped" not in report
    assert report["best"] is None
    assert report["failed"] == report["visited"] - report["policy_rejected"]
    with pytest.raises(tellegen.TellegenInputError) as exc:
        tellegen.solve_ots(ir, solver={"max_iterations": 0})
    assert exc.value.code == "EDIT.OUT_OF_RANGE"


@pytest.mark.parametrize("controls", [
    {"solver": False}, {"solver": []}, {"solver": 42}, {"solver": {"unknown": 1}},
    {"solver": {"tolerance": object()}}, {"time_limit": "abc"}, {"time_limit": float("nan")},
])
def test_invalid_switching_controls_are_coded_input_errors(controls):
    with pytest.raises(tellegen.TellegenInputError) as exc:
        tellegen.solve_ots(powerio.parse(CASE), **controls)
    assert exc.value.code == "REQUEST.MALFORMED"


@pytest.mark.parametrize("solver", [
    {"accuracy": "standard"}, {"accuracy": "tight"}, {"recovery": True}, {"recovery": False},
    {"threads": 1}, {"print_level": 0}, {"print_level": 5}, {"pounce_options": {"max_soc": 2}},
])
def test_switching_refuses_standalone_ac_opf_settings(solver):
    ir = tellegen.load(CASE).module_json
    events = []
    with pytest.raises(tellegen.TellegenInputError) as exc:
        tellegen.solve_ots(ir, model="acots", solver=solver, callback=events.append)
    assert exc.value.code == "REQUEST.UNSUPPORTED"
    assert f"solver.{next(iter(solver))}" in str(exc.value)
    assert not events
