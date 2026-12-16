#!/usr/bin/env python3
"""Compare one-shot and repeated solves with the installed Tellegen wheel."""

import argparse
import json
from pathlib import Path
from statistics import median
from time import perf_counter_ns

import tellegen


def measure(path, formulation, repeats, demand):
    case = tellegen.load(path)
    case.formulation = formulation
    text = case.module_json
    request = {"formulation": formulation}
    if demand:
        bus, delta = demand
        request["edits"] = {"deltas": {bus: delta}}
    body = json.dumps(request)

    def one_shot():
        return tellegen.solve(text, body)

    def retained():
        if demand:
            return case.update(demand={bus: delta})
        return case.solve()

    def parse_probe():
        # The engine reads the module before checking the request. A malformed
        # request stops before model preparation, so this approximates IR parse
        # time including the small cost of reporting the error.
        try:
            tellegen.solve(text, "{")
        except tellegen.TellegenInputError as exc:
            if exc.code == "REQUEST.MALFORMED":
                return
            raise
        raise RuntimeError("the engine accepted malformed JSON")

    # Warm the model and check the full response before starting the timer.
    expected = one_shot()
    if retained() != expected or retained() != expected:
        raise RuntimeError("repeated solves differ from a fresh solve")
    if demand:
        case.reset()
        if retained() != expected:
            raise RuntimeError("the same edit after reset changed the result")

    steps = [("parse probe", parse_probe), ("one-shot", one_shot), ("retained", retained)]
    samples = {name: [] for name, _ in steps}
    for _ in range(repeats):
        for name, run in steps:
            start = perf_counter_ns()
            run()
            samples[name].append((perf_counter_ns() - start) / 1e6)
        steps.reverse()

    scenario = f"bus {bus} {delta:+g} MW" if demand else "base"
    print(f"{path.name}  {formulation}  {scenario}  {len(text.encode())} bytes IR  {repeats} runs")
    for name, values in samples.items():
        print(f"{name:<14} {median(values):9.3f} ms median")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("case", type=Path)
    parser.add_argument("--formulation", choices=tellegen.formulations(), default="dcpf")
    parser.add_argument("--repeats", type=int, default=15)
    parser.add_argument("--demand", nargs=2, metavar=("BUS", "DELTA_MW"),
                        help="apply this demand edit on every solve")
    args = parser.parse_args()
    if args.repeats < 1:
        parser.error("--repeats must be positive")
    demand = None
    if args.demand:
        try:
            demand = args.demand[0], float(args.demand[1])
        except ValueError:
            parser.error("DELTA_MW must be a number")
    measure(args.case, args.formulation, args.repeats, demand)


if __name__ == "__main__":
    main()
