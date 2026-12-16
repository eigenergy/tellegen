// Build the synthetic Austin, Texas trunk water network from public documents.
//
//   node scripts/datasets/texas-water.mjs [--fetch] [--check]
//
// Every assumption and every quoted figure is in texas-water-source.json. The Texas7k buses
// are read from data/ACTIVSg7000/ (staged by scripts/stage-data.sh, not in the repository) and
// checked against their hashes. `--fetch` samples ground elevations (USGS 3DEP 1/3 arc-second
// through OpenTopoData) for any point not yet in texas-water-elevation.json; without it the
// build reads only that file, so it is deterministic and offline. The build writes the EPANET
// file, a GeoJSON layer, the link to the power grid and provenance.json to
// apps/web/static/examples/texas/water/. `--check` then solves the network with tellegen-water
// (a 24 hour simulation and pump schedules under two tariffs) and writes check.md.
//
// The method follows water-network-tracing (wntrace, MIT, github.com/frederikgeth/
// water-network-tracing): fixed-head sources, single-point pump curves, Hazen-Williams C from
// material and age, elevations from a public DEM, demand calibrated to a published total and a
// sanity report. wntrace rebuilds distribution networks from utility GIS layers, which Austin
// Water does not publish, so its builder does not apply; the network is built at trunk level
// from the utility's published facility tables instead.
import { createHash } from "node:crypto";
import { readFileSync, writeFileSync, mkdirSync, existsSync } from "node:fs";
import { resolve } from "node:path";
import { fileURLToPath } from "node:url";

const repo = fileURLToPath(new URL("../../", import.meta.url));
const out = resolve(repo, "apps/web/static/examples/texas/water");
const scriptPath = fileURLToPath(import.meta.url);
const sourcePath = fileURLToPath(
  new URL("texas-water-source.json", import.meta.url),
);
const elevationPath = fileURLToPath(
  new URL("texas-water-elevation.json", import.meta.url),
);
const source = JSON.parse(readFileSync(sourcePath, "utf8"));
const args = process.argv.slice(2);
const G = 9.80665;
const RHO = 1000;
const FT = 0.3048;
const IN = 0.0254;
const MG_M3 = 3785.411784; // cubic metres in a million US gallons
const MGD = MG_M3 / 86400; // m3/s in 1 MGD
const GPM = 3.785411784e-3 / 60; // m3/s in 1 gpm

const sha256 = (data) => createHash("sha256").update(data).digest("hex");
const round = (x, digits = 3) => Number(x.toFixed(digits));
const fail = (message) => {
  throw new Error(message);
};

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
const lerp = (a, b, t) => ({
  lon: a.lon + t * (b.lon - a.lon),
  lat: a.lat + t * (b.lat - a.lat),
});
/** Points every `stepKm` along a straight line, ends included. */
const samples = (a, b, stepKm = 1) => {
  const n = Math.max(1, Math.ceil(km(a, b) / stepKm));
  return Array.from({ length: n + 1 }, (_, i) => lerp(a, b, i / n));
};
const key = (p) => `${p.lat.toFixed(5)},${p.lon.toFixed(5)}`;

// ---------------------------------------------------------------------------------------------
// Texas7k: buses with their load and position, checked against the recorded hashes.
function recordedFile({ path, sha256: want }) {
  const full = resolve(repo, path);
  if (!existsSync(full))
    fail(`${path} is missing; stage it with scripts/stage-data.sh.`);
  const bytes = readFileSync(full);
  if (sha256(bytes) !== want)
    fail(`${path} does not match the recorded sha256.`);
  return bytes.toString("utf8");
}
const caseText = recordedFile(source.power.case);
const busBlock = caseText.slice(caseText.indexOf("mpc.bus = ["));
const busRows = busBlock
  .slice(0, busBlock.indexOf("];"))
  .split("\n")
  .slice(1)
  .map((l) => l.trim().split(/\s+/))
  .filter((p) => p.length > 10);
const busPos = new Map(
  recordedFile(source.power.positions)
    .trim()
    .split("\n")
    .slice(1)
    .map((l) => l.split(","))
    .map(([id, lat, lon]) => [
      Number(id),
      { lat: Number(lat), lon: Number(lon) },
    ]),
);
const buses = busRows.map((p) => ({
  id: Number(p[0]),
  pd: Number(p[2]),
  kv: Number(p[9]),
  ...busPos.get(Number(p[0])),
}));
const loadBuses = buses.filter((b) => b.pd > 0 && b.lat !== undefined);
const caseLoadMw = buses.reduce((s, b) => s + b.pd, 0);

// ---------------------------------------------------------------------------------------------
// Inputs
const design = source.design;
const places = new Map(Object.entries(source.places));
const placePos = (id) => {
  const p = places.get(id) ?? fail(`No place ${id}.`);
  return { lon: p.lon, lat: p.lat };
};
const zones = new Map(
  source.zones.map((zn) => [zn.id, { ...zn, hgl: zn.hgl_ft * FT }]),
);
const zoneOf = (id) => zones.get(id) ?? fail(`No zone ${id}.`);

const tanks = new Map(
  source.tanks.map((t) => {
    const base = placePos(t.place);
    const pos = t.offset
      ? { lat: base.lat + t.offset[0], lon: base.lon + t.offset[1] }
      : base;
    return [t.id, { ...t, pos, name: places.get(t.place).name }];
  }),
);
const tankOf = (id) => tanks.get(id) ?? fail(`No tank ${id}.`);
const plants = source.plants.map((p) => ({
  ...p,
  pos: placePos(p.place),
}));
const plantPumps = plants.flatMap((p) =>
  p.pumps.map((pp) => ({ ...pp, plant: p, place: p.place })),
);

// ---------------------------------------------------------------------------------------------
// Elevations
const elevationDoc = existsSync(elevationPath)
  ? JSON.parse(readFileSync(elevationPath, "utf8"))
  : { points: [] };
const elevation = new Map(
  elevationDoc.points.map(([lat, lon, z]) => [key({ lat, lon }), z]),
);
const wanted = new Map();
const want = (p) => wanted.set(key(p), p);
const deliveryPos = (t) => ({
  lon: round(t.pos.lon + 0.002, 5),
  lat: round(t.pos.lat - 0.002, 5),
});
for (const t of tanks.values()) {
  want(t.pos);
  want(deliveryPos(t));
}
for (const p of places.values()) want(p);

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
      elevation.set(
        key(batch[j]),
        r.elevation ?? fail(`No elevation at ${key(batch[j])}.`),
      ),
    );
    await new Promise((done) => setTimeout(done, 1100));
  }
  const all = [...elevation.entries()]
    .map(([k, v]) => [...k.split(",").map(Number), round(v, 2)])
    .sort((a, b) => a[0] - b[0] || a[1] - b[1]);
  const rows = [];
  for (let i = 0; i < all.length; i += 6)
    rows.push(
      all
        .slice(i, i + 6)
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
// While fetching, a point not yet sampled reads as 0 and is fetched after the design; the
// build then runs again from the complete cache.
const z = (p) => {
  const v = elevation.get(key(p));
  if (v !== undefined) return v;
  if (!fetching) fail(`No elevation at ${key(p)}; run with --fetch.`);
  want(p);
  return 0;
};

// ---------------------------------------------------------------------------------------------
// Hydraulic design
const hwC = (year) => {
  const r = design.roughness;
  const age = Math.max(0, r.ref_year - (year ?? r.unknown_year));
  return round(Math.max(r.floor, r.c_new - r.loss_per_year * age), 1);
};
/** Hazen-Williams head loss, m, for q m3/s in one pipe (EPANET's SI form). */
const friction = (q, lengthM, dM, c) =>
  (10.667 * lengthM * Math.abs(q) ** 1.852) / (c ** 1.852 * dM ** 4.871);
const area = (dM) => (Math.PI / 4) * dM ** 2;
const vMax = design.velocity_ft_s * FT;
/** Pipes in parallel and their diameter (m) for flow q at no more than the design velocity. */
function size(q) {
  for (let n = 1; ; n++)
    for (const d of design.diameters_in)
      if (q / n / area(d * IN) <= vMax)
        return { pipes: n, d: d * IN, inches: d };
}

// Tanks: bottom and levels from the 1994 table, volume from the 2026 table.
for (const t of tanks.values()) {
  const zn = zoneOf(t.zone);
  t.z = t.bottom_ft !== undefined ? t.bottom_ft * FT : zn.hgl - 35 * FT;
  t.maxLevel = zn.hgl - t.z;
  t.minDepth = (t.min_depth_ft ?? 20) * FT;
  t.initLevel = (t.minDepth + t.maxLevel) / 2;
  t.head = t.z + t.initLevel;
  t.volume = t.mg * MG_M3;
  t.diameter = Math.sqrt((4 * t.volume) / (Math.PI * t.maxLevel));
  t.ground = elevation.get(key(t.pos));
}
// Sources: each plant a fixed head at the ground of its site.
const reservoirs = new Map(
  plants.map((p) => [
    p.reservoir,
    { id: p.reservoir, plant: p, pos: p.pos, name: p.name },
  ]),
);

// Demand: the published maximum day, divided by zone storage.
const totalQ = source.demand.mgd * MGD;
const zoneStorage = new Map([...zones.keys()].map((k) => [k, 0]));
for (const t of tanks.values())
  zoneStorage.set(t.zone, zoneStorage.get(t.zone) + t.mg);
for (const u of source.unplaced_storage)
  zoneStorage.set(u.zone, zoneStorage.get(u.zone) + u.mg);
const storageTotal = [...zoneStorage.values()].reduce((a, b) => a + b, 0);
const zoneDemand = new Map(
  [...zoneStorage].map(([k, mg]) => [k, (totalQ * mg) / storageTotal]),
);
for (const t of tanks.values()) {
  const placed = [...tanks.values()]
    .filter((x) => x.zone === t.zone)
    .reduce((s, x) => s + x.mg, 0);
  t.demand = (zoneDemand.get(t.zone) * t.mg) / placed;
}

// Flow plan: plants at one share of capacity, each zone's inflow split between its feeders by
// firm capacity, from the top zones down.
const share =
  source.demand.mgd / plants.reduce((s, p) => s + p.capacity_mgd, 0);
for (const p of plants) p.q = p.capacity_mgd * share * MGD;
const feeders = [
  ...source.stations.map((s) => ({
    ...s,
    kind: "station",
    capacity: s.firm_gpm * GPM,
  })),
  ...plantPumps.map((pp) => ({
    ...pp,
    kind: "plant",
    from: pp.plant.reservoir,
    zone_from: null,
    capacity: pp.firm_mgd_1994 ? pp.firm_mgd_1994 * MGD : pp.plant.q,
  })),
];
const inflow = new Map();
const outflowOf = (zid) =>
  feeders
    .filter((f) => f.zone_from === zid)
    .reduce((s, f) => s + (f.q ?? fail(`${f.id} before its zone`)), 0);
const order = ["nwc", "swc", "nwb", "swb", "nwa", "swa", "north", "south"];
for (const zid of order) {
  const need = zoneDemand.get(zid) + outflowOf(zid);
  inflow.set(zid, need);
  const into = feeders.filter((f) => f.zone_to === zid);
  const fixed = into.filter((f) => f.id === "P-HANDCOX");
  for (const f of fixed) f.q = f.plant.q;
  const rest = need - fixed.reduce((s, f) => s + f.q, 0);
  const free = into.filter((f) => !fixed.includes(f));
  const cap = free.reduce((s, f) => s + f.capacity, 0);
  for (const f of free) f.q = (rest * f.capacity) / cap;
}
for (const p of plants) {
  const medium = p.pumps.find((pp) => pp.zone_to === "central");
  if (!medium) continue;
  const others = feeders.filter(
    (f) => f.kind === "plant" && f.plant === p && f.id !== medium.id,
  );
  feeders.find((f) => f.id === medium.id).q =
    p.q - others.reduce((s, f) => s + f.q, 0);
}
inflow.set("central", zoneDemand.get("central") + outflowOf("central"));
const centralIn = feeders
  .filter((f) => f.zone_to === "central")
  .reduce((s, f) => s + f.q, 0);

// Network elements.
const junctions = []; // {id, pos, z, demand (m3/s), role, ...}
const pipes = []; // {id, from, to, lengthM, d, c, route, kind, ...}
const pumps = []; // {id, from, to, q, head, pos, ...}
const highGround = [];
const nodePos = new Map([
  ...[...tanks.values()].map((t) => [t.id, t.pos]),
  ...[...reservoirs.values()].map((r) => [r.id, r.pos]),
]);
const headOf = (id) =>
  tanks.get(id)?.head ?? reservoirs.get(id)?.head ?? fail(`No head for ${id}.`);

for (const r of reservoirs.values()) r.head = z(r.pos);
for (const t of tanks.values()) t.ground = z(t.pos);

const mainLength = (a, b, sameSite) =>
  sameSite ? 100 : km(a, b) * design.route_factor * 1000;

// Mains between tanks of one zone. Each tank's surplus under the flow plan (what its feeders
// bring less its demand and what its stations lift out) moves along a spanning tree of the
// zone's mains, each sized to carry its transfer at a head loss of at most
// `transfer_loss_m`; a main that closes a loop has the loop diameter.
const short = (id) => id.replace(/^T-/, "");
/** The junction at a tank's site: demand, pumps and mains meet there; the tank floats on it
 * through its fill line. */
const site = (tankId) => `D-${short(tankId)}`;
const surplus = new Map([...tanks.keys()].map((id) => [id, 0]));
for (const fd of feeders) {
  surplus.set(fd.to, surplus.get(fd.to) + fd.q);
  if (tanks.has(fd.from)) surplus.set(fd.from, surplus.get(fd.from) - fd.q);
}
for (const t of tanks.values()) surplus.set(t.id, surplus.get(t.id) - t.demand);
const loopsOut = source.loops.map((l) => ({ ...l, tree: false, q: 0 }));
for (const zid of zones.keys()) {
  const ids = [...tanks.values()]
    .filter((t) => t.zone === zid)
    .map((t) => t.id);
  if (!ids.length) continue;
  const seen = new Set([ids[0]]);
  const parent = new Map();
  const queue = [ids[0]];
  const orderZ = [];
  while (queue.length) {
    const u = queue.shift();
    orderZ.push(u);
    for (const l of loopsOut.filter(
      (x) => x.zone === zid && (x.from === u || x.to === u),
    )) {
      const v = l.from === u ? l.to : l.from;
      if (seen.has(v)) continue;
      seen.add(v);
      l.tree = true;
      parent.set(v, { u, l });
      queue.push(v);
    }
  }
  if (seen.size !== ids.length)
    fail(`Zone ${zid}: tanks not connected by its mains.`);
  const acc = new Map(ids.map((id) => [id, surplus.get(id)]));
  for (const v of orderZ.slice(1).reverse()) {
    const { u, l } = parent.get(v);
    // Flow from v to u is v's subtree surplus; in the main's own direction, from -> to.
    l.q = l.from === v ? acc.get(v) : -acc.get(v);
    acc.set(u, acc.get(u) + acc.get(v));
  }
  if (Math.abs(acc.get(ids[0])) > 1e-6)
    fail(`Zone ${zid}: the plan leaves ${acc.get(ids[0]).toFixed(4)} m3/s.`);
}
function sizeTransfer(q, lengthM, c) {
  for (let n = 1; ; n++)
    for (const d of design.diameters_in)
      if (friction(q / n, lengthM, d * IN, c) <= design.transfer_loss_m)
        return { pipes: n, d: d * IN, inches: d };
}
// Starting levels follow the transfers: in each zone the tank with the narrowest operating
// range starts midway in it, and the others at its head plus the design loss along the tree,
// so that every main carries its design transfer at the start.
for (const l of loopsOut) {
  const a = tankOf(l.from);
  const b = tankOf(l.to);
  l.lengthM = mainLength(a.pos, b.pos, l.same_site);
  l.c = hwC();
  l.size =
    l.tree && Math.abs(l.q) > 1e-9
      ? sizeTransfer(Math.abs(l.q), l.lengthM, l.c)
      : {
          pipes: 1,
          d: design.loop_diameter_in * IN,
          inches: design.loop_diameter_in,
        };
  l.loss = l.tree
    ? Math.sign(l.q) *
      friction(Math.abs(l.q) / l.size.pipes, l.lengthM, l.size.d, l.c)
    : 0;
}
const levelNotes = [];
for (const zid of zones.keys()) {
  const ids = [...tanks.values()].filter((t) => t.zone === zid);
  if (ids.length < 2) continue;
  // Heads relative to the first tank, from the design losses along the tree.
  const rel = new Map([[ids[0].id, 0]]);
  const stack = [ids[0].id];
  while (stack.length) {
    const u = stack.pop();
    for (const l of loopsOut.filter(
      (x) => x.tree && (x.from === u || x.to === u),
    )) {
      const v = l.from === u ? l.to : l.from;
      if (rel.has(v)) continue;
      // Flow from -> to loses l.loss: head(to) = head(from) - loss.
      rel.set(v, l.from === u ? rel.get(u) - l.loss : rel.get(u) + l.loss);
      stack.push(v);
    }
  }
  // The first tank's head that leaves every tank the most room to its limits (5 % and 95 %
  // of its depth).
  const room = (h0, t) => {
    const level = h0 + rel.get(t.id) - t.z;
    return Math.min(level - 0.05 * t.maxLevel, 0.95 * t.maxLevel - level);
  };
  const t0 = ids[0];
  let best = null;
  for (let k = 0; k <= 1000; k++) {
    const h0 = t0.z + (k / 1000) * t0.maxLevel;
    const m = Math.min(...ids.map((t) => room(h0, t)));
    if (!best || m > best.m) best = { h0, m };
  }
  if (best.m < 0)
    levelNotes.push(
      `zone ${zid}: no starting levels fit the transfers (short by ${(-best.m).toFixed(2)} m)`,
    );
  for (const t of ids) {
    const level = best.h0 + rel.get(t.id) - t.z;
    t.initLevel = Math.min(
      0.95 * t.maxLevel,
      Math.max(0.05 * t.maxLevel, level),
    );
    t.head = t.z + t.initLevel;
  }
  levelNotes.push(
    `zone ${zid}: least room at the start ${best.m.toFixed(2)} m`,
  );
}
const loopCount = new Map();
for (const l of loopsOut) {
  const a = tankOf(l.from);
  const b = tankOf(l.to);
  loopCount.set(l.zone, (loopCount.get(l.zone) ?? 0) + 1);
  let id = `L-${short(a.id)}-${short(b.id)}`;
  if (id.length > 27) id = `L-${l.zone.toUpperCase()}-${loopCount.get(l.zone)}`;
  const { lengthM, c, size: sz } = l;
  for (let i = 0; i < sz.pipes; i++)
    pipes.push({
      id: `${id}${sz.pipes > 1 ? `-${"ABCDEFGH"[i]}` : ""}`,
      from: site(a.id),
      to: site(b.id),
      lengthM,
      d: sz.d,
      inches: sz.inches,
      c,
      route: [a.pos, b.pos],
      kind: "loop",
      ends: `${a.name} to ${b.name}`,
      zone: l.zone,
      q: l.tree ? l.q / sz.pipes : null,
    });
  if (!l.same_site && fetching) for (const p of samples(a.pos, b.pos)) want(p);
}

for (const f of feeders) {
  const base = f.id.replace(/^P-/, "");
  const sitePos = placePos(f.place);
  const to = tankOf(f.to);
  const sameSite = f.place === to.place;
  const fromHead = headOf(f.from);
  const main =
    f.main === "M-JOLLYVILLE-TRANSMISSION"
      ? {
          id: f.main,
          lengthM: 6.6 * 1609.344,
          ...{ pipes: 1, d: 84 * IN, inches: 84 },
          c: hwC(2014),
          published: true,
        }
      : {
          id: `M-${base}`,
          lengthM: mainLength(sitePos, to.pos, sameSite),
          ...size(f.q),
          c: hwC(),
          published: false,
        };
  const hf = friction(f.q / main.pipes, main.lengthM, main.d, main.c);
  const need = to.head + hf - fromHead;
  const head = Math.max(need, design.min_pump_head_m);
  const excess = head - need;
  const outId = `J-${base}`;
  junctions.push({
    id: outId,
    pos: sitePos,
    z: z(sitePos),
    demand: 0,
    role: "pump outlet",
    pump: f.id,
  });
  pumps.push({
    id: f.id,
    from: tanks.has(f.from) ? site(f.from) : f.from,
    to: outId,
    q: f.q,
    head,
    need,
    pos: sitePos,
    feeder: f,
    name: places.get(f.place).name,
  });
  // A main ends at its tank, or, when its pump has head to spare, at a throttle pipe beside
  // the tank that stands for the flow control valve there (the 1994 plan names one at
  // Jollyville): at the receiving end the grade stays above the ground along the main.
  let end = site(to.id);
  if (excess > 1e-6) {
    const c = design.roughness.c_new;
    const L = 100;
    const d =
      ((10.667 * L * f.q ** 1.852) / (c ** 1.852 * excess)) ** (1 / 4.871);
    end = `J-${base}-V`;
    junctions.push({
      id: end,
      pos: to.pos,
      z: z(to.pos),
      demand: 0,
      role: "valve inlet",
      pump: f.id,
    });
    pipes.push({
      id: `V-${base}`,
      from: end,
      to: site(to.id),
      lengthM: L,
      d,
      c,
      route: [to.pos, to.pos],
      kind: "throttle",
      q: f.q,
      excess,
    });
  }
  for (let i = 0; i < main.pipes; i++)
    pipes.push({
      id: `${main.id}${main.pipes > 1 ? `-${"ABCDEFGH"[i]}` : ""}`,
      from: outId,
      to: end,
      lengthM: main.lengthM,
      d: main.d,
      inches: main.inches,
      c: main.c,
      route: [sitePos, to.pos],
      kind: "main",
      q: f.q / main.pipes,
      published: main.published,
      pump: f.id,
    });
  f.main = main;
  // Ground against the design grade along the main.
  if (!sameSite) {
    const startHead = fromHead + head;
    const endHead = to.head + excess;
    const pts = samples(sitePos, to.pos);
    pts.forEach((p, i) => {
      const grade = startHead + (i / (pts.length - 1)) * (endHead - startHead);
      if (fetching) want(p);
      const ground = elevation.get(key(p));
      if (ground !== undefined && ground > grade)
        highGround.push({
          main: main.id,
          lon: round(p.lon, 4),
          lat: round(p.lat, 4),
          ground,
          grade: round(grade, 1),
        });
    });
  }
}

// Delivery points: the junction at each tank's site, where the zone's demand there is drawn,
// with the tank on a fill line sized to lose `fill_loss_m` at its peak-hour swing (the 1994
// plan throttles the Center Street fill lines and the East Austin inlet). Without that
// resistance, tanks joined by large mains trade water faster than an hourly step resolves.
const pattern = source.demand.pattern.values;
const peakFactor = Math.max(...pattern);
for (const t of tanks.values()) {
  const pos = deliveryPos(t);
  const id = site(t.id);
  junctions.push({
    id,
    pos,
    z: z(pos),
    demand: t.demand,
    role: "delivery",
    tank: t,
    zone: t.zone,
  });
  const swing = Math.max(
    t.demand * (peakFactor - 1),
    design.fill_min_flow_m3_s,
  );
  const lengthM = km(t.pos, pos) * 1000;
  const c = design.roughness.c_new;
  const d =
    ((10.667 * lengthM * swing ** 1.852) / (c ** 1.852 * design.fill_loss_m)) **
    (1 / 4.871);
  pipes.push({
    id: `F-${short(t.id)}`,
    from: id,
    to: t.id,
    lengthM,
    d,
    c,
    route: [pos, t.pos],
    kind: "fill line",
    q: swing,
  });
}

if (fetching) {
  const missing = [...wanted.values()].filter((p) => !elevation.has(key(p)));
  if (missing.length) {
    await fetchElevations(missing);
    console.log("Run again without --fetch to build from the complete cache.");
    process.exit(0);
  }
}

// ---------------------------------------------------------------------------------------------
// Consistency: the plan balances, IDs fit EPANET, no feeder above its firm capacity.
const problems = [];
if (Math.abs(centralIn - inflow.get("central")) > 1e-6)
  problems.push(
    `Central: in ${centralIn.toFixed(4)}, needs ${inflow.get("central").toFixed(4)} m3/s`,
  );
for (const f of feeders)
  if (!(f.q > 0)) problems.push(`${f.id}: design flow ${f.q}`);
const allIds = [
  ...junctions,
  ...pipes,
  ...pumps,
  ...tanks.values(),
  ...reservoirs.values(),
].map((x) => x.id);
for (const id of allIds)
  if (id.length > 29) problems.push(`${id}: longer than its 30-column field`);
if (new Set(allIds).size !== allIds.length) problems.push("IDs repeat.");
if (Math.abs(pattern.reduce((a, b) => a + b, 0) / pattern.length - 1) > 1e-9)
  problems.push("The demand pattern does not average 1.");
if (problems.length)
  fail(`The flow plan is inconsistent:\n  ${problems.join("\n  ")}`);

// ---------------------------------------------------------------------------------------------
// Electricity: the bus that supplies each pump and plant.
function supplyBus(pos) {
  const best = loadBuses
    .map((b) => ({ b, d: km(pos, b) }))
    .sort((x, y) => x.d - y.d)[0];
  return {
    bus: best.b.id,
    kv: best.b.kv,
    bus_load_mw: best.b.pd,
    km: round(best.d, 2),
  };
}
const kw = (q, h) =>
  (RHO * G * q * h) / (design.efficiency_percent / 100) / 1000;

// ---------------------------------------------------------------------------------------------
// Writers
const LPS = (q) => q * 1000;
const f = (x, d = 3) => x.toFixed(d);
const pad = (s, n) => `${String(s).padEnd(n - 1)} `;
const L = [];
const w = (s = "") => L.push(s);
w("[TITLE]");
w(source.label);
w(
  "Austin, Texas trunk water network, built by scripts/datasets/texas-water.mjs from Austin Water's published documents.",
);
w(
  "Positions (C) OpenStreetMap contributors, ODbL. Elevations: USGS 3DEP 1/3 arc-second via OpenTopoData.",
);
w();
w("[JUNCTIONS]");
w(";ID                           Elev      Demand    Pattern");
for (const j of junctions)
  w(
    `${pad(j.id, 30)}${pad(f(j.z, 2), 10)}${pad(f(LPS(j.demand), 3), 10)}${j.demand ? "DAY" : ""}\t;${j.role}${j.tank ? `: ${zoneOf(j.zone).name}, ${j.tank.name}` : ""}`,
  );
w();
w("[RESERVOIRS]");
w(";ID                           Head");
for (const r of reservoirs.values())
  w(`${pad(r.id, 30)}${f(r.head, 2)}\t;${r.name} clearwell`);
w();
w("[TANKS]");
w(
  ";ID                           Elev      InitLvl   MinLvl    MaxLvl    Diam      MinVol",
);
for (const t of tanks.values())
  w(
    `${pad(t.id, 30)}${pad(f(t.z, 2), 10)}${pad(f(t.initLevel, 2), 10)}${pad("0.00", 10)}${pad(f(t.maxLevel, 2), 10)}${pad(f(t.diameter, 1), 10)}0\t;${t.name}, ${zoneOf(t.zone).name}, ${t.mg} MG`,
  );
w();
w("[PIPES]");
w(
  ";ID                           Node1                         Node2                         Length    Diam      C       Minor   Status",
);
for (const p of pipes)
  w(
    `${pad(p.id, 30)}${pad(p.from, 30)}${pad(p.to, 30)}${pad(f(p.lengthM, 0), 10)}${pad(f(p.d * 1000, 1), 10)}${pad(p.c, 8)}${pad("0", 8)}Open\t;${p.kind}${p.kind === "loop" ? `: ${p.ends}` : ""}`,
  );
w();
w("[PUMPS]");
w(
  ";ID                           Node1                         Node2                         Parameters",
);
for (const p of pumps)
  w(
    `${pad(p.id, 30)}${pad(p.from, 30)}${pad(p.to, 30)}HEAD C-${p.id.replace(/^P-/, "")}\t;${p.name}`,
  );
w();
w("[CURVES]");
w(";single-point pump curves at the design flow (L/s) and head (m)");
for (const p of pumps)
  w(
    `${pad(`C-${p.id.replace(/^P-/, "")}`, 30)}${pad(f(LPS(p.q), 2), 12)}${f(p.head, 2)}`,
  );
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
  ["Units", "LPS"],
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
w(";EPSG:4326 WGS 84");
const coord = (id, p) => w(`${pad(id, 30)}${f(p.lon, 5)}\t${f(p.lat, 5)}`);
for (const j of junctions) coord(j.id, j.pos);
for (const r of reservoirs.values()) coord(r.id, r.pos);
for (const t of tanks.values()) coord(t.id, t.pos);
w();
w("[END]");
const inp = `${L.join("\n")}\n`;

// GeoJSON: PowerIO's canonical layer (points are nodes, routes are links).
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
      kind: "source",
      name: r.name,
      capacity_mgd: r.plant.capacity_mgd,
      lake: r.plant.lake,
    }),
  ),
  ...[...tanks.values()].map((t) =>
    point(t.id, t.pos, {
      kind: "tank",
      name: t.name,
      zone: zoneOf(t.zone).name,
      storage_mg: t.mg,
      position_assumed: !!places.get(t.place).assumed,
    }),
  ),
  ...pumps.map((p) =>
    point(p.id, p.pos, {
      kind: "pump",
      name: p.name,
      from_zone: p.feeder.zone_from
        ? zoneOf(p.feeder.zone_from).name
        : "clearwell",
      to_zone: zoneOf(p.feeder.zone_to).name,
      design_mgd: round(p.q / MGD, 2),
      head_m: round(p.head, 1),
    }),
  ),
  ...junctions
    .filter((j) => j.role === "delivery")
    .map((j) =>
      point(j.id, j.pos, {
        kind: "delivery",
        name: j.tank.name,
        zone: zoneOf(j.zone).name,
        mgd: round(j.demand / MGD, 3),
      }),
    ),
  ...pipes
    .filter((p) => p.kind === "main" || p.kind === "loop")
    .map((p) => ({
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
        kind: p.kind,
        diameter_in: p.inches,
        length_km: round(p.lengthM / 1000, 2),
        design_mgd: p.q ? round(p.q / MGD, 2) : null,
        sourced: !!p.published,
        route_assumed: true,
      },
    })),
];
const geo = {
  type: "FeatureCollection",
  powerio_geo: { space: "geographic", crs: "EPSG:4326" },
  name: "Austin, Texas synthetic trunk water network",
  label: source.label,
  attribution:
    "© OpenStreetMap contributors (ODbL); USGS 3DEP via OpenTopoData; Austin Water published documents",
  features,
};
const jsonLines = (obj, arrays) =>
  `{\n${Object.entries(obj)
    .map(([k, v]) =>
      arrays.includes(k)
        ? `\t${JSON.stringify(k)}: [\n${v.map((x) => `\t\t${JSON.stringify(x)}`).join(",\n")}\n\t]`
        : `\t${JSON.stringify(k)}: ${JSON.stringify(v)}`,
    )
    .join(",\n")}\n}\n`;
const geoText = jsonLines(geo, ["features"]);

// The link to the power grid.
const deliveries = junctions.filter((j) => j.role === "delivery");
const extent = [...nodePos.values()];
const nearNetwork = (b) => extent.some((p) => km(p, b) <= 25);
const power = {
  label: source.label,
  grid: "Texas7k (ACTIVSg7000), Texas A&M University, synthetic",
  rule: source.power.connection.rule,
  efficiency_percent: design.efficiency_percent,
  pumps: pumps.map((p) => ({
    pump: p.id,
    station: p.name,
    from_zone: p.feeder.zone_from ?? "clearwell",
    to_zone: p.feeder.zone_to,
    design_mgd: round(p.q / MGD, 2),
    head_m: round(p.head, 1),
    design_kw: round(kw(p.q, p.head), 0),
    ...supplyBus(p.pos),
  })),
  plants: plants.map((p) => ({
    reservoir: p.reservoir,
    plant: p.id,
    name: p.name,
    capacity_mgd: p.capacity_mgd,
    design_mgd: round(p.q / MGD, 2),
    pumps: p.pumps.map((pp) => pp.id),
    pumping_kw: round(
      pumps
        .filter((x) => x.feeder.plant === p)
        .reduce((s, x) => s + kw(x.q, x.head), 0),
      0,
    ),
    treatment_kw: null,
    treatment_note:
      "Treatment and raw water pumping are not modelled: no public per-plant electricity figure was found.",
    ...supplyBus(p.pos),
  })),
  data_center_junctions: deliveries.map((j) => ({
    junction: j.id,
    name: j.tank.name,
    zone: zoneOf(j.zone).name,
    lon: j.pos.lon,
    lat: j.pos.lat,
    ...supplyBus(j.pos),
  })),
  by_bus: Object.fromEntries(
    buses
      .filter((b) => b.lat !== undefined && nearNetwork(b))
      .map((b) => {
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
const mainsKm = pipes
  .filter((p) => p.kind === "main" || p.kind === "loop")
  .reduce((s, p) => s + p.lengthM / 1000, 0);
const designSummary = {
  totals: {
    sources: reservoirs.size,
    tanks: tanks.size,
    junctions: junctions.length,
    delivery_points: deliveries.length,
    pipes: pipes.length,
    pumps: pumps.length,
    throttles: pipes.filter((p) => p.kind === "throttle").length,
    mains_km: round(mainsKm, 1),
  },
  demand: {
    published_mgd: source.demand.mgd,
    model_mgd: deliveries.reduce((s, j) => s + j.demand, 0) / MGD,
  },
  zones: [...zones.values()].map((zn) => ({
    id: zn.id,
    name: zn.name,
    hgl_ft: zn.hgl_ft,
    assumed: !!zn.assumed,
    storage_mg: zoneStorage.get(zn.id),
    demand_mgd: zoneDemand.get(zn.id) / MGD,
    inflow_mgd: inflow.get(zn.id) / MGD,
  })),
  plants: plants.map((p) => ({
    id: p.id,
    name: p.name,
    capacity_mgd: p.capacity_mgd,
    design_mgd: p.q / MGD,
  })),
  feeders: feeders.map((x) => ({
    id: x.id,
    from_zone: x.zone_from,
    to_zone: x.zone_to,
    design_mgd: x.q / MGD,
    firm_mgd:
      x.kind === "station" ? x.capacity / MGD : (x.firm_mgd_1994 ?? null),
    firm_basis: x.kind === "station" ? "2026" : x.firm_mgd_1994 ? "1994" : null,
    head_m: pumps.find((p) => p.id === x.id).head,
    need_m: pumps.find((p) => p.id === x.id).need,
    main: x.main.id,
    main_in: x.main.inches,
    main_pipes: x.main.pipes,
    main_km: x.main.lengthM / 1000,
  })),
  high_ground: highGround,
};

mkdirSync(out, { recursive: true });
const files = {
  "texas-water.inp": inp,
  "texas-water.geo.json": geoText,
  "texas-water-power.json": powerText,
};
for (const [name, text] of Object.entries(files))
  writeFileSync(resolve(out, name), text);

// Provenance: every source, every assumption, the hashes of what went in and came out.
const provenance = {
  label: source.label,
  script: "scripts/datasets/texas-water.mjs",
  script_sha256: sha256(readFileSync(scriptPath)),
  source: "scripts/datasets/texas-water-source.json",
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
  dated: source.zone_note,
  assumptions: {
    demand_split: source.demand.split_assumption,
    demand_pattern: source.demand.pattern.assumption,
    dispatch: source.dispatch.assumption,
    velocity: design.velocity_note,
    roughness: `${design.roughness.rule} ${design.roughness.unknown_note}`,
    routes: design.route_note,
    sources: design.source_note,
    tanks: design.tank_note,
    fill_lines: design.fill_note,
    pumps: design.pump_rule,
    efficiency: design.efficiency_note,
    pressure: design.pressure.note,
    places: Object.fromEntries(
      [...places]
        .filter(([, p]) => p.assumed)
        .map(([id, p]) => [id, p.assumed]),
    ),
    zones: Object.fromEntries(
      source.zones.filter((zn) => zn.assumed).map((zn) => [zn.id, zn.assumed]),
    ),
    tanks_individual: Object.fromEntries(
      source.tanks.filter((t) => t.assumed).map((t) => [t.id, t.assumed]),
    ),
    stations: Object.fromEntries(
      source.stations.filter((s) => s.assumed).map((s) => [s.id, s.assumed]),
    ),
    loops:
      "Mains between tanks of one zone are assumed: their existence follows from the zones being interconnected (extrev2023), their routes and sizes do not.",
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
  `${t.sources} sources, ${t.tanks} tanks, ${t.junctions} junctions, ${t.pipes} pipes (${t.throttles} throttles), ${t.pumps} pumps; ${t.mains_km} km of mains.`,
);
for (const x of designSummary.feeders)
  console.log(
    `  ${pad(x.id, 18)} ${pad(f(x.design_mgd, 1), 6)} MGD  head ${pad(f(x.head_m, 1), 6)} m (needs ${f(x.need_m, 1)})  firm ${x.firm_mgd ? f(x.firm_mgd, 1) : "-"}  main ${x.main_pipes}x${x.main_in}"`,
  );
for (const n of levelNotes) console.log(`  ${n}`);
if (highGround.length)
  console.log(
    `${highGround.length} main samples have ground above the design grade.`,
  );

// ---------------------------------------------------------------------------------------------
// Check: solve with tellegen-water and write the report.
if (args.includes("--check")) {
  const { writeReport } = await import("./texas-water-check.mjs");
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
    provenance,
    caseLoadMw,
    power,
    resultPath: args.includes("--result")
      ? resolve(args[args.indexOf("--result") + 1])
      : undefined,
  });
}
