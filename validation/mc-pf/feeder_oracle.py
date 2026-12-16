"""Compare generated street feeders with OpenDSS at peak, 30% load and zero.

Run from the repository root with Python 3.11+ and the CI-pinned backend:
    python3 -m pip install opendssdirect.py==0.9.4 dss-python==0.15.7 dss-python-backend==0.14.5
    python3 validation/mc-pf/feeder_oracle.py
"""

import json
import math
import os
import subprocess
import tempfile
from collections import defaultdict
from pathlib import Path

import opendssdirect as dss


def pairs(values):
    return [complex(r, i) for r, i in zip(values[::2], values[1::2], strict=True)]


def phasor(value):
    assert math.isfinite(value["re"]) and math.isfinite(value["im"])
    return complex(value["re"], value["im"])


def voltages(ctx, net):
    """Read every feeder node. In this fixture, neutral 4 is grounded at every bus."""
    values = {}
    for bus in net["buses"]:
        name = bus["id"]
        assert ctx.Circuit.SetActiveBus(name) >= 0 and ctx.Bus.Name() == name
        assert ctx.Bus.Coorddefined(), name
        assert abs(ctx.Bus.X() - bus["location"]["x"]) < 1e-12
        assert abs(ctx.Bus.Y() - bus["location"]["y"]) < 1e-12
        assert bus["grounded"] == ["4"]
        nodes = [str(n) for n in ctx.Bus.Nodes()]
        assert set(nodes) == set(bus["terminals"]) - {"4"}
        for t, v in zip(nodes, pairs(ctx.Bus.Voltages()), strict=True):
            assert math.isfinite(abs(v)), (name, t)
            values[name, t] = v
        values[name, "4"] = 0j
    return values


def ports(ctx, net):
    """Aggregate repeated winding ends at their common neutral."""
    currents = defaultdict(complex)
    for kind in ("line", "transformer", "load"):
        for row in net[kind + "s"]:
            key = f"{kind}.{row['name']}"
            assert ctx.Circuit.SetActiveElement(key) >= 0
            element = ctx.CktElement
            assert element.Name().lower() == key
            buses = [bus.split(".")[0] for bus in element.BusNames()]
            width = element.NumConductors()
            amps = pairs(element.Currents())
            for j, (node, current) in enumerate(
                zip(element.NodeOrder(), amps, strict=True)
            ):
                assert math.isfinite(abs(current)), (key, j)
                currents[key, buses[j // width], str(node or 4)] += current
                if kind == "line":
                    assert abs(current) <= row["i_max"][j % width], key
            if kind == "transformer":
                power = pairs(element.Powers())
                assert len(buses) == len(row["windings"])
                # DSS carries a common impedance base. Check actual currents
                # and power against the independent winding limits in PowerIO.
                limits = row["extras"]["bmopf_winding_metadata"]
                for w, winding in enumerate(row["windings"]):
                    rating = limits[str(w)]
                    limit = winding["s_rating"]
                    if len(buses) == 3 and w > 0:
                        limit /= 2
                    assert rating["s_max"] == limit
                    block = slice(w * width, (w + 1) * width)
                    assert 1000 * abs(sum(power[block])) <= limit, (key, w)
                    for i, s in zip(amps[block], power[block], strict=True):
                        assert abs(i) <= rating["i_max"], (key, w)
                        assert 1000 * abs(s) <= limit / row["phases"], (key, w)
    return currents


def errors(ctx, data):
    ctx.Text.Command(
        "set mode=snapshot controlmode=off maxiterations=1000 tolerance=1e-12"
    )
    ctx.Solution.Solve()
    assert ctx.Solution.Converged()
    net, result = data["net"], data["result"]
    v = voltages(ctx, net)
    for load in net["loads"]:
        labels = load["terminal_map"]
        for phase, base in zip(
            labels[:-1], load["voltage_model"]["v_nom"], strict=True
        ):
            pu = abs(v[load["bus"], phase] - v[load["bus"], labels[-1]]) / base
            assert 0.95 <= pu <= 1.05, (load["name"], pu)

        if len(labels) == 4:
            for i, a in enumerate(labels[:3]):
                for b in labels[i + 1 : 3]:
                    pu = abs(v[load["bus"], a] - v[load["bus"], b]) / 480
                    assert 0.95 <= pu <= 1.05, (load["name"], a, b, pu)

    current = ports(ctx, net)
    # Sum power at the station end of feeder elements, excluding the
    # equivalent ideal source circuit introduced by the writer.
    (source,) = net["sources"]
    station = source["bus"]
    assert sorted(t["terminal"] for t in result["source_reactions"]) == ["1", "2", "3"]
    power = sum(
        v[bus, terminal] * amps.conjugate()
        for (_, bus, terminal), amps in current.items()
        if bus == station
    )
    expected_v = {
        (t["bus"], t["terminal"]): phasor(t["voltage"]) for t in result["terminals"]
    }
    assert len(expected_v) == len(result["terminals"]) and expected_v.keys() == v.keys()
    expected_i = defaultdict(complex)
    for t in result["element_ports"]:
        name = t["kind"] + "." + t["element"]
        expected_i[name, t["bus"], t["terminal"]] += phasor(t["current_into_element"])
    assert expected_i.keys() == current.keys()
    expected_s = sum(
        phasor(t["power_into_network"]) for t in result["source_reactions"]
    )
    return (
        max(abs(v[k] - expected_v[k]) for k in v),
        max(abs(current[k] - expected_i[k]) for k in current),
        abs(power - expected_s),
    )


def compare(case):
    data = json.loads(case.read_text())
    for name in ("buscoords.csv", "case.dss"):
        (case.parent / name).write_text(data["files"][name])
    ctx = dss.NewContext()
    ctx.Basic.AllowDOScmd(False)
    ctx.Basic.AllowEditor(False)
    ctx.Basic.AllowChangeDir(False)
    ctx.Text.Command(f'redirect "{case.parent / "case.dss"}"')
    dv, di, ds = errors(ctx, data)
    print(f"{case.stem}  {dv:.6g} V  {di:.6g} A  {ds:.6g} VA")
    assert dv < 1e-4 and di < 1e-4 and ds < 5e-3, case.name


def main():
    if not __debug__:
        raise RuntimeError("Run this verification without Python's -O option")
    print(dss.Basic.Version())
    with tempfile.TemporaryDirectory() as directory:
        subprocess.run(
            [
                "cargo",
                "test",
                "--locked",
                "-p",
                "tellegen-synth",
                "--features",
                "distribution-pf",
                "--test",
                "feeder_oracle",
            ],
            env={**os.environ, "TELLEGEN_FEEDER_ORACLE": directory},
            check=True,
        )
        cases = sorted(Path(directory).glob("*.json"))
        assert len(cases) == 15, cases
        for case in cases:
            compare(case)


if __name__ == "__main__":
    main()
