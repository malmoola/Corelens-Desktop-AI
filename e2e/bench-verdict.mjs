// The canvas speed gate's verdict, from the run files scripts/bench-gate.sh
// leaves in a folder: <row>-<base|head>-<n>.json, each one run of
// bench-canvas.mjs.
//
//     node e2e/bench-verdict.mjs /tmp/corelens-bench/<run>
//
// Per row it prints base and head side by side (the median of each side's
// runs), how far each side's runs spread, and what changed:
//
// - open, a mean and busy time are worse when head is above base by more
//   than the noise band (BAND, in per cent, 10 unless measured; BAND_FILE
//   can give one per line as { "G1 drag mean": 12, ... }), and better when
//   below it by as much;
// - a p95, a worst, press or release frame is worse when head is more than
//   one frame step (16.7 ms, + 1 ms) above base, and better when a step
//   below: frames are paced at 60 Hz, so these move in whole steps.
//
// Then the budget lines on head (bench-lib.mjs, `judge`). Runs that cannot
// be compared — different rows, sizes, link lists or engines on the two
// sides, a run that did not draw everything, a gesture cut short or moving
// nothing, monitoring not running — are flagged.
//
// Exits 1 when a line is worse than base or the runs cannot be compared, and
// with CHECK=1 also when head fails the budget. The `bench-` prefix keeps it
// out of scripts/run-harnesses.sh.
/* eslint-env node */
import { readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";
import { FRAME_MS, judge, kindOf, medians } from "./bench-lib.mjs";

const dir = process.argv[2];
if (!dir) {
  console.error("usage: node e2e/bench-verdict.mjs <folder of run files>");
  process.exit(2);
}
const BAND = Number(process.env.BAND ?? 10);
const bands = process.env.BAND_FILE ? JSON.parse(readFileSync(process.env.BAND_FILE, "utf8")) : {};
const STEP = FRAME_MS + 1;

const files = readdirSync(dir).filter((f) => /^[A-Za-z0-9]+-(base|head)-\d+\.json$/.test(f)).sort();
const rows = new Map();
for (const f of files) {
  const [row, side] = f.split("-");
  const j = JSON.parse(readFileSync(join(dir, f), "utf8"));
  const r = j.results?.[0];
  if (!r) continue;
  if (!rows.has(row)) rows.set(row, { base: [], head: [], config: { base: [], head: [] } });
  const entry = rows.get(row);
  for (const run of r.runs) entry[side].push({ ...run, run: entry[side].length + 1 });
  entry.config[side].push(JSON.stringify({ ...j.config, runs: undefined, engine: j.engine, size: r.size }));
}
if (rows.size === 0) {
  console.error(`no run files in ${dir}`);
  process.exit(2);
}
const busyMachine = readdirSync(dir).includes("BUSY");
if (busyMachine) console.log("THE MACHINE WAS BUSY WHILE THESE RAN (BENCH_ANYWAY=1): nothing below is a measurement");

const pct = (a, b) => (a === null || b === null || b === 0 ? null : (100 * (a - b)) / b);
const fmt = (v, unit = "") => (v === null || v === undefined ? "-" : `${v}${unit}`);
/** How far a side's runs spread: (max − min) / median, in per cent. */
const spread = (runs, get) => {
  const v = runs.map(get).filter((x) => typeof x === "number").sort((a, b) => a - b);
  if (v.length < 2) return null;
  const m = v[v.length >> 1];
  return m ? (100 * (v[v.length - 1] - v[0])) / m : null;
};

let worse = 0;
let incomparable = 0;
let budgetFail = 0;
for (const [row, { base, head, config }] of rows) {
  const steps = Number(JSON.parse(config.head[0] ?? config.base[0]).steps);
  const monitor = Boolean(JSON.parse(config.head[0] ?? config.base[0]).monitor);
  console.log(`\n${row}: ${base.length} base and ${head.length} head runs`);
  const problems = [];
  if (base.length === 0 || head.length === 0) problems.push("one side has no runs");
  if (new Set([...config.base, ...config.head]).size > 1) problems.push("the two sides were run with different settings");
  const sums = new Set([...base, ...head].map((r) => r.linkSum));
  if (sums.size > 1) problems.push(`different link lists (${[...sums].join(", ")})`);
  for (const [side, runs] of [["base", base], ["head", head]]) {
    for (const v of judge(runs, medians(runs), { steps, monitor })) {
      if (!v.ok && v.line.startsWith("run ")) problems.push(`${side} ${v.line}: ${v.value}`);
    }
  }
  if (problems.length) {
    incomparable += 1;
    console.log("  NOT COMPARABLE:");
    for (const p of problems) console.log(`    ${p}`);
  }
  if (base.length === 0 || head.length === 0) continue;

  const mb = medians(base);
  const mh = medians(head);
  const lines = [["open", mb.openMs, mh.openMs, "band", (r) => r.open.wallMs]];
  for (const name of Object.keys(mh.scenarios)) {
    if (name === "idle" || !mb.scenarios[name]) continue;
    const b = mb.scenarios[name];
    const h = mh.scenarios[name];
    const get = (k) => (r) => r.scenarios[name]?.[k];
    lines.push([`${name} mean`, b.meanMs, h.meanMs, "band", get("meanMs")]);
    lines.push([`${name} p95`, b.p95Ms, h.p95Ms, "step", get("p95Ms")]);
    if (kindOf(name) === "drag") {
      lines.push([`${name} worst`, b.maxMs, h.maxMs, "step", get("maxMs")]);
      lines.push([`${name} press`, b.pressMs, h.pressMs, "step", get("pressMs")]);
      lines.push([`${name} release`, b.releaseMs, h.releaseMs, "step", get("releaseMs")]);
    } else {
      lines.push([`${name} worst after first`, b.worstAfterFirstMs, h.worstAfterFirstMs, "step", get("worstAfterFirstMs")]);
    }
    lines.push([`${name} busy`, b.busyMs, h.busyMs, "band", get("busyMs")]);
  }
  console.log(`  ${"line".padEnd(28)}${"base".padStart(10)}${"head".padStart(10)}${"change".padStart(13)}   spread base/head   verdict`);
  for (const [name, b, h, rule, get] of lines) {
    let verdict = "same";
    let change = "-";
    if (b === null || h === null) verdict = "not measured";
    else if (rule === "band") {
      const band = bands[`${row} ${name}`] ?? BAND;
      const d = pct(h, b);
      change = d === null ? "-" : `${d >= 0 ? "+" : ""}${d.toFixed(1)}%`;
      if (d !== null && d > band) verdict = `WORSE (band ${band}%)`;
      else if (d !== null && d < -band) verdict = "better";
    } else {
      const d = h - b;
      change = `${d >= 0 ? "+" : ""}${(d / FRAME_MS).toFixed(1)} steps`;
      if (d > STEP) verdict = "WORSE (more than a frame step)";
      else if (d < -(FRAME_MS - 1)) verdict = "better";
    }
    if (verdict.startsWith("WORSE")) worse += 1;
    const sb = spread(base, get);
    const sh = spread(head, get);
    const sp = `${sb === null ? "-" : `${sb.toFixed(0)}%`} / ${sh === null ? "-" : `${sh.toFixed(0)}%`}`;
    console.log(`  ${name.padEnd(28)}${fmt(b).padStart(10)}${fmt(h).padStart(10)}${change.padStart(13)}   ${sp.padEnd(17)}  ${verdict}`);
  }
  console.log(`  head against the budget (median of ${head.length}):`);
  for (const v of judge(head, mh, { steps, monitor }).filter((x) => !x.line.startsWith("run "))) {
    if (!v.ok) budgetFail += 1;
    console.log(`    ${v.ok ? "PASS" : "FAIL"}  ${v.line}: ${v.value} (limit ${v.limit})`);
  }
}

console.log("");
if (busyMachine) console.log("VERDICT: measured on a busy machine; cannot be compared");
if (incomparable) console.log(`VERDICT: ${incomparable} row(s) cannot be compared; see above`);
if (worse) console.log(`VERDICT: ${worse} line(s) worse than base`);
if (!incomparable && !worse && !busyMachine) console.log("VERDICT: no line worse than base");
console.log(`BUDGET: ${budgetFail ? `${budgetFail} line(s) over budget` : "every line within budget"}`);
process.exit(incomparable || busyMachine || worse || (process.env.CHECK === "1" && budgetFail) ? 1 : 0);
