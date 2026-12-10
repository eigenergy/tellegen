"""Check the CATS native oracle output, its cost separation, and the DC tie."""

import json
import math
import sys
from collections import Counter
from hashlib import sha256
from pathlib import Path

here = Path(__file__).parent
native = json.loads((here / "native.json").read_text())
checks = json.loads((here / "precision-checks.json").read_text())
source = json.loads(Path(sys.argv[1]).read_text())["value"]["data"]
output = Path(sys.argv[2])
assert (
    checks["lmp_population_sd_limit"]
    == native["lmp_stddev_limit"]
    == 1.1 * native["base_lmp_stddev"]
)


def rows(name):
    entries = [json.loads(line) for line in (output / name).read_text().splitlines()]
    assert len(entries) > 1 and entries[0]["baseline"]["termination"] == "Solved", name
    trials = {entry["bus"]: entry for entry in entries[1:]}
    assert len(trials) == len(entries) - 1, f"duplicate bus in {name}"
    return trials


def status(trial):
    result = trial["result"]
    if "Ok" in result:
        return result["Ok"]["termination"]
    return (
        "PrimalInfeasible"
        if result["Err"].endswith(": PrimalInfeasible")
        else "Unresolved"
    )


initial = rows("cats-native.ndjson")
candidate_ids = json.dumps(sorted(initial), separators=(",", ":")).encode()
assert sha256(candidate_ids).hexdigest() == native["sha256"]["candidate_ids"]
assert len(initial) == native["candidate_count"]
counts = Counter(map(status, initial.values()))
assert counts == {
    **checks["initial_termination_counts"],
    "PrimalInfeasible": native["infeasible"],
    "Unresolved": native["nonconverged"],
}
winners = {row["bus"] for row in native["top_five"]}
initial_cost = max(initial[bus]["result"]["Ok"]["cost"] for bus in winners)
overlapping = sorted(
    bus
    for bus, trial in initial.items()
    if bus not in winners
    and "Ok" in trial["result"]
    and trial["result"]["Ok"]["dual_cost"] <= initial_cost
)
assert (
    overlapping
    == checks["initial_dual_estimates_at_or_below_fifth_cost_outside_top_five"]
)
final = initial.copy()
pending = {
    bus
    for bus, trial in initial.items()
    if status(trial) in {"AlmostSolved", "Unresolved"}
}
groups = {
    f"cats-{threshold}.ndjson": ids
    for threshold, ids in checks[
        "constraint_generation_retries_by_near_binding"
    ].items()
}
groups["cats-reordered.ndjson"] = checks[
    "full_model_retries_with_source_bus_rows_reversed"
]
for file, ids in groups.items():
    results = rows(file)
    assert set(results) == set(ids) and set(ids) <= pending, file
    pending.difference_update(ids)
    for bus, trial in results.items():
        assert status(trial) in {"Solved", "PrimalInfeasible"}, (file, bus)
        if trial["rounds"]:
            assert (
                trial["rounds"][-1]["added"] == trial["rounds"][-1]["violated"] == 0
            ), bus
    final.update(results)
assert not pending, pending

feasible = {
    bus: trial["result"]["Ok"]
    for bus, trial in final.items()
    if status(trial) == "Solved"
}
eligible = {
    bus
    for bus, result in feasible.items()
    if result["lmp_stddev"] <= checks["lmp_population_sd_limit"]
}
assert all(result["price_count"] == native["bus_count"] for result in feasible.values())
assert checks["final_counts"] == {
    "Solved": len(feasible),
    "PrimalInfeasible": len(final) - len(feasible),
    "qualified_by_lmp_limit": len(eligible),
}
assert winners <= eligible
fifth_cost = max(feasible[bus]["cost"] for bus in winners)
competitor = min(feasible.keys() - winners, key=lambda bus: feasible[bus]["dual_cost"])
dual_cost = feasible[competitor]["dual_cost"]
assert dual_cost > fifth_cost
assert competitor == checks["lowest_nonwinning_dual_cost"]["bus"]
assert abs(dual_cost - checks["lowest_nonwinning_dual_cost"]["dual_cost"]) < 1e-5
assert abs(fifth_cost - checks["largest_winning_primal_cost"]) < 1e-5

# Moving 100 MW to or from this leaf preserves every feasible dispatch.
leaf, neighbor = 1904, 3805
assert next(bus["kind"] for bus in source["buses"] if bus["id"] == leaf) == "PV"
assert not any(load["bus"] == leaf and load["in_service"] for load in source["loads"])
assert not any(
    source[key] for key in ("shunts", "storage", "switches", "transformers_3w", "hvdc")
)
(line,) = [
    branch
    for branch in source["branches"]
    if leaf in (branch["from"], branch["to"]) and branch["in_service"]
]
(unit,) = [
    generator
    for generator in source["generators"]
    if generator["bus"] == leaf and generator["in_service"]
]
assert (
    {line["from"], line["to"]} == {leaf, neighbor}
    and line["tap"] in (0, 1)
    and line["shift"] == 0
)
assert unit["pmin"] == 0 and unit["pmax"] == 1.6
max_flow_mw = max(
    abs(g - d) for g in (unit["pmin"], unit["pmax"]) for d in (0, native["load_mw"])
)
max_angle_deg = math.degrees(
    max_flow_mw / source["base_mva"] * (line["r"] ** 2 + line["x"] ** 2) / line["x"]
)
assert max_flow_mw < line["rate_a"] and max_angle_deg < min(
    -line["angmin"], line["angmax"]
)
print(
    f"{len(final)} sites, {len(eligible)} eligible, {dual_cost - fifth_cost:.5f} $/h separation, "
    f"buses {leaf} and {neighbor} tied"
)
