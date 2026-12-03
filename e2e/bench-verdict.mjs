// The canvas speed gate's verdict, from the run files scripts/bench-gate.sh
// leaves in a folder: <row>-<base|head>-<n>.json, each one run of
// bench-canvas.mjs, and plan.json, the rows and runs the gate set out to make.
//
//     node e2e/bench-verdict.mjs /tmp/corelens-bench/<run>
//
// Every planned run is looked for. bench-canvas.mjs writes its run file only
// once the run is over, and the gate removes the file of a run that failed,
// so a run without one did not finish: its row cannot be compared, and the
// error in its log says why. Without a plan.json, every row found is expected
// to have as many runs on each side as the most any row has.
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
// be compared — missing, different rows, sizes, link lists or engines on the
// two sides, a run that did not draw everything, a gesture cut short or
// moving nothing, monitoring not running — are flagged.
//
// The plan's information rows (the 60-step continuity run of G1) are
// printed the same way after the gated rows, and nothing in them counts
// towards the verdict.
//
// Exits 1 when a line is worse than base or the runs cannot be compared, and
// with CHECK=1 also when head fails the budget. The `bench-` prefix keeps it
// out of scripts/run-harnesses.sh.
/* eslint-env node */
import { existsSync, readFileSync, readdirSync } from "node:fs";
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

const RUN_FILE = /^([A-Za-z0-9]+)-(base|head)-(\d+)\.json$/;
const runFiles = readdirSync(dir).filter((f) => RUN_FILE.test(f)).sort();
const planFile = join(dir, "plan.json");
let plan;
if (existsSync(planFile)) {
  plan = JSON.parse(readFileSync(planFile, "utf8"));
} else {
  if (runFiles.length === 0) {
    console.error(`no run files in ${dir}`);
    process.exit(2);
  }
  plan = {
    rows: [...new Set(runFiles.map((f) => f.match(RUN_FILE)[1]))],
    runs: Math.max(...runFiles.map((f) => Number(f.match(RUN_FILE)[3]))),
  };
  console.log(`no plan.json: expecting ${plan.runs} run(s) a side of ${plan.rows.join(", ")}, from the run files`);
}

/** What a failed run's log says went wrong: the message of the error Node
 *  stopped on (the line after the caret under the source it points at), or
 *  else the last line that is not Node's own. */
const logEnd = (name) => {
  let text;
  try {
    text = readFileSync(join(dir, `${name}.log`), "utf8");
  } catch {
    return null;
  }
  // eslint-disable-next-line no-control-regex
  const lines = text.replace(/\x1b\[[0-9;]*m/g, "").split("\n").map((l) => l.trim());
  const caret = lines.findLastIndex((l) => l === "^");
  const message = caret >= 0 ? lines.slice(caret + 1).find(Boolean) : null;
  const last = lines.filter((l) => l && l !== "}" && !/^Node\.js v\d/.test(l)).at(-1);
  return (message ?? last ?? "").slice(0, 200) || null;
};

const read = new Set();
/** A row's planned runs on both sides, and the ones that did not finish. */
function readRow(name, runs) {
  const entry = { base: [], head: [], config: { base: [], head: [] }, missing: [] };
  for (const side of ["base", "head"]) {
    for (let i = 1; i <= runs; i++) {
      const file = `${name}-${side}-${i}`;
      read.add(`${file}.json`);
      let j = null;
      let why = "no run file";
      try {
        j = JSON.parse(readFileSync(join(dir, `${file}.json`), "utf8"));
        if (!j.results?.[0]?.runs?.length) {
          why = "its run file holds no run";
          j = null;
        }
      } catch (e) {
        if (e.code !== "ENOENT") why = "its run file cannot be read";
      }
      if (!j) {
        const end = logEnd(file);
        entry.missing.push(`${side} run ${i}: did not finish (${why}${end ? `; its log says: ${end}` : ""})`);
        continue;
      }
      const r = j.results[0];
      r.runs.forEach((run, k) => entry[side].push({ ...run, run: r.runs.length === 1 ? i : `${i}.${k + 1}` }));
      entry.config[side].push(JSON.stringify({ ...j.config, runs: undefined, engine: j.engine, size: r.size }));
    }
  }
  return entry;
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

/** Prints one row and says what it found: the lines worse than base,
 *  whether the two sides can be compared at all, and the budget lines head
 *  fails. */
function report(row, title, runs, { base, head, config, missing }) {
  const found = { worse: 0, incomparable: false, budgetFail: 0 };
  console.log(`\n${title}: ${base.length} of ${runs} base runs and ${head.length} of ${runs} head runs`);
  const problems = [...missing];
  if (base.length === 0 && head.length === 0) problems.push("no run finished on either side");
  else if (base.length === 0 || head.length === 0) problems.push(`no ${base.length === 0 ? "base" : "head"} run finished`);
  if (new Set([...config.base, ...config.head]).size > 1) problems.push("the two sides were run with different settings");
  const sums = new Set([...base, ...head].map((r) => r.linkSum));
  if (sums.size > 1) problems.push(`different link lists (${[...sums].join(", ")})`);
  const first = config.head[0] ?? config.base[0];
  const settings = first ? JSON.parse(first) : {};
  const as = { steps: Number(settings.steps), monitor: Boolean(settings.monitor) };
  for (const [side, sideRuns] of [["base", base], ["head", head]]) {
    for (const v of judge(sideRuns, medians(sideRuns), as)) {
      if (!v.ok && v.line.startsWith("run ")) problems.push(`${side} ${v.line}: ${v.value}`);
    }
  }
  if (problems.length) {
    found.incomparable = true;
    console.log("  NOT COMPARABLE:");
    for (const p of problems) console.log(`    ${p}`);
  }
  if (base.length === 0 || head.length === 0) return found;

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
    if (verdict.startsWith("WORSE")) found.worse += 1;
    const sb = spread(base, get);
    const sh = spread(head, get);
    const sp = `${sb === null ? "-" : `${sb.toFixed(0)}%`} / ${sh === null ? "-" : `${sh.toFixed(0)}%`}`;
    console.log(`  ${name.padEnd(28)}${fmt(b).padStart(10)}${fmt(h).padStart(10)}${change.padStart(13)}   ${sp.padEnd(17)}  ${verdict}`);
  }
  console.log(`  head against the budget (median of ${head.length}):`);
  for (const v of judge(head, mh, as).filter((x) => !x.line.startsWith("run "))) {
    if (!v.ok) found.budgetFail += 1;
    console.log(`    ${v.ok ? "PASS" : "FAIL"}  ${v.line}: ${v.value} (limit ${v.limit})`);
  }
  return found;
}

let worse = 0;
let incomparable = 0;
let budgetFail = 0;
for (const row of plan.rows) {
  const found = report(row, row, plan.runs, readRow(row, plan.runs));
  worse += found.worse;
  incomparable += found.incomparable ? 1 : 0;
  budgetFail += found.budgetFail;
}
for (const info of plan.information ?? []) {
  report(info.name, `${info.name} (information, not gated: ${info.row} at ${info.steps} steps)`, info.runs, readRow(info.name, info.runs));
}
const unread = runFiles.filter((f) => !read.has(f));
if (unread.length) console.log(`\nnot in the plan, so not read: ${unread.join(", ")}`);

console.log("");
if (busyMachine) console.log("VERDICT: measured on a busy machine; cannot be compared");
if (incomparable) console.log(`VERDICT: ${incomparable} row(s) cannot be compared; see above`);
if (worse) console.log(`VERDICT: ${worse} line(s) worse than base`);
if (!incomparable && !worse && !busyMachine) console.log("VERDICT: no line worse than base");
console.log(`BUDGET: ${budgetFail ? `${budgetFail} line(s) over budget` : "every line within budget"}`);
process.exit(incomparable || busyMachine || worse || (process.env.CHECK === "1" && budgetFail) ? 1 : 0);
