"""Tables from the water benchmark's JSON lines.

    python3 summarize.py results.jsonl [reference.jsonl]

Prints, per task, a Markdown table of networks by configuration: seconds
and iterations (or instants), `stop` where the deadline stopped a run and
`fail` where it failed. With the reference file, EPANET's and WNTR's
seconds join the simulate table.
"""

import json
import sys
from collections import defaultdict


def load(path):
    return [json.loads(line) for line in open(path) if line.strip()]


def cell(r):
    if not r.get("ok"):
        return "stop" if r.get("stopped_at_deadline") else "fail"
    s = r.get("seconds", 0)
    n = r.get("iterations", r.get("instants"))
    t = f"{s:.3f} s" if s < 10 else f"{s:.1f} s"
    return f"{t} ({n})" if n is not None else t


def main():
    rows = load(sys.argv[1])
    ref = load(sys.argv[2]) if len(sys.argv) > 2 else []
    by_task = defaultdict(lambda: defaultdict(dict))
    configs = defaultdict(list)
    for r in rows:
        task, net, cfg = r.get("task"), r["network"], r.get("config", "default")
        if task == "read":
            continue
        by_task[task][net][cfg] = r
        if cfg not in configs[task]:
            configs[task].append(cfg)
    for r in ref:
        if r.get("task") == "simulate":
            by_task["simulate"][r["network"]][r["engine"]] = r
            if r["engine"] not in configs["simulate"]:
                configs["simulate"].append(r["engine"])
    for task in ["content", "nc", "ncd", "simulate", "schedule"]:
        if task not in by_task:
            continue
        cols = configs[task]
        print(f"\n### {task}\n")
        print("| network | " + " | ".join(cols) + " |")
        print("|---|" + "---|" * len(cols))
        for net, cfgs in by_task[task].items():
            print(f"| {net} | " + " | ".join(cell(cfgs[c]) if c in cfgs else "" for c in cols) + " |")


if __name__ == "__main__":
    main()
