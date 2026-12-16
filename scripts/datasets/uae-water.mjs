// Build the synthetic UAE trunk water network from public descriptions.
//
//   node scripts/datasets/uae-water.mjs [--fetch] [--check]
//
// Every assumption and every quoted figure is in uae-water-source.json; the power case's
// plants and buses are read from the commit recorded there and checked against their hashes.
// `--fetch` samples ground elevations (SRTM 90 m through OpenTopoData) for any point not yet in
// uae-water-elevation.json; without it the build reads only that file, so it is deterministic
// and offline. The build writes the EPANET file, a GeoJSON layer, the link to the power grid and
// provenance.json to apps/web/static/examples/uae/water/. `--check` then solves the network with
// tellegen-water (a 24 hour simulation and pump schedules under two tariffs) and writes check.md.
//
// The method follows water-network-tracing (wntrace, MIT, github.com/frederikgeth/
// water-network-tracing): fixed-head sources, single-point pump curves, Hazen-Williams C from
// material and age, elevations from a public DEM, demand calibrated to published totals and a
// sanity report. wntrace rebuilds distribution networks from utility GIS layers, which do not
// exist publicly for the UAE, so its builder and writer do not apply; its roughness rule is
// reused here as stated in the source file.
import { createHash } from "node:crypto";
import { execFileSync } from "node:child_process";
import { readFileSync, writeFileSync, mkdirSync } from "node:fs";
import { resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { gunzipSync } from "node:zlib";

const repo = fileURLToPath(new URL("../../", import.meta.url));
const out = resolve(repo, "apps/web/static/examples/uae/water");
const scriptPath = fileURLToPath(import.meta.url);
const sourcePath = fileURLToPath(
  new URL("uae-water-source.json", import.meta.url),
);
const elevationPath = fileURLToPath(
  new URL("uae-water-elevation.json", import.meta.url),
);
const source = JSON.parse(readFileSync(sourcePath, "utf8"));
const args = process.argv.slice(2);
const G = 9.80665;
const RHO = 1000;

const sha256 = (data) => createHash("sha256").update(data).digest("hex");
const gitBlob = (spec) =>
  execFileSync("git", ["-C", repo, "show", spec], { maxBuffer: 1 << 28 });
const round = (x, digits = 3) => Number(x.toFixed(digits));
const fail = (message) => {
  throw new Error(message);
};

/** A recorded input, checked against its hash. */
function recorded({ git, sha256: want }) {
  const bytes = gitBlob(git);
  if (sha256(bytes) !== want)
    fail(`${git} does not match the recorded sha256.`);
  return bytes;
}

// Great-circle distance, km.
const km = (a, b) => {
  const r = Math.PI / 180;
  const dlat = (b.lat - a.lat) * r;
  const dlon = (b.lon - a.lon) * r;
  const h =
    Math.sin(dlat / 2) ** 2 +
    Math.cos(a.lat * r) * Math.cos(b.lat * r) * Math.sin(dlon / 2) ** 2;
  return 2 * 6371.0088 * Math.asin(Math.sqrt(h));
};
const pathKm = (pts) => pts.slice(1).reduce((s, p, i) => s + km(pts[i], p), 0);
/** The point a fraction `f` of the way along a polyline. */
function along(pts, f) {
  const total = pathKm(pts);
  let left = f * total;
  for (let i = 1; i < pts.length; i++) {
    const d = km(pts[i - 1], pts[i]);
    if (left <= d || i === pts.length - 1) {
      const t = d === 0 ? 0 : Math.min(1, left / d);
      return {
        lon: pts[i - 1].lon + t * (pts[i].lon - pts[i - 1].lon),
        lat: pts[i - 1].lat + t * (pts[i].lat - pts[i - 1].lat),
      };
    }
    left -= d;
  }
  return pts.at(-1);
}
/** The part of a polyline between fractions `a` and `b`, ends included. */
function slice(pts, a, b) {
  const total = pathKm(pts);
  const res = [along(pts, a)];
  let s = 0;
  for (let i = 1; i < pts.length - 1; i++) {
    s += km(pts[i - 1], pts[i]);
    if (s / total > a && s / total < b) res.push(pts[i]);
  }
  res.push(along(pts, b));
  return res;
}
/** Points every `stepKm` along a polyline, ends included. */
function samples(pts, stepKm = 2) {
  const n = Math.max(1, Math.ceil(pathKm(pts) / stepKm));
  return Array.from({ length: n + 1 }, (_, i) => along(pts, i / n));
}
const key = (p) => `${p.lat.toFixed(5)},${p.lon.toFixed(5)}`;

// ---------------------------------------------------------------------------------------------
// Inputs
const plantsDoc = JSON.parse(recorded(source.power.plants).toString("utf8"));
const module = JSON.parse(
  gunzipSync(recorded(source.power.module)).toString("utf8"),
);
const buses = module.value.data.buses.map((b) => ({
  id: b.id,
  kv: b.base_kv,
  name: b.name,
  lon: b.location.x,
  lat: b.location.y,
}));
const plants = new Map(plantsDoc.plants.map((p) => [p.id, p]));
const places = new Map(Object.entries(source.places));
const design = source.design;
const { tank: tankRule } = design;

const position = (id) => {
  const p = plants.get(id) ?? places.get(id) ?? fail(`No position for ${id}.`);
  return { lon: p.lon, lat: p.lat };
};

// ---------------------------------------------------------------------------------------------
// Topology: sources (plants and the Liwa reserve), tanks, delivery points, mains.
const tanks = new Map(
  source.tanks.map((t) => [
    t.id,
    { ...t, name: places.get(t.place).name, pos: position(t.place) },
  ]),
);
const reservoirs = new Map();
for (const m of source.mains) {
  for (const end of [m.from, m.to]) {
    if (tanks.has(end) || reservoirs.has(end)) continue;
    const plant = plants.get(end);
    reservoirs.set(end, {
      id: `R-${end.toUpperCase()}`,
      key: end,
      plant: plant ? end : null,
      name: plant?.name ?? places.get(end)?.name,
      pos: position(end),
    });
  }
}
const nodeOf = (end) =>
  tanks.get(end) ??
  reservoirs.get(end) ??
  fail(`Main end ${end} is neither a tank nor a source.`);

// Drawn routes and lengths.
const lines = source.lines;
for (const m of source.mains) {
  const via = (m.via ?? []).map(position);
  const stations = (m.stations ?? []).map((s) => position(s.place));
  m.route = [nodeOf(m.from).pos, ...stations, ...via, nodeOf(m.to).pos];
  m.drawnKm = pathKm(m.route);
}
const lineScale = {};
for (const [id, line] of Object.entries(lines)) {
  const drawn = source.mains
    .filter((m) => m.line === id)
    .reduce((s, m) => s + m.drawnKm, 0);
  lineScale[id] = line.scale ? line.length_km / drawn : design.route_factor;
}
for (const m of source.mains) {
  if (m.legs_km) m.lengthKm = m.legs_km.reduce((a, b) => a + b, 0);
  else if (m.length_km) m.lengthKm = m.length_km;
  else if (m.line) m.lengthKm = m.drawnKm * lineScale[m.line];
  else m.lengthKm = m.drawnKm * design.route_factor;
}

// ---------------------------------------------------------------------------------------------
// Elevations
const elevationDoc = JSON.parse(readFileSync(elevationPath, "utf8"));
const elevation = new Map(
  elevationDoc.points.map(([lat, lon, z]) => [key({ lat, lon }), z]),
);
const wanted = new Map();
const want = (p) => wanted.set(key(p), p);
for (const t of tanks.values()) want(t.pos);
for (const r of reservoirs.values()) want(r.pos);
for (const m of source.mains) for (const p of samples(m.route)) want(p);

/** Sample the elevation of `points` and save every sample, sorted, to the cache. */
async function fetchElevations(points) {
  for (let i = 0; i < points.length; i += 100) {
    const batch = points.slice(i, i + 100);
    const url = `${source.elevation.url}?locations=${batch.map(key).join("|")}`;
    const res = await fetch(url, {
      headers: { "User-Agent": "tellegen-dataset-build" },
    });
    if (!res.ok) fail(`${source.elevation.url}: HTTP ${res.status}`);
    const body = await res.json();
    body.results.forEach((r, j) =>
      elevation.set(key(batch[j]), r.elevation ?? 0),
    );
    await new Promise((done) => setTimeout(done, 1100));
  }
  const rows = [];
  const all = [...elevation.entries()]
    .map(([k, v]) => [...k.split(",").map(Number), v])
    .sort((a, b) => a[0] - b[0] || a[1] - b[1]);
  for (let i = 0; i < all.length; i += 8)
    rows.push(
      all
        .slice(i, i + 8)
        .map((p) => JSON.stringify(p))
        .join(", "),
    );
  writeFileSync(
    elevationPath,
    `{\n\t"dataset": ${JSON.stringify(source.elevation.dataset)},\n\t"url": ${JSON.stringify(source.elevation.url)},\n\t"format": "[latitude, longitude, metres]",\n\t"points": [\n\t\t${rows.join(",\n\t\t")}\n\t]\n}\n`,
  );
  console.log(`Fetched ${points.length} elevations.`);
}
const fetching = args.includes("--fetch");
if (fetching)
  await fetchElevations(
    [...wanted.values()].filter((p) => !elevation.has(key(p))),
  );
// Points first needed during the design (station inlets, leg samples): fetched after it, and the
// build then runs again from the complete cache.
const missingDuringDesign = new Map();
const z = (p) => {
  const v = elevation.get(key(p));
  if (v !== undefined) return v;
  if (!fetching) fail(`No elevation at ${key(p)}; run with --fetch.`);
  missingDuringDesign.set(key(p), p);
  return 0;
};

// ---------------------------------------------------------------------------------------------
// Hydraulic design
const hwC = (year) => {
  const r = design.roughness;
  const age = Math.max(0, r.ref_year - (year ?? r.unknown_year));
  return round(Math.max(r.floor, r.c_new - r.loss_per_year * age), 1);
};
/** Hazen-Williams head loss, m, for q m3/s in one pipe. */
const friction = (q, lengthM, dMm, c) =>
  (10.67 * lengthM * Math.abs(q) ** 1.852) /
  (c ** 1.852 * (dMm / 1000) ** 4.87);
const area = (dMm) => (Math.PI / 4) * (dMm / 1000) ** 2;
/** Pipes in parallel and their diameter for flow q at the design velocity. */
function size(q) {
  const v = design.velocity_m_s;
  for (let n = 1; ; n++)
    for (const d of design.diameters_mm)
      if (q / n / area(d) <= v) return { pipes: n, d };
}

for (const t of tanks.values()) {
  t.z = z(t.pos);
  t.maxLevel = tankRule.depth_m;
  t.minLevel = tankRule.min_level_m;
  t.initLevel = tankRule.initial_fraction * tankRule.depth_m;
  t.head = t.z + t.initLevel;
  t.inflow = source.mains
    .filter((m) => m.to === t.id && !m.closed)
    .reduce((s, m) => s + m.m3_day, 0);
}
for (const r of reservoirs.values()) {
  r.z = z(r.pos);
  r.head = r.z + design.source_level_m;
}
for (const t of tanks.values()) {
  const days = t.break ? design.break_tank_days : tankRule.storage_days;
  t.volume = t.volume_m3 ?? Math.round(days * t.inflow);
  t.diameter = Math.sqrt(
    (4 * t.volume) / (Math.PI * (t.maxLevel - t.minLevel)),
  );
}

const junctions = []; // {id, pos, z, demand, pattern, role, ...}
const pipes = []; // {id, from, to, lengthM, d, c, minor, closed, route, main}
const pumps = []; // {id, from, to, q, head, main, station, closed, pos}
const highGround = []; // design check: ground above the hydraulic grade along a main
const headOf = new Map(
  [...tanks.values(), ...reservoirs.values()].map((n) => [n.id, n.head]),
);

for (const m of source.mains) {
  const base = m.id.replace(/^M-/, "");
  const up = nodeOf(m.from);
  const down = nodeOf(m.to);
  const flow = m.closed ? (m.design_m3_day ?? null) : m.m3_day;
  const fixed = m.diameter_mm
    ? { pipes: m.pipes ?? 1, d: m.diameter_mm }
    : null;
  // A closed main without a stated flow is sized at the design velocity of its stated pipe.
  const q =
    flow !== null
      ? flow / 86400
      : fixed
        ? fixed.pipes * area(fixed.d) * design.velocity_m_s
        : fail(`${m.id}: closed main without a size or design flow.`);
  m.designQ = q;
  const { pipes: n, d } = fixed ?? size(q);
  const c = hwC(m.year);
  // Stations: the main's ends and its published stations, with ground sampled from the DEM;
  // a leg that would need more than the largest stage head is split between stations of equal
  // head on a straight grade, their ground interpolated between the leg's ends.
  const legLoss = (fracA, fracB) =>
    friction(q / n, (fracB - fracA) * m.lengthKm * 1000, d, c);
  let st = [{ frac: 0, z: up.z, head: up.head, name: up.name ?? m.from }];
  if (m.stations?.length) {
    const legs = m.legs_km ?? fail(`${m.id}: stations need legs_km.`);
    let sum = 0;
    m.stations.forEach((s, i) => {
      const frac = (sum += legs[i]) / m.lengthKm;
      const zs = z(along(m.route, frac));
      st.push({
        frac,
        z: zs,
        head: zs + design.min_inlet_pressure_m,
        name: s.name,
      });
    });
  }
  st.push({ frac: 1, z: down.z, head: down.head, name: down.id });
  const split = [st[0]];
  for (let k = 1; k < st.length; k++) {
    const [a, b] = [st[k - 1], st[k]];
    if (m.closed) {
      split.push(b);
      continue;
    }
    const lift = b.head - a.head + legLoss(a.frac, b.frac);
    // The fewest stations for which no stage needs more than the largest head.
    for (
      let stages = Math.max(1, Math.ceil(lift / design.max_stage_head_m));
      ;
      stages++
    ) {
      const inner = [];
      for (let j = 1; j < stages; j++) {
        const t = j / stages;
        const frac = a.frac + t * (b.frac - a.frac);
        // On a mountain crossing the DEM along a straight route meets ridges the real line
        // avoids, so its stations sit on a straight grade; elsewhere they take the DEM.
        const zs = m.grade_stations
          ? a.z + t * (b.z - a.z)
          : z(along(m.route, frac));
        inner.push({
          frac,
          z: zs,
          head: zs + design.min_inlet_pressure_m,
          graded: true,
          name: `${up.name} to ${down.name}, booster`,
        });
      }
      const seq = [a, ...inner, b];
      const ok = seq
        .slice(1)
        .every(
          (x, i) =>
            x.head - seq[i].head + legLoss(seq[i].frac, x.frac) <=
            design.max_stage_head_m,
        );
      if (ok || stages > 8) {
        split.push(...inner);
        break;
      }
    }
    split.push(b);
  }
  st = split;
  m.gradedStations = st.filter((x) => x.graded).length;
  const fr = st.map((x) => x.frac);
  let prev = up.id;
  let prevHead = up.head;
  m.parts = [];
  for (let k = 0; k < fr.length - 1; k++) {
    const last = k === fr.length - 2;
    const legRoute = slice(m.route, fr[k], fr[k + 1]);
    const endPos = legRoute.at(-1);
    const endZ = st[k + 1].z;
    const targetHead = st[k + 1].head;
    const hf = legLoss(fr[k], fr[k + 1]);
    const need = targetHead + hf - prevHead;
    // A pump with less than the smallest head would make its flow swing with tank levels:
    // it gets the smallest head and a throttle takes the rest. Gravity mains keep their drop.
    const head =
      need > -design.min_pump_head_m
        ? Math.max(need, design.min_pump_head_m)
        : need;
    let start = prev;
    let startHead = prevHead;
    let minor = 0;
    const stationName = st[k].name;
    // A closed main (an interconnection, the reserve's recovery line) is a closed pipe.
    const pumped = head > 0 && !m.closed;
    if (pumped) {
      const pumpId = `P-${base}${fr.length > 2 ? `-${k + 1}` : ""}`;
      const outId = `J-${base}${fr.length > 2 ? `-${k + 1}` : ""}`;
      const startPos = legRoute[0];
      const startZ = k === 0 ? up.z : junctions.find((j) => j.id === prev).z;
      junctions.push({
        id: outId,
        pos: startPos,
        z: startZ,
        demand: 0,
        role: "pump outlet",
        main: m.id,
      });
      pumps.push({
        id: pumpId,
        from: prev,
        to: outId,
        q,
        head,
        main: m.id,
        station: stationName,
        closed: !!m.closed,
        pos: startPos,
      });
      start = outId;
      startHead = prevHead + head;
    }
    const excess = (pumped ? head : 0) - need;
    if (excess > 1e-9 && !m.closed)
      minor = (excess * 2 * G) / (q / n / area(d)) ** 2;
    let endId;
    if (last) endId = down.id;
    else {
      endId = `J-${base}-${k + 2}-IN`;
      junctions.push({
        id: endId,
        pos: endPos,
        z: endZ,
        demand: 0,
        role: "station inlet",
        main: m.id,
      });
    }
    const legPipes = [];
    for (let i = 0; i < n; i++) {
      const pid = `${m.id}${fr.length > 2 ? `-${k + 1}` : ""}${n > 1 ? `-${"ABCDEFGH"[i]}` : ""}`;
      pipes.push({
        id: pid,
        from: start,
        to: endId,
        lengthM: (fr[k + 1] - fr[k]) * m.lengthKm * 1000,
        d,
        c,
        minor,
        closed: !!m.closed,
        route: legRoute,
        main: m.id,
      });
      legPipes.push(pid);
    }
    // Ground against the design grade, every 2 km along the leg.
    const endHead = last ? down.head : targetHead;
    if (!m.closed) {
      const pts = samples(legRoute);
      pts.forEach((p, i) => {
        const grade =
          startHead + (i / (pts.length - 1)) * (endHead - startHead);
        const ground = z(p);
        if (ground > grade)
          highGround.push({
            main: m.id,
            leg: k + 1,
            lon: round(p.lon, 4),
            lat: round(p.lat, 4),
            ground,
            grade: round(grade, 1),
          });
      });
    }
    m.parts.push({
      pipes: legPipes,
      lengthKm: (fr[k + 1] - fr[k]) * m.lengthKm,
      hf,
      need,
      minor,
      pumped,
    });
    prev = endId;
    prevHead = last ? down.head : targetHead;
    if (!last) headOf.set(endId, targetHead);
  }
  m.size = { pipes: n, d, c, sized: !fixed };
}

if (missingDuringDesign.size) {
  await fetchElevations([...missingDuringDesign.values()]);
  execFileSync(
    process.execPath,
    [scriptPath, ...args.filter((a) => a !== "--fetch")],
    { stdio: "inherit" },
  );
  process.exit(0);
}

// Delivery points: one junction per zone, beside its tank.
const pattern = source.demand.pattern.values;
const peakFactor = Math.max(...pattern);
for (const zn of source.zones) {
  const t = tanks.get(zn.tank) ?? fail(`${zn.id}: no tank ${zn.tank}.`);
  const pos = {
    lon: round(t.pos.lon + 0.003, 5),
    lat: round(t.pos.lat - 0.003, 5),
  };
  const q = (zn.m3_day * peakFactor) / 86400;
  const { pipes: n, d } = size(q);
  junctions.push({
    id: zn.id,
    pos,
    z: t.z,
    demand: zn.m3_day,
    role: "delivery",
    zone: zn,
  });
  for (let i = 0; i < n; i++)
    pipes.push({
      id: `O-${zn.id.replace(/^D-/, "")}${n > 1 ? `-${"ABCDEFGH"[i]}` : ""}`,
      from: t.id,
      to: zn.id,
      lengthM: km(t.pos, pos) * 1000,
      d,
      c: design.roughness.c_new,
      minor: 0,
      closed: false,
      route: [t.pos, pos],
      main: null,
    });
}

// ---------------------------------------------------------------------------------------------
// Consistency of the flow plan: every tank balances over the day, no plant above capacity,
// demand matches the published totals.
const problems = [];
const zoneByTank = Object.groupBy(source.zones, (zn) => zn.tank);
for (const t of tanks.values()) {
  const outflow =
    source.mains
      .filter((m) => m.from === t.id && !m.closed)
      .reduce((s, m) => s + m.m3_day, 0) +
    (zoneByTank[t.id] ?? []).reduce((s, zn) => s + zn.m3_day, 0);
  if (Math.abs(t.inflow - outflow) > 1)
    problems.push(`${t.id}: in ${t.inflow}, out ${outflow}`);
}
const dispatch = [];
for (const r of reservoirs.values()) {
  if (!r.plant) continue;
  const p = plants.get(r.plant);
  const m3 = source.mains
    .filter((m) => m.from === r.key && !m.closed)
    .reduce((s, m) => s + m.m3_day, 0);
  if (m3 > p.capacity_m3_day)
    problems.push(`${p.id}: plan ${m3} exceeds capacity ${p.capacity_m3_day}`);
  dispatch.push({
    plant: p.id,
    m3_day: m3,
    capacity_m3_day: p.capacity_m3_day,
    share: round(m3 / p.capacity_m3_day, 3),
  });
}
const calibration = source.demand.regions.map((reg) => {
  const model = source.zones
    .filter((zn) => zn.region === reg.id)
    .reduce((s, zn) => s + zn.m3_day, 0);
  const error = model / reg.m3_day - 1;
  if (Math.abs(error) > source.demand.tolerance)
    problems.push(`${reg.id}: model ${model}, published ${reg.m3_day}`);
  return { ...reg, model, error };
});
if (Math.abs(pattern.reduce((a, b) => a + b, 0) / pattern.length - 1) > 1e-9)
  problems.push("The demand pattern does not average 1.");
for (const p of pumps)
  if (p.head > design.max_stage_head_m + 1e-6)
    problems.push(`${p.id}: head ${p.head.toFixed(1)} m`);
if (problems.length)
  fail(`The flow plan is inconsistent:\n  ${problems.join("\n  ")}`);

// ---------------------------------------------------------------------------------------------
// Electricity: the bus that supplies each pump and plant.
function supplyBus(pos) {
  const near = buses.map((b) => ({ b, d: km(pos, b) }));
  const close = near.filter((x) => x.d <= source.power.connection.reach_km);
  const pick = close.length
    ? close.sort((x, y) => y.b.kv - x.b.kv || x.d - y.d)[0]
    : near.sort((x, y) => x.d - y.d)[0];
  return { bus: pick.b.id, kv: pick.b.kv, km: round(pick.d, 2) };
}

// ---------------------------------------------------------------------------------------------
// Writers
const MLD = (m3day) => m3day / 1000;
const f = (x, d = 3) => x.toFixed(d);
const pad = (s, n) => String(s).padEnd(n);
const L = [];
const w = (s = "") => L.push(s);
w("[TITLE]");
w(source.label);
w(
  "UAE trunk water transmission, built by scripts/datasets/uae-water.mjs from public descriptions.",
);
w(
  "Positions (C) OpenStreetMap contributors, ODbL. Elevations: SRTM 90 m via OpenTopoData.",
);
w();
w("[JUNCTIONS]");
w(";ID                           Elev      Demand    Pattern");
for (const j of junctions)
  w(
    `${pad(j.id, 30)}${pad(f(j.z, 2), 10)}${pad(f(MLD(j.demand), 3), 10)}${j.demand ? "DAY" : ""}\t;${j.role}${j.zone ? `: ${j.zone.name}` : ""}`,
  );
w();
w("[RESERVOIRS]");
w(";ID                           Head");
for (const r of reservoirs.values())
  w(`${pad(r.id, 30)}${f(r.head, 2)}\t;${r.name}`);
w();
w("[TANKS]");
w(
  ";ID                           Elev      InitLvl   MinLvl    MaxLvl    Diam      MinVol",
);
for (const t of tanks.values())
  w(
    `${pad(t.id, 30)}${pad(f(t.z, 2), 10)}${pad(f(t.initLevel, 2), 10)}${pad(f(t.minLevel, 2), 10)}${pad(f(t.maxLevel, 2), 10)}${pad(f(t.diameter, 1), 10)}0\t;${places.get(t.place).name}, ${t.volume} m3`,
  );
w();
w("[PIPES]");
w(
  ";ID                           Node1                         Node2                         Length    Diam    C       Minor     Status",
);
for (const p of pipes)
  w(
    `${pad(p.id, 30)}${pad(p.from, 30)}${pad(p.to, 30)}${pad(f(p.lengthM, 0), 10)}${pad(p.d, 8)}${pad(p.c, 8)}${pad(f(p.minor, 2), 10)}${p.closed ? "Closed" : "Open"}`,
  );
w();
w("[PUMPS]");
w(
  ";ID                           Node1                         Node2                         Parameters",
);
for (const p of pumps)
  w(
    `${pad(p.id, 30)}${pad(p.from, 30)}${pad(p.to, 30)}HEAD C-${p.id.replace(/^P-/, "")}`,
  );
w();
w("[CURVES]");
w(";single-point pump curves at the design flow (ML/d) and head (m)");
for (const p of pumps)
  w(
    `${pad(`C-${p.id.replace(/^P-/, "")}`, 30)}${pad(f(p.q * 86.4, 3), 12)}${f(p.head, 2)}`,
  );
w();
w("[STATUS]");
for (const p of pumps) if (p.closed) w(`${pad(p.id, 30)}Closed`);
w();
w("[PATTERNS]");
w(";assumed hourly demand pattern, mean 1");
for (let i = 0; i < 24; i += 6) w(`DAY\t${pattern.slice(i, i + 6).join("\t")}`);
w();
w("[ENERGY]");
w(`Global Efficiency\t${design.efficiency_percent}`);
w("Global Price\t0");
w();
w("[OPTIONS]");
for (const [k, v] of [
  ["Units", "MLD"],
  ["Headloss", "H-W"],
  ["Trials", 200],
  ["Accuracy", 0.001],
  ["Unbalanced", "Stop"],
  ["Pattern", "DAY"],
])
  w(`${pad(k, 20)}${v}`);
w();
w("[TIMES]");
for (const [k, v] of [
  ["Duration", "24:00"],
  ["Hydraulic Timestep", "1:00"],
  ["Pattern Timestep", "1:00"],
  ["Report Timestep", "1:00"],
  ["Start ClockTime", "12 am"],
])
  w(`${pad(k, 20)}${v}`);
w();
w("[REPORT]");
w("Status\tNo");
w("Summary\tNo");
w();
w("[COORDINATES]");
w(";longitude and latitude (WGS 84)");
const coord = (id, p) => w(`${pad(id, 30)}${f(p.lon, 5)}\t${f(p.lat, 5)}`);
for (const j of junctions) coord(j.id, j.pos);
for (const r of reservoirs.values()) coord(r.id, r.pos);
for (const t of tanks.values()) coord(t.id, t.pos);
w();
w("[VERTICES]");
for (const p of pipes) for (const v of p.route.slice(1, -1)) coord(p.id, v);
w();
w("[END]");
const inp = `${L.join("\n")}\n`;

// GeoJSON: PowerIO's canonical layer (points are nodes, routes are links), with what the map
// draws in each feature's properties.
const point = (id, pos, props) => ({
  type: "Feature",
  geometry: {
    type: "Point",
    coordinates: [round(pos.lon, 5), round(pos.lat, 5)],
  },
  properties: { target: "bus", id, ...props },
});
const features = [
  ...[...reservoirs.values()].map((r) =>
    point(r.id, r.pos, {
      kind: r.plant ? "source" : "reserve",
      name: r.name,
      plant: r.plant,
      capacity_m3_day: plants.get(r.plant)?.capacity_m3_day ?? null,
    }),
  ),
  ...[...tanks.values()].map((t) =>
    point(t.id, t.pos, {
      kind: "tank",
      name: places.get(t.place).name,
      operator: t.operator,
      volume_m3: t.volume,
    }),
  ),
  ...pumps.map((p) =>
    point(p.id, p.pos, {
      kind: "pump",
      name: p.station,
      main: p.main,
      design_m3_day: Math.round(p.q * 86400),
      head_m: round(p.head, 1),
      closed: p.closed,
    }),
  ),
  ...junctions
    .filter((j) => j.role === "delivery")
    .map((j) =>
      point(j.id, j.pos, {
        kind: "delivery",
        name: j.zone.name,
        region: j.zone.region,
        m3_day: j.demand,
      }),
    ),
  ...pipes
    .filter((p) => p.main)
    .map((p) => {
      const m = source.mains.find((x) => x.id === p.main);
      return {
        type: "Feature",
        geometry: {
          type: "LineString",
          coordinates: p.route.map((v) => [round(v.lon, 5), round(v.lat, 5)]),
        },
        properties: {
          target: "branch",
          id: p.id,
          from: p.from,
          to: p.to,
          kind: "main",
          main: m.id,
          diameter_mm: p.d,
          length_km: round(p.lengthM / 1000, 2),
          design_m3_day: Math.round(m.designQ * 86400),
          closed: p.closed || !!m.closed,
          sourced: !m.assumed || !!m.source,
          route_assumed: true,
        },
      };
    }),
];
const geo = {
  type: "FeatureCollection",
  powerio_geo: { space: "geographic", crs: "EPSG:4326" },
  name: "UAE synthetic trunk water network",
  label: source.label,
  attribution:
    "© OpenStreetMap contributors (ODbL); SRTM 90 m via OpenTopoData",
  features,
};
const geoText = `{\n${Object.entries(geo)
  .filter(([k]) => k !== "features")
  .map(([k, v]) => `\t${JSON.stringify(k)}: ${JSON.stringify(v)},`)
  .join(
    "\n",
  )}\n\t"features": [\n${features.map((x) => `\t\t${JSON.stringify(x)}`).join(",\n")}\n\t]\n}\n`;

// The link to the power grid.
const deliveries = junctions.filter((j) => j.role === "delivery");
const power = {
  label: source.label,
  rule: source.power.connection.rule,
  pumps: pumps.map((p) => ({
    pump: p.id,
    station: p.station,
    main: p.main,
    closed: p.closed,
    design_kw: round(
      (RHO * G * p.q * p.head) / (design.efficiency_percent / 100) / 1000,
      0,
    ),
    ...supplyBus(p.pos),
  })),
  sources: [...reservoirs.values()]
    .filter((r) => r.plant)
    .map((r) => {
      const p = plants.get(r.plant);
      return {
        reservoir: r.id,
        plant: p.id,
        name: p.name,
        capacity_m3_day: p.capacity_m3_day,
        technology: p.technology,
        kwh_per_m3: p.kwh_per_m3,
        ...supplyBus(r.pos),
      };
    }),
  data_center_junctions: deliveries.map((j) => ({
    junction: j.id,
    name: j.zone.name,
    region: j.zone.region,
    lon: j.pos.lon,
    lat: j.pos.lat,
    ...supplyBus(j.pos),
  })),
  by_bus: Object.fromEntries(
    buses.map((b) => {
      const best = deliveries
        .map((j) => ({ j, d: km(b, j.pos) }))
        .sort((x, y) => x.d - y.d)[0];
      return [b.id, { junction: best.j.id, km: round(best.d, 1) }];
    }),
  ),
};
const powerText = `{\n${Object.entries(power)
  .map(([k, v]) =>
    Array.isArray(v)
      ? `\t${JSON.stringify(k)}: [\n${v.map((x) => `\t\t${JSON.stringify(x)}`).join(",\n")}\n\t]`
      : k === "by_bus"
        ? `\t"by_bus": {\n${Object.entries(v)
            .map(([b, x]) => `\t\t${JSON.stringify(b)}: ${JSON.stringify(x)}`)
            .join(",\n")}\n\t}`
        : `\t${JSON.stringify(k)}: ${JSON.stringify(v)}`,
  )
  .join(",\n")}\n}\n`;

// The design, for the check report.
const designSummary = {
  totals: {
    sources: [...reservoirs.values()].filter((r) => r.plant).length,
    reserves: [...reservoirs.values()].filter((r) => !r.plant).length,
    tanks: tanks.size,
    junctions: junctions.length,
    delivery_points: deliveries.length,
    pipes: pipes.length,
    pumps: pumps.length,
    mains: source.mains.length,
    mains_km: round(
      source.mains.reduce((s, m) => s + m.lengthKm * m.size.pipes, 0),
      1,
    ),
    route_km: round(
      source.mains.reduce((s, m) => s + m.lengthKm, 0),
      1,
    ),
  },
  calibration,
  dispatch,
  lines: Object.entries(lines).map(([id, line]) => ({
    id,
    ...line,
    model_km: round(
      source.mains
        .filter((m) => m.line === id)
        .reduce((s, m) => s + m.lengthKm, 0),
      1,
    ),
    drawn_km: round(
      source.mains
        .filter((m) => m.line === id)
        .reduce((s, m) => s + m.drawnKm, 0),
      1,
    ),
  })),
  mains: source.mains.map((m) => ({
    id: m.id,
    from: m.from,
    to: m.to,
    m3_day: m.m3_day,
    closed: !!m.closed,
    pipes: m.size.pipes,
    diameter_mm: m.size.d,
    sized: m.size.sized,
    c: m.size.c,
    length_km: round(m.lengthKm, 1),
    stations: m.parts.length,
    pumped_legs: m.parts.filter((p) => p.pumped).length,
    throttled_legs: m.parts.filter((p) => p.minor > 0).length,
    velocity_m_s: round(m.designQ / m.size.pipes / area(m.size.d), 2),
    source: m.source ?? null,
    assumed: m.assumed ?? null,
  })),
  high_ground: highGround,
  tanks: [...tanks.values()].map((t) => ({
    id: t.id,
    volume_m3: t.volume,
    sourced: !!t.volume_m3,
    z: t.z,
  })),
};

mkdirSync(out, { recursive: true });
const files = {
  "uae-water.inp": inp,
  "uae-water.geo.json": geoText,
  "uae-water-power.json": powerText,
};
for (const [name, text] of Object.entries(files))
  writeFileSync(resolve(out, name), text);

// Provenance: every source, every assumption, the hashes of what went in and came out.
const provenance = {
  label: source.label,
  script: "scripts/datasets/uae-water.mjs",
  script_sha256: sha256(readFileSync(scriptPath)),
  source: "scripts/datasets/uae-water-source.json",
  source_sha256: sha256(readFileSync(sourcePath)),
  elevation: {
    ...source.elevation,
    sha256: sha256(readFileSync(elevationPath)),
  },
  power: source.power,
  openstreetmap: source.openstreetmap,
  method:
    "water-network-tracing (wntrace), MIT: https://github.com/frederikgeth/water-network-tracing (its roughness rule and single-point pump curves; its GIS builder does not apply)",
  sources: source.sources,
  assumptions: {
    demand_pattern: source.demand.pattern.assumption,
    demand_split: source.demand.zones_assumption,
    dispatch: source.dispatch.assumption,
    velocity: design.velocity_note,
    roughness: `${design.roughness.rule} ${design.roughness.unknown_note}`,
    routes: design.route_note,
    sources: design.source_note,
    tanks: design.tank.note,
    pressure: design.pressure_note,
    pumps: design.pump_rule,
    efficiency: design.efficiency_note,
    places: Object.fromEntries(
      [...places]
        .filter(([, p]) => p.assumed)
        .map(([id, p]) => [id, p.assumed]),
    ),
    mains: Object.fromEntries(
      source.mains
        .filter((m) => m.assumed || m.note)
        .map((m) => [m.id, [m.assumed, m.note].filter(Boolean).join(" ")]),
    ),
    zones: Object.fromEntries(
      source.zones.filter((zn) => zn.assumed).map((zn) => [zn.id, zn.assumed]),
    ),
  },
  left_out: source.left_out,
  outputs: Object.fromEntries(
    Object.entries(files).map(([name, text]) => [name, sha256(text)]),
  ),
};
writeFileSync(
  resolve(out, "provenance.json"),
  `${JSON.stringify(provenance, null, "\t")}\n`,
);
const t = designSummary.totals;
console.log(
  `${t.sources} sources, ${t.reserves} reserve, ${t.tanks} tanks, ${t.junctions} junctions, ${t.pipes} pipes, ${t.pumps} pumps; ${t.route_km} km of routes, ${t.mains_km} km of pipe.`,
);
if (highGround.length)
  console.log(
    `${highGround.length} route samples have ground above the design grade.`,
  );

// ---------------------------------------------------------------------------------------------
// Check: solve with tellegen-water and write the report.
if (args.includes("--check")) {
  const { writeReport } = await import("./uae-water-check.mjs");
  const day = JSON.parse(recorded(source.power.day).toString("utf8"));
  writeReport({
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
    resultPath: args.includes("--result")
      ? resolve(args[args.indexOf("--result") + 1])
      : undefined,
  });
}
