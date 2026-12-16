"""EPANET and WNTR reference runs for the water benchmark.

For each corpus network: EPANET 2.2 (WNTR's EpanetSimulator, the reference
engine) over the file's duration and at t = 0, and WNTR's own Newton
simulator (WNTRSimulator) where it runs. Writes one JSON line per run, in
the runner's schema, and each network's EPANET heads at t = 0 to
`<outdir>/<label>.t0_heads.json` for the runner's `--reference` check.

    python -I reference.py corpus.txt out/ [--only LABEL] [--skip-wntr]
        [--repeat N] [--wntr-timeout SECONDS]

EPANET's times are the median of N runs (default 1). Each EPANET record
counts the instants EPANET reported unbalanced (its trials ran out). A
WNTRSimulator run past the timeout (default 600 s) is recorded as stopped.

Needs wntr (pip install wntr). On macOS arm64, wntr's bundled
libepanet2.dylib may need an ad hoc signature (codesign -s - -f) in a
scratch environment.
"""

import json
import os
import re
import signal
import statistics
import sys
import tempfile
import time


def corpus(path):
    for line in open(path):
        line = line.strip()
        if not line or line.startswith("#"):
            continue
        label, file = line.split(None, 1)
        yield label, os.path.expanduser(os.path.expandvars(file.strip()))


class Timeout(Exception):
    pass


def unbalanced(prefix):
    """Instants EPANET's report calls unbalanced."""
    try:
        text = open(prefix + ".rpt", errors="replace").read()
    except OSError:
        return None
    return len(re.findall(r"System unbalanced at", text))


def epanet(wn, prefix, repeat):
    import wntr

    times = []
    for _ in range(repeat):
        t0 = time.perf_counter()
        r = wntr.sim.EpanetSimulator(wn).run_sim(file_prefix=prefix)
        times.append(time.perf_counter() - t0)
    return r, statistics.median(times), unbalanced(prefix)


def run(label, path, outdir, skip_wntr, repeat=1, wntr_timeout=600):
    import wntr

    records = []
    base = {"network": label, "engine": "epanet"}
    wn = wntr.network.WaterNetworkModel(path)
    size = {
        "nodes": wn.num_nodes,
        "links": wn.num_links,
        "pumps": wn.num_pumps,
        "valves": wn.num_valves,
        "tanks": wn.num_tanks,
    }
    duration = wn.options.time.duration
    with tempfile.TemporaryDirectory() as tmp:
        prefix = os.path.join(tmp, "run")
        # t = 0: one hydraulic solve.
        wn.options.time.duration = 0
        r, s, unb = epanet(wn, prefix, repeat)
        heads = r.node["head"].iloc[0]
        json.dump({k: float(v) for k, v in heads.items()}, open(os.path.join(outdir, f"{label}.t0_heads.json"), "w"))
        records.append({**base, "task": "snapshot", "ok": True, "seconds": s, "size": size,
                        "unbalanced_instants": unb})
        # The file's duration.
        wn.options.time.duration = duration
        r, s, unb = epanet(wn, prefix, repeat)
        records.append({**base, "task": "simulate", "ok": True, "seconds": s,
                        "instants": len(r.node["head"].index), "duration_h": duration / 3600,
                        "unbalanced_instants": unb})
    if not skip_wntr:
        base = {"network": label, "engine": "wntr"}
        def stop(*_):
            raise Timeout()

        signal.signal(signal.SIGALRM, stop)
        signal.alarm(int(wntr_timeout))
        t0 = time.perf_counter()
        try:
            wn = wntr.network.WaterNetworkModel(path)
            r = wntr.sim.WNTRSimulator(wn).run_sim()
            s = time.perf_counter() - t0
            records.append({**base, "task": "simulate", "ok": True, "seconds": s,
                            "instants": len(r.node["head"].index), "duration_h": duration / 3600})
        except Timeout:
            records.append({**base, "task": "simulate", "ok": False, "stopped_at_deadline": True,
                            "seconds": time.perf_counter() - t0})
        except Exception as e:  # WNTRSimulator does not cover every element
            records.append({**base, "task": "simulate", "ok": False, "error": str(e)[:200]})
        finally:
            signal.alarm(0)
    return records


def main():
    args = sys.argv[1:]
    only = args[args.index("--only") + 1] if "--only" in args else None
    skip_wntr = "--skip-wntr" in args
    repeat = int(args[args.index("--repeat") + 1]) if "--repeat" in args else 1
    wntr_timeout = float(args[args.index("--wntr-timeout") + 1]) if "--wntr-timeout" in args else 600
    corpus_path, outdir = args[0], args[1]
    os.makedirs(outdir, exist_ok=True)
    with open(os.path.join(outdir, "reference.jsonl"), "a") as out:
        for label, path in corpus(corpus_path):
            if only and label != only:
                continue
            try:
                records = run(label, path, outdir, skip_wntr, repeat, wntr_timeout)
            except Exception as e:
                records = [{"network": label, "engine": "epanet", "ok": False, "error": str(e)[:200]}]
            for rec in records:
                line = json.dumps(rec)
                out.write(line + "\n")
                out.flush()
                print(line, file=sys.stderr)


if __name__ == "__main__":
    main()
