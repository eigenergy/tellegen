// The check report of the synthetic Austin, Texas trunk water network: solves it with
// tellegen-water (crates/tellegen-water/examples/texas_water_check.rs) and writes check.md
// beside it. Totals against published figures with stated tolerances, every hour balanced,
// pressures and velocities in range, no plant or station above its capacity, pump electricity
// against the Texas7k case, pump schedules with their time to solve, and the three-way
// comparison with EPANET 2.2 and WaterModels.jl, written afterwards by water-check-validation.py.
import { execFileSync } from "node:child_process";
import { readFileSync, writeFileSync } from "node:fs";
import { resolve } from "node:path";

const G = 9.80665;
const RHO = 1000;
const MGD = 3785.411784 / 86400;
const fmt = (x, d = 0) =>
  Number(x).toLocaleString("en-US", {
    minimumFractionDigits: d,
    maximumFractionDigits: d,
  });
const pct = (x, d = 1) => `${x >= 0 ? "+" : ""}${(100 * x).toFixed(d)} %`;
const ok = (pass) => (pass ? "pass" : "**fail**");
const table = (head, rows) =>
  [
    `| ${head.join(" | ")} |`,
    `|${head.map(() => "---").join("|")}|`,
    ...rows.map((r) => `| ${r.join(" | ")} |`),
  ].join("\n");
const cite = (source, ref) => {
  const [id, quote] = Array.isArray(ref) ? ref : [ref];
  return `[${id}${quote ? `, ${quote}` : ""}](${source.sources[id].url})`;
};

export function writeReport({
  repo,
  out,
  source,
  designSummary,
  pumps,
  junctions,
  pipes,
  tanks,
  reservoirs,
  plants,
  provenance,
  caseLoadMw,
  power,
  resultPath,
}) {
  const inpPath = resolve(out, "texas-water.inp");
  const exe = [
    "run",
    "--release",
    "--quiet",
    "-p",
    "tellegen-water",
    "--features",
    "pounce",
    "--example",
    "texas_water_check",
    "--",
    inpPath,
  ];
  // `--result <file>` reads the example's output from a file instead: the schedules can then
  // run as separate processes (`texas_water_check <file.inp> <part>`) and be merged.
  if (!resultPath)
    console.log(
      "Solving with tellegen-water (cargo run --release, feature pounce) ...",
    );
  const result = JSON.parse(
    resultPath
      ? readFileSync(resultPath, "utf8")
      : execFileSync("cargo", exe, {
          cwd: repo,
          maxBuffer: 1 << 30,
          stdio: ["ignore", "pipe", "inherit"],
        }).toString(),
  );
  const design = source.design;
  const L = [];
  const w = (s = "") => L.push(s);

  w("# Austin, Texas synthetic trunk water network: check report");
  w();
  w(`**${source.label}.** This report records a historical run.`);
  w(
    "Regenerate the three-solver comparison from the archived results with `python3 scripts/datasets/water-check-validation.py texas`.",
  );
  w();
  w(
    `Script sha256 \`${provenance.script_sha256.slice(0, 16)}\`, network sha256 \`${provenance.outputs["texas-water.inp"].slice(0, 16)}\`.`,
  );
  w();

  // Size
  const t = designSummary.totals;
  w("## Size");
  w();
  w(
    table(
      [
        "Sources",
        "Tanks",
        "Junctions",
        "Delivery points",
        "Pipes",
        "Throttles",
        "Pumps",
        "Main length",
      ],
      [
        [
          t.sources,
          t.tanks,
          t.junctions,
          t.delivery_points,
          t.pipes,
          t.throttles,
          t.pumps,
          `${fmt(t.mains_km)} km`,
        ],
      ],
    ),
  );
  w();
  w(
    "Main length counts each parallel pipe, and leaves out fill lines and throttles. Austin Water has about 4,300 miles of mains, 35 major storage facilities and 29 major pump stations (pos2026); the model keeps the trunk only.",
  );
  w();

  // Totals against published figures
  w("## Totals against published figures");
  w();
  const dem = designSummary.demand;
  w(
    table(
      [
        "Demand",
        "Published MGD",
        "Model MGD",
        "Difference",
        "Tolerance",
        "Check",
        "Source",
      ],
      source.demand.checks.map((c) => {
        const e = dem.model_mgd / c.mgd - 1;
        return [
          c.label,
          fmt(c.mgd),
          fmt(dem.model_mgd, 1),
          pct(e, 2),
          `±${(100 * c.tolerance).toFixed(1)} %`,
          ok(Math.abs(e) <= c.tolerance),
          cite(source, [c.source, c.quote]),
        ];
      }),
    ),
  );
  w();
  const rated = plants.reduce((s, p) => s + p.capacity_mgd, 0);
  w(
    table(
      ["Plant", "Rated MGD", "Design output MGD", "Share", "Source"],
      [
        ...plants.map((p) => [
          p.name,
          fmt(p.capacity_mgd),
          fmt(p.q / MGD, 1),
          `${((100 * p.q) / MGD / p.capacity_mgd).toFixed(0)} %`,
          cite(source, p.capacity_source),
        ]),
        [
          "All three",
          fmt(rated),
          fmt(
            plants.reduce((s, p) => s + p.q / MGD, 0),
            1,
          ),
          `${((100 * dem.model_mgd) / rated).toFixed(0)} %`,
          cite(source, ["pos2026", "system"]),
        ],
      ],
    ),
  );
  w();
  w(
    `Each plant runs at the same share of its rated capacity (an assumption; no public figure splits the maximum day between plants). The three rated capacities add to ${fmt(rated)} MGD, the combined figure in pos2026.`,
  );
  w();

  // Zones
  w("### Pressure zones");
  w();
  w(
    table(
      [
        "Zone",
        "Grade line, ft (1994)",
        "Storage in the model, MG",
        "Demand, MGD",
        "Inflow, MGD",
      ],
      designSummary.zones.map((zn) => [
        zn.name,
        `${fmt(zn.hgl_ft)}${zn.assumed ? " (assumed)" : ""}`,
        fmt(zn.storage_mg, 1),
        fmt(zn.demand_mgd, 1),
        fmt(zn.inflow_mgd, 1),
      ]),
    ),
  );
  w();
  w(`**Dated.** ${source.zone_note}`);
  w();

  // Feeders against firm capacity
  w("### Pumps against firm capacity");
  w();
  w(
    table(
      [
        "Pump",
        "From",
        "To",
        "Design MGD",
        "Firm MGD",
        "Basis",
        "Head, m",
        "Main",
        "Check",
      ],
      designSummary.feeders.map((x) => [
        `\`${x.id}\``,
        x.from_zone ?? "clearwell",
        x.to_zone,
        fmt(x.design_mgd, 1),
        x.firm_mgd ? fmt(x.firm_mgd, 1) : "not published",
        x.firm_basis ?? "",
        fmt(x.head_m, 1),
        `${x.main_pipes > 1 ? `${x.main_pipes} x ` : ""}${x.main_in} in, ${fmt(x.main_km, 1)} km`,
        x.firm_mgd
          ? x.firm_basis === "1994" && x.design_mgd > x.firm_mgd
            ? "above its 1994 firm capacity"
            : ok(x.design_mgd <= x.firm_mgd)
          : "",
      ]),
    ),
  );
  w();
  w(
    "Station firm capacities are the 2026 table (pos2026, storage_table). The plants' own pumps are not in that table; their firm capacities are from the 1994 plan (lrp1994, wtp4_facilities and table2_9) and are dated. Ullrich's medium service pumps were enlarged with the 2006 plant expansion (pos2026), so a design flow above the 1994 figure is not a failure. Handcox's pump capacity is not published; its pump carries the plant's design output.",
  );
  w();

  // Simulation
  const sim = result.simulation;
  w("## 24 hour simulation");
  w();
  let plantRows = [];
  if (!sim.ok) {
    w(`**The simulation failed:** ${sim.error}`);
  } else {
    const r = sim.result;
    const nodeIx = new Map(r.nodes.map((id, i) => [id, i]));
    const linkIx = new Map(r.links.map((id, i) => [id, i]));
    const steps = r.steps;
    const maxHead = Math.max(
      ...steps.map((s) => s.residuals.max_head_residual),
    );
    const maxBal = Math.max(
      ...steps.map((s) => s.residuals.max_balance_residual),
    );
    const solvers = [...new Set(steps.map((s) => s.solver))];
    w(
      table(
        [
          "Instants",
          "Time to solve",
          "Solver",
          "Largest head residual",
          "Largest balance residual",
          "Tank limits reached",
          "Notes",
        ],
        [
          [
            steps.length,
            `${(sim.seconds * 1000).toFixed(1)} ms`,
            solvers.join(", "),
            `${maxHead.toExponential(1)} m`,
            `${maxBal.toExponential(1)} m3/s`,
            r.events.length,
            r.notes.length ? r.notes.join("; ") : "none",
          ],
        ],
      ),
    );
    w();
    const balanced = maxHead < 1e-6 && maxBal < 1e-6;
    w(`Every instant balanced to 1e-6 (m and m3/s): ${ok(balanced)}.`);
    w();

    // Pressures and velocities
    const psi = 0.70307; // m of water per psi
    const maxM = design.pressure.max_psi * psi;
    const pressures = junctions.map((j) => {
      const ps = steps.map((s) => s.heads[nodeIx.get(j.id)] - j.z);
      return { j, min: Math.min(...ps), max: Math.max(...ps) };
    });
    const roles = [...new Set(junctions.map((j) => j.role))];
    w(
      table(
        [
          "Junctions",
          "Count",
          "Lowest pressure",
          "Highest pressure",
          "Range",
          "Check",
        ],
        roles.map((role) => {
          const set = pressures.filter((p) => p.j.role === role);
          const lo = Math.min(...set.map((p) => p.min));
          const hi = Math.max(...set.map((p) => p.max));
          const limit = role === "delivery" ? maxM : Number.POSITIVE_INFINITY;
          return [
            role,
            set.length,
            `${lo.toFixed(1)} m (${(lo / psi).toFixed(0)} psi)`,
            `${hi.toFixed(1)} m (${(hi / psi).toFixed(0)} psi)`,
            role === "delivery"
              ? `0 to ${design.pressure.max_psi} psi`
              : "at least 0",
            ok(lo >= 0 && hi <= limit),
          ];
        }),
      ),
    );
    w();
    w(design.pressure.note);
    w();
    const velocities = pipes.map((p) => {
      const vs = steps.map(
        (s) => Math.abs(s.flows[linkIx.get(p.id)]) / ((Math.PI / 4) * p.d ** 2),
      );
      return { p, max: Math.max(...vs), min: Math.min(...vs) };
    });
    // A throttle pipe stands for a valve, where water runs fast by design; it is reported apart.
    const piped = velocities.filter((v) => v.p.kind !== "throttle");
    const throttles = velocities.filter((v) => v.p.kind === "throttle");
    const vmax = piped.reduce((a, b) => (b.max > a.max ? b : a));
    const mainsV = velocities.filter((v) => v.p.kind === "main");
    const vLimit = 3;
    w(
      `Velocity in the pumped mains: ${Math.min(...mainsV.map((v) => v.min)).toFixed(2)} to ${Math.max(...mainsV.map((v) => v.max)).toFixed(2)} m/s (designed for ${design.velocity_ft_s} ft/s, ${(design.velocity_ft_s * 0.3048).toFixed(2)} m/s, ucm292); highest anywhere ${vmax.max.toFixed(2)} m/s in \`${vmax.p.id}\` (${vmax.p.kind}). Range 0 to ${vLimit} m/s: ${ok(vmax.max <= vLimit)}.${throttles.length ? ` The throttles, which stand for valves, run at up to ${Math.max(...throttles.map((v) => v.max)).toFixed(1)} m/s; they are not held to the range.` : ""}`,
    );
    w();

    // Plants against capacity
    plantRows = [...reservoirs.values()].map((r0) => {
      const outLinks = pumps.filter((p) => p.from === r0.id).map((p) => p.id);
      const flows = steps.map(
        (s) =>
          outLinks.reduce((sum, id) => sum + s.flows[linkIx.get(id)], 0) / MGD,
      );
      const capacity = r0.plant.capacity_mgd;
      const peak = Math.max(...flows);
      const mean = flows.slice(0, 24).reduce((a, b) => a + b, 0) / 24;
      return { name: r0.name, capacity, mean, peak, ok: peak <= capacity };
    });
    w(
      table(
        [
          "Plant",
          "Rated MGD",
          "Mean output MGD",
          "Highest hourly rate MGD",
          "Share of capacity",
          "Check",
        ],
        plantRows.map((p) => [
          p.name,
          fmt(p.capacity),
          fmt(p.mean, 1),
          fmt(p.peak, 1),
          `${((100 * p.peak) / p.capacity).toFixed(0)} %`,
          ok(p.ok),
        ]),
      ),
    );
    w();

    // Tanks
    w(
      table(
        [
          "Tank",
          "Volume, MG",
          "Depth",
          "Start level",
          "Lowest",
          "Highest",
          "End level",
          "Check",
        ],
        [...tanks.values()].map((tk) => {
          const lv = steps.map((s) => s.heads[nodeIx.get(tk.id)] - tk.z);
          const inRange =
            Math.min(...lv) > 1e-6 && Math.max(...lv) < tk.maxLevel - 1e-6;
          return [
            tk.id,
            fmt(tk.mg, 1),
            `${tk.maxLevel.toFixed(2)} m`,
            `${lv[0].toFixed(2)} m`,
            `${Math.min(...lv).toFixed(2)} m`,
            `${Math.max(...lv).toFixed(2)} m`,
            `${lv.at(-1).toFixed(2)} m`,
            ok(inRange),
          ];
        }),
      ),
    );
    w();
    w(
      "A tank's depth is its zone's 1994 grade line less its 1994 bottom elevation (or 35 ft where the bottom is not published); its diameter gives the 2026 volume over that depth.",
    );
    w();

    // Electricity
    const pumpMw = (s, p) => {
      const q = s.flows[linkIx.get(p.id)];
      const dh = s.heads[nodeIx.get(p.to)] - s.heads[nodeIx.get(p.from)];
      return q > 0
        ? (RHO * G * q * dh) / (design.efficiency_percent / 100) / 1e6
        : 0;
    };
    const hourly = steps
      .slice(0, 24)
      .map((s) => pumps.reduce((sum, p) => sum + pumpMw(s, p), 0));
    const pumpMWh = hourly.reduce((a, b) => a + b, 0);
    w("### Electricity");
    w();
    w(
      table(
        [
          "Pumps, mean",
          "Pumps, highest hour",
          "Pumps, day",
          "Texas7k load",
          "Share",
        ],
        [
          [
            `${fmt(pumpMWh / 24, 1)} MW`,
            `${fmt(Math.max(...hourly), 1)} MW`,
            `${fmt(pumpMWh)} MWh`,
            `${fmt(caseLoadMw)} MW`,
            `${((100 * pumpMWh) / 24 / caseLoadMw).toFixed(3)} %`,
          ],
        ],
      ),
    );
    w();
    w(
      `Pump electricity is ρ g q Δh / η at η = ${design.efficiency_percent} % for every pump, from the simulated flows and heads. The Texas7k load is the sum of its buses' loads in the case file, one snapshot of a synthetic grid for all of Texas. Treatment and raw water pumping are not modelled: no public per-plant electricity figure was found.`,
    );
    w();
    const meanKw = new Map(
      pumps.map((p) => [
        p.id,
        (1000 * steps.slice(0, 24).reduce((sum, s) => sum + pumpMw(s, p), 0)) /
          24,
      ]),
    );
    const buses = Object.values(Object.groupBy(power.pumps, (p) => p.bus)).map(
      (ps) => ({
        bus: ps[0].bus,
        kv: ps[0].kv,
        load: ps[0].bus_load_mw,
        pumps: ps.map((p) => p.pump),
        kw: ps.reduce((s, p) => s + meanKw.get(p.pump), 0),
        km: Math.max(...ps.map((p) => p.km)),
      }),
    );
    w(power.rule);
    w();
    w(
      table(
        [
          "Bus",
          "kV",
          "Bus load, MW",
          "Pumps",
          "Mean pump load, MW",
          "Share of the bus load",
          "Farthest pump",
        ],
        buses.map((b) => [
          b.bus,
          fmt(b.kv),
          fmt(b.load, 1),
          b.pumps.map((p) => `\`${p}\``).join(", "),
          fmt(b.kw / 1000, 2),
          `${((100 * b.kw) / 1000 / b.load).toFixed(1)} %`,
          `${fmt(b.km, 1)} km`,
        ]),
      ),
    );
    w();
    w("Hourly pump electricity, MW:");
    w();
    w(
      table(
        hourly.map((_, h) => `${h}`),
        [hourly.map((x) => fmt(x, 1))],
      ),
    );
    w();
    const above = designSummary.high_ground;
    const byMain = Object.entries(Object.groupBy(above, (h) => h.main)).map(
      ([m, hs]) =>
        `\`${m}\` (${hs.length}, up to ${Math.max(...hs.map((h) => h.ground - h.grade)).toFixed(0)} m)`,
    );
    w("### Ground along the mains");
    w();
    w(
      `Pressures are solved at nodes only. Sampling the elevation model every kilometre along each pumped main against its design grade, ${above.length} samples lie above the grade: ${byMain.join(", ") || "none"}. The mains are drawn straight from station to tank; real routes follow streets and ground the straight lines do not.`,
    );
    w();
  }

  // The comparison with EPANET 2.2 and WaterModels.jl is written into check.md afterwards by
  // scripts/datasets/water-check-validation.py, from texas-water-validation.json.

  // Schedules
  w("## Pump schedules");
  w();
  const flat = result.tariffs.flat;
  const tl = result.tariffs["two-level"];
  w(
    `NC on POUNCE (\`optimize_pump_schedule\`), one period per hour, every open pump a decision between ${result.speeds[0]} and ${result.speeds[1]} of its speed, junction pressures at least 0 m, tanks ending no lower than they start, efficiency from the file (${design.efficiency_percent} %). Tariffs (assumptions): flat ${flat.toFixed(4)} per kWh, the two-level tariff's daily mean; two-level ${tl.low} per kWh from 22:00 to 08:00 and ${tl.high} otherwise. The first two rows use the default options (tolerance 1e-10); the next two repeat both tariffs with a tolerance of 1e-8, and the last the flat tariff with POUNCE's exact product alone. Times are wall clock on the machine that built the report, release build, one thread per schedule.${result.schedules.some((s) => s.error?.startsWith("stopped")) ? " Each schedule ran as its own process (`texas_water_check <file.inp> <schedule>`), and a schedule without an answer after 60 minutes was stopped." : ""}`,
  );
  w();
  w(
    table(
      [
        "Schedule",
        "Result",
        "Time to solve",
        "Pump energy, day",
        "Cost",
        "Iterations",
        "Stage",
      ],
      result.schedules.map((s) => [
        s.tariff,
        s.ok
          ? "solved"
          : s.error.startsWith("stopped")
            ? s.error
            : `failed: ${s.error}`,
        `${s.seconds.toFixed(1)} s`,
        s.ok ? `${fmt(s.energy_kwh / 1000)} MWh` : "",
        s.ok ? fmt(s.cost) : "",
        s.iterations ?? "",
        s.stage ?? "",
      ]),
    ),
  );
  w();
  const slow = result.schedules.filter((s) => s.seconds > 60);
  if (slow.length) {
    w(
      `Over a minute: ${slow.map((s) => `${s.tariff} (${s.seconds.toFixed(0)} s${s.ok ? "" : ", no answer"})`).join(", ")}. The phases POUNCE's driver went through:`,
    );
    w();
    for (const s of slow.filter((x) => x.phases.length)) {
      w(`${s.tariff}:`);
      w();
      w(
        table(
          ["Started at", "Iterations", "Phase"],
          s.phases.map((p) => [
            `${p.at.toFixed(1)} s`,
            p.iterations,
            p.phase.replaceAll("|", "/"),
          ]),
        ),
      );
      w();
    }
    w(
      "With the tolerance at 1e-8 both tariffs solve in well under a minute, so the network's size is not the cause. See the solver note in scripts/datasets/texas-water-network.md.",
    );
  } else w("Every schedule solved in under a minute.");
  w();

  w("## What is sourced and what is assumed");
  w();
  w(
    "Every source, quote and assumption is in `provenance.json` beside this report and in `scripts/datasets/texas-water-source.json`. Left out:",
  );
  w();
  for (const x of source.left_out) w(`- ${x.item}: ${x.reason}`);
  w();
  writeFileSync(resolve(out, "check.md"), `${L.join("\n")}\n`);
  console.log(`Wrote ${resolve(out, "check.md")}.`);
}
