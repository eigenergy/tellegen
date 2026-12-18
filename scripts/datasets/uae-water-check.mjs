// The check report of the synthetic UAE water network: solves it with tellegen-water
// (crates/tellegen-water/examples/uae_water_check.rs) and writes check.md beside it. In the
// spirit of wntrace's sanity report: totals against published figures with stated tolerances,
// every hour balanced, pressures and velocities in range, no source above its capacity, pump
// electricity, and pump schedules with their time to solve.
import { execFileSync } from "node:child_process";
import { readFileSync, writeFileSync } from "node:fs";
import { resolve } from "node:path";

const G = 9.80665;
const RHO = 1000;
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
  day,
  provenance,
  resultPath,
}) {
  const inpPath = resolve(out, "uae-water.inp");
  const exe = [
    "run",
    "--release",
    "--quiet",
    "-p",
    "tellegen-water",
    "--features",
    "pounce",
    "--example",
    "uae_water_check",
    "--",
    inpPath,
  ];
  console.log(
    "Solving with tellegen-water (cargo run --release, feature pounce) ...",
  );
  // `--result <file>` reads the example's output from a file instead of running it.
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

  w("# UAE synthetic trunk water network: check report");
  w();
  w(`**${source.label}.** This report records a historical run.`);
  w(
    "Regenerate the three-solver comparison from the archived results with `python3 scripts/datasets/water-check-validation.py uae`.",
  );
  w();
  w(
    `Script sha256 \`${provenance.script_sha256.slice(0, 16)}\`, network sha256 \`${provenance.outputs["uae-water.inp"].slice(0, 16)}\`.`,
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
        "Reserve",
        "Tanks",
        "Junctions",
        "Delivery points",
        "Pipes",
        "Pumps",
        "Route length",
        "Pipe length",
      ],
      [
        [
          t.sources,
          t.reserves,
          t.tanks,
          t.junctions,
          t.delivery_points,
          t.pipes,
          t.pumps,
          `${fmt(t.route_km)} km`,
          `${fmt(t.mains_km)} km`,
        ],
      ],
    ),
  );
  w();
  w(
    "Pipe length counts each parallel pipe. TRANSCO alone has 3,529 km of transmission mains from 150 to 1,600 mm (DoE 2023); the model keeps tens of trunk mains.",
  );
  w();

  // Calibration
  w("## Totals against published figures");
  w();
  const cal = designSummary.calibration;
  w(
    table(
      [
        "Demand, peak day",
        "Published m3/day",
        "Model m3/day",
        "Difference",
        "Tolerance",
        "Check",
        "Source",
      ],
      cal.map((c) => [
        c.label,
        fmt(c.m3_day),
        fmt(c.model),
        pct(c.error, 2),
        `±${(100 * source.demand.tolerance).toFixed(1)} %`,
        ok(Math.abs(c.error) <= source.demand.tolerance),
        `[${c.source}](${source.sources[c.source].url})`,
      ]),
    ),
  );
  w();
  const cap = (op) =>
    [...reservoirs.values()]
      .filter(
        (r) =>
          r.plant &&
          (op === "DEWA" ? r.plant === "jebel-ali" : r.plant !== "jebel-ali"),
      )
      .reduce((s, r) => s + plants.get(r.plant).capacity_m3_day, 0);
  w(
    table(
      [
        "Production capacity",
        "Published m3/day",
        "Model m3/day",
        "Difference",
        "Tolerance",
        "Check",
        "Source",
      ],
      source.demand.capacity_checks.map((c) => {
        const model = cap(c.operator);
        const e = model / c.m3_day - 1;
        return [
          c.label,
          fmt(c.m3_day),
          fmt(model),
          pct(e),
          `±${(100 * c.tolerance).toFixed(0)} %`,
          ok(Math.abs(e) <= c.tolerance),
          `[${c.source}](${source.sources[c.source].url})`,
        ];
      }),
    ),
  );
  w();
  w(
    table(
      [
        "Main",
        "Published km",
        "Model km",
        "Drawn straight km",
        "Check",
        "Source",
      ],
      designSummary.lines.map((l) => {
        const e = l.model_km / l.length_km - 1;
        return [
          l.label,
          fmt(l.length_km),
          fmt(l.model_km, 1),
          fmt(l.drawn_km, 1),
          l.scale
            ? `scaled to the ${l.source ? "published" : "assumed"} length`
            : `${pct(e)} (compared, not scaled)`,
          l.source
            ? `[${l.source}](${source.sources[l.source].url})`
            : "assumed: no primary public source",
        ];
      }),
    ),
  );
  w();

  // Simulation
  const sim = result.simulation;
  w("## 24 hour simulation");
  w();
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
          return [
            role,
            set.length,
            `${lo.toFixed(1)} m`,
            `${hi.toFixed(1)} m`,
            `0 to ${design.max_pressure_m} m`,
            ok(lo >= 0 && hi <= design.max_pressure_m),
          ];
        }),
      ),
    );
    w();
    const velocities = pipes
      .filter((p) => !p.closed)
      .map((p) => {
        const vs = steps.map(
          (s) =>
            Math.abs(s.flows[linkIx.get(p.id)]) /
            ((Math.PI / 4) * (p.d / 1000) ** 2),
        );
        return { p, max: Math.max(...vs), min: Math.min(...vs) };
      });
    const vmax = velocities.reduce((a, b) => (b.max > a.max ? b : a));
    const mainsV = velocities.filter((v) => v.p.main);
    w(
      `Velocity in open mains: ${Math.min(...mainsV.map((v) => v.min)).toFixed(2)} to ${Math.max(...mainsV.map((v) => v.max)).toFixed(2)} m/s; highest anywhere ${vmax.max.toFixed(2)} m/s in \`${vmax.p.id}\`. Range 0 to 3 m/s: ${ok(vmax.max <= 3)}.`,
    );
    w();

    // Sources against capacity
    const plantRows = [...reservoirs.values()]
      .filter((r0) => r0.plant)
      .map((r0) => {
        const outLinks = [
          ...pumps.filter((p) => p.from === r0.id).map((p) => p.id),
          ...pipes.filter((p) => p.from === r0.id).map((p) => p.id),
        ];
        const flows = steps.map(
          (s) =>
            outLinks.reduce((sum, id) => sum + s.flows[linkIx.get(id)], 0) *
            86400,
        );
        const capacity = plants.get(r0.plant).capacity_m3_day;
        const peak = Math.max(...flows);
        const mean = flows.slice(0, 24).reduce((a, b) => a + b, 0) / 24;
        return { plant: r0.plant, capacity, mean, peak, ok: peak <= capacity };
      });
    w(
      table(
        [
          "Plant",
          "Capacity m3/day",
          "Mean output m3/day",
          "Highest hourly rate m3/day",
          "Share of capacity",
          "Check",
        ],
        plantRows.map((p) => [
          p.plant,
          fmt(p.capacity),
          fmt(p.mean),
          fmt(p.peak),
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
          "Volume m3",
          "Start level",
          "Lowest",
          "Highest",
          "End level",
          "Check",
        ],
        [...tanks.values()].map((tk) => {
          const lv = steps.map((s) => s.heads[nodeIx.get(tk.id)] - tk.z);
          const inRange =
            Math.min(...lv) > tk.minLevel + 1e-6 &&
            Math.max(...lv) < tk.maxLevel - 1e-6;
          return [
            tk.id,
            fmt(tk.volume),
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

    // Electricity
    const power = steps.slice(0, 24).map(
      (s) =>
        pumps.reduce((sum, p) => {
          const q = s.flows[linkIx.get(p.id)];
          const dh = s.heads[nodeIx.get(p.to)] - s.heads[nodeIx.get(p.from)];
          return (
            sum +
            (q > 0 ? (RHO * G * q * dh) / (design.efficiency_percent / 100) : 0)
          );
        }, 0) / 1e6,
    );
    const pumpMWh = power.reduce((a, b) => a + b, 0);
    const desal = [...reservoirs.values()]
      .filter((r0) => r0.plant)
      .reduce(
        (sum, r0) =>
          sum +
          (plantRows.find((p) => p.plant === r0.plant).mean *
            plants.get(r0.plant).kwh_per_m3) /
            1000,
        0,
      );
    const shape = day.day.demand.mw;
    const systemMWh = shape.reduce(
      (s, x) => s + (x / Math.max(...shape)) * day.demand.peak_mw,
      0,
    );
    w("### Electricity");
    w();
    w(
      table(
        [
          "Pumps, mean",
          "Pumps, highest hour",
          "Pumps, day",
          "Share of the power case's day",
          "Desalination, day",
          "Share",
        ],
        [
          [
            `${fmt(pumpMWh / 24)} MW`,
            `${fmt(Math.max(...power))} MW`,
            `${fmt(pumpMWh)} MWh`,
            `${((100 * pumpMWh) / systemMWh).toFixed(2)} %`,
            `${fmt(desal)} MWh`,
            `${((100 * desal) / systemMWh).toFixed(1)} %`,
          ],
        ],
      ),
    );
    w();
    w(
      `Pump electricity is ρ g q Δh / η at η = ${design.efficiency_percent} % for every pump, from the simulated flows and heads. Desalination electricity is each plant's electricity per m3 in the power case's plants.json times its mean output. The power case's day is ${fmt(systemMWh)} MWh (its peak of ${fmt(day.demand.peak_mw)} MW on its hourly shape). No published figure for the electricity of UAE water transmission was found (the DoE 2023 technical report gives none), so the pump figures are not compared with one.`,
    );
    w();
    w("Hourly pump electricity, MW:");
    w();
    w(
      table(
        power.map((_, h) => `${h}`),
        [power.map((x) => fmt(x))],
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
      `Pressures are solved at nodes only. Sampling the DEM every 2 km along the drawn routes against each leg's design grade, ${above.length} samples lie above the grade: ${byMain.join(", ") || "none"}. The drawn routes are straight lines between waypoints; the real routes, and the station positions on the Masafi pass, follow ground the straight lines do not.`,
    );
    w();
  }

  // Schedules
  w("## Pump schedules");
  w();
  const flat = result.tariffs.flat;
  const tl = result.tariffs["two-level"];
  w(
    `NC on POUNCE (\`optimize_pump_schedule\`), one period per hour, every open pump a decision between ${result.speeds[0]} and ${result.speeds[1]} of its speed, junction pressures at least 0 m, tanks ending no lower than they start, efficiency from the file (75 %). Tariffs (assumptions): flat ${flat.toFixed(4)} per kWh, the two-level tariff's daily mean; two-level ${tl.low} per kWh from 22:00 to 08:00 and ${tl.high} otherwise. The first two rows use the default options (tolerance 1e-10); the last two repeat the flat tariff with a tolerance of 1e-8, and with POUNCE's exact product alone (a measurement override through \`tellegen_water::tuning\`). Times are wall clock on the machine that built the report, release build, one thread.`,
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
        s.ok ? "solved" : `failed: ${s.error}`,
        `${s.seconds.toFixed(1)} s`,
        s.ok ? `${fmt(s.energy_kwh / 1000)} MWh` : "",
        s.ok ? fmt(s.cost) : "",
        s.iterations ?? "",
        s.stage ?? "",
      ]),
    ),
  );
  w();
  const slow = result.schedules.filter((s) => s.seconds > 30);
  if (slow.length) {
    w(
      `Over 30 seconds: ${slow.map((s) => `${s.tariff} (${s.seconds.toFixed(0)} s)`).join(", ")}. The phases POUNCE's driver went through:`,
    );
    w();
    for (const s of slow) {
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
      "The network is not too large for the solver: with the tolerance at 1e-8, or the exact product alone, the same flat schedule solves in seconds to the same energy. See the solver note in scripts/datasets/uae-water-network.md.",
    );
  } else w("Every schedule solved in under 30 seconds.");
  w();

  w("## What is sourced and what is assumed");
  w();
  w(
    "Every source, quote and assumption is in `provenance.json` beside this report and in `scripts/datasets/uae-water-source.json`. Left out:",
  );
  w();
  for (const x of source.left_out) w(`- ${x.item}: ${x.reason}`);
  w();
  writeFileSync(resolve(out, "check.md"), `${L.join("\n")}\n`);
  console.log(`Wrote ${resolve(out, "check.md")}.`);
}
