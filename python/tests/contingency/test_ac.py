import cmath
import json
import math

import pytest
import tellegen
from tellegen.contingency import (
    AcScreener,
    ContinuationOptions,
    PowerFlowOptions,
    power_flow,
)


def check_terminal_flows(buses, branches):
    """Independently reconstruct every terminal from its series current."""
    v = {
        row["bus"]: cmath.rect(row["vm"], math.radians(row["va_deg"])) for row in buses
    }
    net = dict.fromkeys(v, 0j)
    pairs = [(1, 2), (2, 3), (1, 3)]
    for line in branches:
        f, t = pairs[line["branch"] - 1]
        i = (v[f] - v[t]) / (0.1j)
        for side, k, current in [("from", f, i), ("to", t, -i)]:
            power = 100 * v[k] * current.conjugate()
            net[k] += power
            assert line[f"p_{side}_mw"] == pytest.approx(power.real, abs=1e-4)
            assert line[f"q_{side}_mvar"] == pytest.approx(power.imag, abs=1e-4)
    assert net[3] == pytest.approx(-110 - 20j, abs=1e-4)
    return net


def test_power_flow_matches_nodal_balance_and_base(triangle):
    result = power_flow(triangle)
    assert result.converged and result.controls_settled
    assert result.status == "converged"
    assert result.iterations == 3
    assert result.raw["max_mismatch_mva"] / 100 <= 1e-8
    assert result.raw["losses_mw"] == pytest.approx(0, abs=1e-4)
    net = check_terminal_flows(result.buses, result.branches)
    for generator in result.generators:
        assert complex(generator["pg_mw"], generator["qg_mvar"]) == pytest.approx(
            net[generator["bus"]], abs=1e-4
        )
    study = AcScreener(triangle)
    assert study.base().raw == result.raw
    assert json.loads(result.to_json()) == result.raw
    assert study.bring_up is None
    assert study.base(rating="b").branches[0]["rate_mva"] == 120
    changed = power_flow(
        triangle,
        dispatch={2: 35},
        pf=PowerFlowOptions(
            step="optimal_multiplier",
            start="flat",
            switched_shunts="locked",
            taps="locked",
            phase_shifters="locked",
        ),
    )
    assert changed.converged
    assert changed.generators[1]["pg_mw"] == 35


def test_limit_and_delayed_switching_modes(triangle):
    encoded = json.loads(triangle.module_json)
    encoded["value"]["data"]["generators"][1]["qmax"] = 1
    network = json.dumps(encoded)
    free = power_flow(network, pf=PowerFlowOptions(q_limits="ignore"))
    assert free.generators[1]["qg_mvar"] > 10
    for rule in ("immediately", 1e-4):
        result = power_flow(
            network, pf=PowerFlowOptions(q_limits=rule, q_switching="one_at_a_time")
        )
        assert result.controls_settled
        assert result.generators[1]["qg_mvar"] == pytest.approx(1)
        assert result.buses[1]["vm"] < 1
        check_terminal_flows(result.buses, result.branches)


def test_ac_caps_and_stored_state_diagnostics(triangle):
    budget = PowerFlowOptions(max_iterations=0)
    result = power_flow(triangle, pf=budget)
    assert not result.converged and not result.controls_settled
    assert result.status == "iteration_limit"
    assert result.iterations == 0
    with pytest.raises(tellegen.TellegenSolveError) as error:
        AcScreener(triangle, pf=budget)
    assert error.value.code == "SOLVE.NOT_CONVERGED"
    stored = AcScreener(triangle, base="stored")
    assert len(stored.bring_up["closure"]["buses"]) == 3
    assert all(s["status"] == "converged" for s in stored.bring_up["stages"])
    with pytest.raises(tellegen.TellegenSolveError) as error:
        AcScreener(
            triangle,
            base="stored",
            min_mva=1000,
            pf=PowerFlowOptions(max_iterations=0, tolerance=1e-12),
        )
    assert error.value.bring_up["stages"]
    assert not error.value.bring_up["closure"]["buses"]


def test_post_outage_physics_and_continuation(triangle, named):
    study = AcScreener(triangle)
    first = named.cases[0]
    for target in (1, "1-2", first):
        direct = study.detail(target)
        rebuilt = study.brute_force(target)
        for result in (direct, rebuilt):
            assert result["status"] == "screened"
            assert result["max_mismatch_mva"] / 100 <= 1e-8
            net = check_terminal_flows(result["voltages"], result["flows"])
            assert net[2].real == pytest.approx(20, abs=1e-4)
        assert direct["vmin"] == pytest.approx(rebuilt["vmin"], abs=1e-6)
    trace = study.continuation(first)
    assert trace["trace"]["stop"] == "reached_target"
    assert trace["trace"]["lambda"] == 1
    assert trace["detail"]["vmin"] == pytest.approx(direct["vmin"], abs=1e-6)
    stopped = study.continuation(
        first,
        cpf=ContinuationOptions(
            max_controlled_steps=0,
            max_arc_steps=0,
        ),
    )
    assert "detail" not in stopped
    assert stopped["trace"]["stop"] == "step_limit"
    with pytest.raises(tellegen.TellegenInputError, match="single slack"):
        study.continuation(first, pf=PowerFlowOptions(slack="distributed"))


def test_skipped_unresolved_and_failed_cases_are_distinct(triangle, named):
    study = AcScreener(triangle)
    before = study.screen(voltage=(0.999, 1.001))
    assert before.base["controls_settled"] and before.voltage_violations
    assert before.raw == study.screen(voltage=(0.999, 1.001), threads=2, chunk=1).raw
    assert study.screen(voltage="off").voltage_violations == []
    assert study.screen(prefilter=4).summary()["prefiltered"] == 3
    assert (
        study.screen(pf=PowerFlowOptions(max_iterations=0)).summary()["not_converged"]
        == 3
    )
    assert study.screen_list(named).summary()["unresolved"] == 1
    assert (
        study.screen_list(named, start=1, count=2).cases
        == study.screen_list(named, threads=2, chunk=1).cases[1:]
    )
    with pytest.raises(tellegen.TellegenSolveError, match="cancelled"):
        study.screen(progress=lambda *_: False)
    assert study.restrict_outages(kv=(220, 240)) == 1
    assert study.screen().total == 1
    assert study.restrict_outages() == 3
    assert study.screen(voltage=(0.999, 1.001)).raw == before.raw
    with pytest.raises(tellegen.TellegenInputError):
        study.screen(min_flow_change=(1, -1))
    with pytest.raises(tellegen.TellegenInputError):
        study.screen(voltage=(1.1, 0.9))
