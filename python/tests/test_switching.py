"""Exercise the installed switching wheel across the PowerIO IR boundary."""

import io
from pathlib import Path

import pytest
import tellegen

CASE = Path(__file__).resolve().parents[2] / "validation/evidence/studies/case3.m"


@pytest.mark.parametrize("model", ["dcots", "lacots", "acots"])
def test_typed_switching_roundtrip(model):
    import powerio

    instance = powerio.parse(CASE).to_ac_ots_instance(max_switched=0)
    report = tellegen.solve_ots(powerio.serialize(instance).text, model=model)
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
    import powerio

    module = powerio.parse(CASE)
    fixed = powerio.serialize(module.to_ac_ots_instance(switchable="none")).text
    report = tellegen.solve_lacots_gap(fixed)
    assert report["integer"]["closed"] == report["relaxed"]["closed"] == [1.0] * 3
    islands = powerio.serialize(module.to_ac_ots_instance(islanding="allowed")).text
    with pytest.raises(tellegen.TellegenError, match="forbidden islanding"):
        tellegen.solve_lacots_gap(islands)


def test_progress_callback_sees_each_topology():
    ir = tellegen.load(CASE).module_json
    events = []
    report = tellegen.solve_ots(ir, model="acots", callback=events.append)
    assert report["exhausted"] and "stopped" not in report
    phases = [e["label"] for e in events if e["event"] == "phase"]
    topologies = [p for p in phases if p.startswith("topology ") and ":" not in p]
    assert len(topologies) == report["visited"] - report["policy_rejected"]
    assert "topology 1: base solve" in phases
    assert any(e["event"] == "iteration" for e in events)


def test_callback_stop_returns_the_incumbent():
    ir = tellegen.load(CASE).module_json

    def stop_after_first(event):
        label = event.get("label", "")
        return not (label.startswith("topology ") and label != "topology 1" and ":" not in label)

    report = tellegen.solve_ots(ir, model="acots", callback=stop_after_first, restore=False)
    assert report["stopped"] == "requested"
    assert not report["exhausted"]
    assert report["solved"] == 1 and report["best"]["closed"] == [True] * 3


def test_time_limit_stops_the_search_and_restoration():
    import time

    ir = tellegen.load(CASE).module_json

    def slow(event):
        if event["event"] == "phase" and event["label"] == "topology 1":
            time.sleep(0.3)

    report = tellegen.solve_ots(ir, model="lacots", callback=slow, time_limit=0.2)
    assert report["stopped"] == "time_limit"
    assert report["visited"] == 1 and report["best"] is not None
    # The restoration shares the deadline the search ran out of.
    assert report["restoration"] == {"status": "stopped", "reason": "time_limit"}


def test_iteration_limit_fails_each_ac_dispatch():
    ir = tellegen.load(CASE).module_json
    report = tellegen.solve_ots(ir, model="acots", solver={"max_iterations": 1})
    assert report["exhausted"] and "stopped" not in report
    assert report["best"] is None
    assert report["failed"] == report["visited"] - report["policy_rejected"]
    with pytest.raises(tellegen.TellegenError):
        tellegen.solve_ots(ir, solver={"max_iterations": 0})
    with pytest.raises(tellegen.TellegenError):
        tellegen.solve_ots(ir, solver={"unknown": 1})
