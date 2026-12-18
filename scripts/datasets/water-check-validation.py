"""Write the comparison of three solvers into a synthetic water network's check.md.

    python3 scripts/datasets/water-check-validation.py texas
    python3 scripts/datasets/water-check-validation.py uae

Reads scripts/datasets/<name>-water-validation.json, the record of one 24 hour run of the
network in each of tellegen-water (GGA), EPANET 2.2 (through WNTR) and WaterModels.jl (NC on
Ipopt), and replaces the "## Three solvers" section of apps/web/static/examples/<name>/water/
check.md (or adds it before "## What is sourced and what is assumed"). The record is made by
the validation tools described in scripts/datasets/texas-water-network.md. This script only reports it.

Tolerance: the largest head difference at most 0.05 m, and the largest flow difference at most
0.1 % of the largest flow in the network, for every pair, over every node and link and hour.
"""

import hashlib
import json
import sys
from pathlib import Path

REPO = Path(__file__).resolve().parents[2]
HEAD_TOL_M = 0.05
FLOW_TOL_SHARE = 0.001


def sig(x):
    return "0" if x == 0 else f"{float(f'{x:.2g}'):g}"


def table(head, rows):
    out = [f"| {' | '.join(head)} |", "|" + "|".join("---" for _ in head) + "|"]
    out += [f"| {' | '.join(str(c) for c in r)} |" for r in rows]
    return "\n".join(out)


def pair_rows(pairs, flow_tol):
    rows = []
    for p in pairs:
        h, q = p["heads_m"], p["flows_l_s"]
        ok = h["max"] <= HEAD_TOL_M and q["max"] <= flow_tol
        rows.append(
            [
                f"{p['pair'][0]} and {p['pair'][1]}",
                f"{sig(h['max'])} m",
                f"{sig(h['median'])} m",
                f"{sig(q['max'])} L/s",
                f"{sig(q['median'])} L/s",
                f"`{q['at']['id']}`, hour {q['at']['hour']}",
                "pass" if ok else "**fail**",
            ]
        )
    return rows


HEAD = ["Pair", "Heads, largest", "Heads, median", "Flows, largest", "Flows, median", "Largest flow difference at", "Check"]


def section(name, v, inp_sha):
    sv = v["solvers"]
    flow_tol = FLOW_TOL_SHARE * v["largest_flow_l_s"]
    L = ["## Three solvers", ""]
    folded = "original" in v
    L.append(
        f"The network was solved over the same 24 hours by three independent codes: {sv['tellegen']['name']}, "
        f"{sv['EPANET']['name']}, and {sv['WaterModels']['name']} (status {sv['WaterModels']['status']}). "
        f"WaterModels.jl solves the hours as one problem with the pumps on the statuses EPANET reports, and returns "
        f"{sv['WaterModels']['hours']} hours; EPANET and tellegen-water give 25 instants. Differences are absolute, over "
        f"every node head and every link flow. Tolerance: the largest head difference at most {HEAD_TOL_M} m, and the "
        f"largest flow difference at most {FLOW_TOL_SHARE * 100:g} % of the largest flow in the network "
        f"({v['largest_flow_l_s']:,.0f} L/s, so {flow_tol:.1f} L/s)."
    )
    L.append("")
    if folded:
        o = v["original"]
        L.append(
            f"WaterModels.jl ignores minor losses, which {v['folded_pipes']} mains of this network have, and on the "
            f"network as it is it stopped at its iteration limit ({o.get('WaterModels_status')}, after "
            f"{o.get('WaterModels_seconds', 0):.0f} s). The three-way comparison therefore runs on a copy in which "
            "each minor loss is folded into a lower Hazen-Williams C that gives the same head loss at EPANET's flow at "
            "0:00. EPANET and tellegen-water are also compared on the network as it is (last row)."
        )
        L.append("")
        rows = pair_rows(v["pairs"], flow_tol)
        rows += [[f"{r[0]}, network as it is"] + r[1:] for r in pair_rows(o["pairs"], flow_tol)]
        L.append(table(HEAD, rows))
        L.append("")
        L.append(
            "On the network as it is, the flow difference between EPANET and tellegen-water comes from the minor loss "
            "constant: EPANET's assumes g = 32.2 ft/s2, 0.08 % below tellegen-water's; with the losses folded into "
            "C the two agree to the table's first row."
        )
    else:
        L.append(table(HEAD, pair_rows(v["pairs"], flow_tol)))
    L.append("")
    L.append(
        table(
            ["Solver", "Time to solve"],
            [
                ["tellegen-water", f"{sv['tellegen']['seconds'] * 1000:.1f} ms"],
                ["EPANET 2.2", f"{sv['EPANET']['seconds'] * 1000:.0f} ms"],
                ["WaterModels.jl", f"{sv['WaterModels']['seconds']:.1f} s"],
            ],
        )
    )
    L.append("")
    fl = v["flags"]
    L.append(
        f"Times are wall clock on {v['machine']}. In EPANET's run{' of the folded copy' if folded else ''}: {fl['negative_pressures']} negative pressures, "
        f"{fl['cut_off_nodes']} cut-off nodes, {len(fl['pumps_off_curve'])} pumps off their curves (every pump between "
        f"{fl['pump_q_over_design'][0]} and {fl['pump_q_over_design'][1]} of its design flow), "
        f"{len(fl['pumps_not_running'])} pumps stopped, {len(fl['tanks_at_limit'])} tanks at a limit."
    )
    L.append("")
    match = v["inp_sha256"] == inp_sha
    L.append(
        f"Network sha256 `{v['inp_sha256'][:16]}`"
        + (" (this network)." if match else " (**an earlier build of the network; rerun the comparison**).")
    )
    L.append("")
    return "\n".join(L)


def main():
    name = sys.argv[1]
    v = json.loads((REPO / f"scripts/datasets/{name}-water-validation.json").read_text())
    folder = REPO / f"apps/web/static/examples/{name}/water"
    inp_sha = hashlib.sha256((folder / f"{name}-water.inp").read_bytes()).hexdigest()
    check = folder / "check.md"
    text = check.read_text()
    new = section(name, v, inp_sha)
    start = text.find("## Three solvers")
    if start >= 0:
        end = text.find("\n## ", start + 1)
        text = text[:start] + new + (text[end:] if end >= 0 else "")
    else:
        at = text.find("## What is sourced and what is assumed")
        text = text[:at] + new + "\n" + text[at:] if at >= 0 else text.rstrip("\n") + "\n\n" + new
    check.write_text(text.rstrip("\n") + "\n")
    print(f"Wrote the comparison into {check.relative_to(REPO)}.")


if __name__ == "__main__":
    main()
