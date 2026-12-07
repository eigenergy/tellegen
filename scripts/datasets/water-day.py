"""Precompute a 24 hour EPANET 2.2 run of a synthetic trunk water network for the web demo.

    python3 scripts/datasets/water-day.py texas   # writes apps/web/static/examples/texas/water/day.json
    python3 scripts/datasets/water-day.py uae     # writes apps/web/static/examples/uae/water/day.json

Needs Python 3.14 with wntr 1.5.0 (`uv venv --python 3.14 && uv pip install wntr==1.5.0`). On
Apple Silicon, re-sign wntr's bundled EPANET libraries first:
`codesign --force --sign - .venv/lib/python3.14/site-packages/wntr/epanet/Darwin/*.dylib`.

The script runs the network's .inp as it is (the baseline), then once for each candidate site
and added demand: a constant extra demand of 5,000, 10,000 and 20,000 m3/day at the site's
junction, standing for a data center's cooling water. Each run is EPANET 2.2's own extended
period simulation (hydraulics only), read at the hourly instants 0:00 to 23:00, with the
24:00 instant used only for the storage a run leaves drawn down.

Electricity, all in MW:
- a pump draws rho g q dh / eta, with q and dh from the run and eta the file's global pump
  efficiency (75 %, EPANET's default; an assumption);
- a plant draws its electricity per m3 (`kwh_per_m3`) times its output, the outflow of its
  reservoir node; where no public figure exists (Texas), `kwh_per_m3` is null and the plant
  counts pumping only.
Each pump and plant maps to the grid bus in the network's `*-power.json` (nearest bus rule
stated there).

Format of day.json (numbers rounded; arrays of 24 are hours 0 to 23; "mw" is megawatts):

{
  "format": "tellegen-water-day/1",
  "label": "Synthetic trunk network, not ...",        # show it with the numbers
  "network": "texas-water.inp", "inp_sha256": "...",
  "solver": "EPANET 2.2 via WNTR 1.5.0",
  "efficiency_percent": 75,
  "hours": [0, 1, ..., 23],
  "pumps":  [{"id", "station", "bus"}],                # every pump in the file
  "plants": [{"id", "name", "reservoir", "bus", "kwh_per_m3" (number or null)}],
  "baseline": RUN,
  "delivered_kwh_per_m3": {             # every delivery point in the power file
      "D-...": {"pumping", "production" (or null), "total"}},  # kWh per m3, long run
  "delivered_by_bus": {                 # the same total split by the grid bus of each pump and
      "D-...": {"<bus>": kWh per m3}},  # plant the water passes; added MW at bus b for a demand
                                        # of x m3/day at D: x / 24 * value / 1000
  "sites": [{
      "junction", "name", "bus", "lon", "lat",
      "added_m3_day": [5000, 10000, 20000],
      "runs": [RUN_SUMMARY, RUN_SUMMARY, RUN_SUMMARY],  # one per added_m3_day
      "marginal_kwh_per_m3": {   # same day, per hour, least-squares slope through 0 of added
                                 # electricity against added m3/h; small where storage covers it
          "pumping": [24], "production": [24] or null, "total": [24]},
      "storage_share": number                          # share of the added day's water that
  }],                                                  # came from storage at 24:00 (20,000 run)
  "notes": ["..."]
}

RUN = {
  "demand_m3_s": [24],                 # all junction demand, including any added demand
  "pressure_min_m": [24], "pressure_min_at": [24 junction ids],
  "pressure_max_m": [24],
  "tank_level_m": {"T-...": [24]},     # water depth above the tank bottom
  "pump_mw": {"P-...": [24]},
  "plant_mw": {"<plant id>": [24]},    # production electricity; absent where kwh_per_m3 is null
  "plant_output_m3_s": {"<plant id>": [24]},
  "bus_mw": {"<bus>": [24]},           # pumps and plants on each bus
  "total_mw": [24], "pumping_mw": [24],
  "flags": {"negative_pressures": n, "tanks_at_limit": [ids], "pumps_off_curve": [ids],
            "pumps_stopped": [ids]}
}
RUN_SUMMARY = RUN without "tank_level_m", "pump_mw", "plant_output_m3_s".
"""

import hashlib
import json
import sys
import tempfile
from pathlib import Path

import wntr

REPO = Path(__file__).resolve().parents[2]
G = 9.80665
RHO = 1000.0
ADDED = [5000, 10000, 20000]

NETWORKS = {
    "texas": {
        "dir": "apps/web/static/examples/texas/water",
        "inp": "texas-water.inp",
        "power": "texas-water-power.json",
        # One delivery point in each of five areas, across zones of different height: north
        # (Howard Lane), northwest (Jollyville, Four Points), east (East Austin) and south
        # (Davis Lane). Chosen to span the network, not from any data center plan.
        "sites": ["D-HOWARD-LANE", "D-JOLLYVILLE", "D-FOUR-POINTS", "D-EAST-AUSTIN", "D-DAVIS-LANE-1"],
    },
    "uae": {
        "dir": "apps/web/static/examples/uae/water",
        "inp": "uae-water.inp",
        "power": "uae-water-power.json",
        # Industrial and city delivery points in four regions: Mussafah and Al Wathba (Abu
        # Dhabi), Al Ain, Jebel Ali (Dubai) and Al Dhannah (Al Dhafra). Chosen to span the
        # network, not from any data center plan.
        "sites": ["D-MUSSAFAH", "D-WATHBA", "D-AL-AIN", "D-JEBEL-ALI", "D-DHANNAH"],
    },
}


def r(x, n=4):
    """Round to n significant figures (keeps the file small, loses nothing that matters)."""
    if x is None:
        return None
    x = float(x)
    return 0.0 if x == 0 else float(f"{x:.{n}g}")


def series(xs, n=4):
    return [r(x, n) for x in xs]


def run(wn):
    # EPANET's scratch files go to a temporary folder, not the working directory.
    with tempfile.TemporaryDirectory() as tmp:
        sim = wntr.sim.EpanetSimulator(wn)
        return sim.run_sim(file_prefix=str(Path(tmp) / "run"), version=2.2)


def analyse(wn, res, pumps_power, plants, efficiency):
    heads = res.node["head"]
    pressure = res.node["pressure"]
    flows = res.link["flowrate"]
    demand = res.node["demand"]
    hours = [h * 3600 for h in range(24)]
    junctions = wn.junction_name_list
    tanks = wn.tank_name_list
    out = {}
    out["demand_m3_s"] = series(demand.loc[hours, junctions].sum(axis=1))
    p = pressure.loc[hours, junctions]
    out["pressure_min_m"] = series(p.min(axis=1))
    out["pressure_min_at"] = list(p.idxmin(axis=1))
    out["pressure_max_m"] = series(p.max(axis=1))
    out["tank_level_m"] = {
        t: series(heads.loc[hours, t] - wn.get_node(t).elevation) for t in tanks
    }
    pump_mw = {}
    for pid in wn.pump_name_list:
        pump = wn.get_link(pid)
        q = flows.loc[hours, pid]
        dh = heads.loc[hours, pump.end_node_name] - heads.loc[hours, pump.start_node_name]
        pump_mw[pid] = [
            max(0.0, RHO * G * qq * hh / efficiency / 1e6) for qq, hh in zip(q, dh)
        ]
    plant_out = {}
    plant_mw = {}
    for pl in plants:
        o = [-x for x in demand.loc[hours, pl["reservoir"]]]
        plant_out[pl["id"]] = o
        if pl["kwh_per_m3"] is not None:
            plant_mw[pl["id"]] = [x * 3600 * pl["kwh_per_m3"] / 1000 for x in o]
    bus = {}
    for pid, mw in pump_mw.items():
        b = str(pumps_power[pid])
        bus[b] = [a + c for a, c in zip(bus.get(b, [0.0] * 24), mw)]
    for pl in plants:
        if pl["id"] in plant_mw:
            b = str(pl["bus"])
            bus[b] = [a + c for a, c in zip(bus.get(b, [0.0] * 24), plant_mw[pl["id"]])]
    pumping = [sum(mw[h] for mw in pump_mw.values()) for h in range(24)]
    production = [sum(mw[h] for mw in plant_mw.values()) for h in range(24)]
    out["pump_mw"] = {k: series(v) for k, v in pump_mw.items()}
    out["plant_mw"] = {k: series(v) for k, v in plant_mw.items()}
    out["plant_output_m3_s"] = {k: series(v) for k, v in plant_out.items()}
    out["bus_mw"] = {k: series(v) for k, v in sorted(bus.items(), key=lambda kv: int(kv[0]))}
    out["pumping_mw"] = series(pumping)
    out["total_mw"] = series([a + b for a, b in zip(pumping, production)])
    # Flags.
    neg = int((p < -1e-6).sum().sum())
    at_limit = []
    for t in tanks:
        tk = wn.get_node(t)
        lv = heads[t] - tk.elevation
        if lv.min() <= tk.min_level + 1e-3 or lv.max() >= tk.max_level - 1e-3:
            at_limit.append(t)
    off, stopped = [], []
    for pid in wn.pump_name_list:
        pump = wn.get_link(pid)
        status = res.link["status"].loc[hours, pid]
        if (status == 0).any():
            stopped.append(pid)
            continue
        pts = pump.get_pump_curve().points if pump.pump_type == "HEAD" else []
        if len(pts) == 1:
            ratio = flows.loc[hours, pid] / pts[0][0]
            if ratio.min() <= 0 or ratio.max() >= 2:
                off.append(pid)
    out["flags"] = {
        "negative_pressures": neg,
        "tanks_at_limit": at_limit,
        "pumps_off_curve": off,
        "pumps_stopped": stopped,
    }
    # Storage at 24:00, for the share of added water drawn from tanks.
    end = 24 * 3600
    volume = 0.0
    if end in heads.index:
        for t in tanks:
            tk = wn.get_node(t)
            area = 3.141592653589793 * tk.diameter**2 / 4
            volume += area * (heads.loc[end, t] - tk.elevation)
    return out, pumping, production, volume


def delivered_energy(wn, res, plants, efficiency, pumps_power):
    """Energy in each m3 delivered at each node, kWh/m3, on the day's mean flows.

    Over the day the tanks end about where they start, so the mean flows balance at every
    node, tanks included. Water leaving a plant carries the plant's electricity per m3
    (production); a pump adds rho g dh / eta on its mean flow-weighted head (pumping); a node's
    water is the flow-weighted mix of what flows into it. Pipes and valves add nothing.

    The same mix, kept apart by the grid bus of each pump and plant, gives `by_bus`: the
    kWh in each m3 at a node that each bus supplies; its values add up to the node's total.
    """
    hours = [h * 3600 for h in range(24)]
    flows = res.link["flowrate"].loc[hours]
    heads = res.node["head"].loc[hours]
    prod = {pl["reservoir"]: (pl["kwh_per_m3"] or 0.0) for pl in plants}
    inflow = {n: [] for n in wn.node_name_list}  # node -> [(upstream, mean q, added pump kWh/m3)]
    for lid in wn.link_name_list:
        link = wn.get_link(lid)
        a, b = link.start_node_name, link.end_node_name
        q = flows[lid]
        mean_q = float(q.mean())
        if abs(mean_q) < 1e-9:
            continue
        w = 0.0
        if lid in wn.pump_name_list and mean_q > 0:
            dh = heads[b] - heads[a]
            w = float((q * dh).sum() / q.sum()) * G / efficiency / 3600.0  # kWh/m3
        if mean_q > 0:
            inflow[b].append((a, mean_q, w, str(pumps_power.get(lid)) if w else None))
        else:
            inflow[a].append((b, -mean_q, 0.0, None))
    pumping = {n: 0.0 for n in wn.node_name_list}
    production = {n: prod.get(n, 0.0) for n in wn.node_name_list}
    by_bus = {n: {} for n in wn.node_name_list}
    for pl in plants:
        if pl["kwh_per_m3"]:
            by_bus[pl["reservoir"]] = {str(pl["bus"]): pl["kwh_per_m3"]}
    for _ in range(500):  # Gauss-Seidel on an acyclic or nearly acyclic graph
        change = 0.0
        for n, ins in inflow.items():
            if n in wn.reservoir_name_list or not ins:
                continue
            total = sum(q for _, q, _, _ in ins)
            p = sum(q * (pumping[u] + w) for u, q, w, _ in ins) / total
            d = sum(q * production[u] for u, q, _, _ in ins) / total
            mix = {}
            for u, q, w, bus in ins:
                for k, v in by_bus[u].items():
                    mix[k] = mix.get(k, 0.0) + q * v / total
                if bus:
                    mix[bus] = mix.get(bus, 0.0) + q * w / total
            change = max(change, abs(p - pumping[n]), abs(d - production[n]))
            pumping[n], production[n], by_bus[n] = p, d, mix
        if change < 1e-10:
            break
    return pumping, production, by_bus


def main():
    name = sys.argv[1]
    cfg = NETWORKS[name]
    folder = REPO / cfg["dir"]
    inp = folder / cfg["inp"]
    power = json.loads((folder / cfg["power"]).read_text())
    pumps_power = {p["pump"]: p["bus"] for p in power["pumps"]}
    if "plants" in power:  # Texas
        plants = [
            {"id": p["plant"], "name": p["name"], "reservoir": p["reservoir"], "bus": p["bus"], "kwh_per_m3": None}
            for p in power["plants"]
        ]
    else:  # UAE
        plants = [
            {"id": p["plant"], "name": p["name"], "reservoir": p["reservoir"], "bus": p["bus"], "kwh_per_m3": p["kwh_per_m3"]}
            for p in power["sources"]
            if p.get("plant")
        ]
    sites_meta = {j["junction"]: j for j in power["data_center_junctions"]}

    wn = wntr.network.WaterNetworkModel(str(inp))
    efficiency = (wn.options.energy.global_efficiency or 75.0) / 100.0
    base_res = run(wn)
    base, base_pump, base_prod, base_vol = analyse(wn, base_res, pumps_power, plants, efficiency)
    if base["flags"]["negative_pressures"] or base["flags"]["pumps_off_curve"]:
        print(f"warning: baseline flags {base['flags']}", file=sys.stderr)

    pump_e, prod_e, bus_e = delivered_energy(wn, base_res, plants, efficiency, pumps_power)
    has_prod = any(p["kwh_per_m3"] is not None for p in plants)
    delivered = {
        j: {
            "pumping": r(pump_e[j], 3),
            "production": r(prod_e[j], 3) if has_prod else None,
            "total": r(pump_e[j] + prod_e[j], 3),
        }
        for j in sites_meta
    }

    sites = []
    for jid in cfg["sites"]:
        meta = sites_meta[jid]
        runs, d_pump, d_prod = [], [], []
        vol20 = None
        for added in ADDED:
            w2 = wntr.network.WaterNetworkModel(str(inp))
            if "DC-FLAT" not in w2.pattern_name_list:
                w2.add_pattern("DC-FLAT", [1.0])
            w2.get_node(jid).add_demand(added / 86400.0, "DC-FLAT", category="data center")
            res = run(w2)
            out, pump, prod, vol = analyse(w2, res, pumps_power, plants, efficiency)
            for k in ("tank_level_m", "pump_mw", "plant_output_m3_s"):
                out.pop(k)
            out["added_m3_day"] = added
            runs.append(out)
            d_pump.append([a - b for a, b in zip(pump, base_pump)])
            d_prod.append([a - b for a, b in zip(prod, base_prod)])
            if added == ADDED[-1]:
                vol20 = vol
        # Least-squares slope through the origin of added kW against added m3/h, per hour.
        xs = [a / 24.0 for a in ADDED]
        sxx = sum(x * x for x in xs)

        def slope(deltas, h):
            return sum(x * d[h] * 1000 for x, d in zip(xs, deltas)) / sxx

        pumping = [slope(d_pump, h) for h in range(24)]
        production = [slope(d_prod, h) for h in range(24)] if has_prod else None
        total = [a + (b if production else 0.0) for a, b in zip(pumping, production or [0] * 24)]
        sites.append(
            {
                "junction": jid,
                "name": meta["name"],
                "bus": meta["bus"],
                "lon": meta["lon"],
                "lat": meta["lat"],
                "added_m3_day": ADDED,
                "runs": runs,
                "marginal_kwh_per_m3": {
                    "pumping": series(pumping, 3),
                    "production": series(production, 3) if production else None,
                    "total": series(total, 3),
                },
                "storage_share": r((base_vol - vol20) / ADDED[-1], 3) if vol20 is not None else None,
            }
        )

    notes = [
        "delivered_kwh_per_m3 is the energy in each m3 delivered at a delivery point over the day's mean flows: the electricity per m3 of the plants it comes from (production) plus the work of every pump on its way (pumping). It is the figure for a demand sustained over many days, which the pumps must eventually lift.",
        "Pumps run on the file's fixed single-point curves, as on the baseline day: an added demand is met partly by the pumps moving a little more water and partly from storage, which ends the day lower (storage_share). The marginal energy counts only what the pumps and plants delivered that day.",
        "The added demand is constant over the day (an assumption for a data center's cooling water).",
    ]
    if not any(p["kwh_per_m3"] is not None for p in plants):
        notes.append(
            "Treatment and raw water pumping are not modelled: no public per-plant electricity figure was found, so plants count pumping only."
        )
    day = {
        "format": "tellegen-water-day/1",
        "label": power["label"],
        "network": cfg["inp"],
        "inp_sha256": hashlib.sha256(inp.read_bytes()).hexdigest(),
        "solver": f"EPANET 2.2 via WNTR {wntr.__version__}",
        "efficiency_percent": r(efficiency * 100, 3),
        "hours": list(range(24)),
        "pumps": [
            {"id": p["pump"], "station": p.get("station"), "bus": p["bus"]} for p in power["pumps"]
        ],
        "plants": plants,
        "baseline": base,
        "delivered_kwh_per_m3": delivered,
        "delivered_by_bus": {
            j: {b: r(v, 3) for b, v in sorted(bus_e[j].items(), key=lambda kv: -kv[1]) if v >= 1e-4}
            for j in sites_meta
        },
        "sites": sites,
        "notes": notes,
    }
    target = folder / "day.json"
    target.write_text(json.dumps(day, separators=(",", ":")) + "\n")
    print(f"Wrote {target.relative_to(REPO)} ({target.stat().st_size // 1024} KB).")
    for s in sites:
        m = s["marginal_kwh_per_m3"]["total"]
        print(
            f"  {s['junction']:18s} delivered {delivered[s['junction']]['total']} kWh/m3, same-day marginal {min(m):.3f} to {max(m):.3f} kWh/m3, storage share {s['storage_share']}, flags {s['runs'][-1]['flags']}"
        )


if __name__ == "__main__":
    main()
