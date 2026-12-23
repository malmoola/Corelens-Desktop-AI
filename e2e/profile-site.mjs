// Sums a CPU profile bench-site.mjs wrote (PROFILE=<scenario>
// PROFILE_OUT=file.cpuprofile) by source: self time by function and by
// package or file, and inclusive time by function, each mapped back to the
// source it was built from where the build left a map beside the script.
//
//     VITE_BENCH=1 npx vite build --minify false --sourcemap hidden --outDir /tmp/cv-count
//     npx vite preview --outDir /tmp/cv-count --port 4312
//     CV_URL=http://localhost:4312/ SCENARIOS=dragLeaf PROFILE=dragLeaf PROFILE_OUT=/tmp/drag.cpuprofile node e2e/bench-site.mjs
//     node e2e/profile-site.mjs /tmp/drag.cpuprofile /tmp/cv-count
//
// Imported by nothing; the `profile-` prefix keeps it out of
// scripts/run-harnesses.sh.
import { readFileSync, existsSync } from "node:fs";
import { join } from "node:path";
import { TraceMap, originalPositionFor } from "@jridgewell/trace-mapping";

const [file, dist, frames = "0"] = process.argv.slice(2);
if (!file) {
  console.error("usage: node e2e/profile-site.mjs <file.cpuprofile> [the build's folder] [frames of the gesture]");
  process.exit(2);
}
const profile = JSON.parse(readFileSync(file, "utf8"));
const maps = new Map();
const mapOf = (url) => {
  if (!maps.has(url)) {
    let m = null;
    try {
      const path = dist ? join(dist, new URL(url).pathname) : null;
      if (path && existsSync(`${path}.map`)) m = new TraceMap(readFileSync(`${path}.map`, "utf8"));
    } catch { /* named by script and line */ }
    maps.set(url, m);
  }
  return maps.get(url);
};
const short = (src) => {
  if (!src) return null;
  const s = src.replace(/^(\.\.\/)+/, "");
  const nm = /node_modules\/(?:.*node_modules\/)?(@[^/]+\/[^/]+|[^/]+)/.exec(s);
  if (nm) return nm[1];
  return s.replace(/^.*?\bsrc\//, "src/");
};
const where = (cf) => {
  if (!cf.url) return { fn: cf.functionName || "(anonymous)", src: `(${cf.functionName || "native"})`, line: 0, native: true };
  const m = mapOf(cf.url);
  if (m) {
    const o = originalPositionFor(m, { line: cf.lineNumber + 1, column: cf.columnNumber });
    if (o.source) return { fn: cf.functionName || o.name || "(anonymous)", src: short(o.source), line: o.line };
  }
  return { fn: cf.functionName || "(anonymous)", src: cf.url.split("/").pop(), line: cf.lineNumber + 1 };
};

const byId = new Map(profile.nodes.map((n) => [n.id, n]));
const selfUs = new Map();
profile.samples.forEach((id, i) => selfUs.set(id, (selfUs.get(id) ?? 0) + (profile.timeDeltas[i] ?? 0)));
const totalUs = [...selfUs.values()].reduce((a, b) => a + b, 0);
const at = new Map(profile.nodes.map((n) => [n.id, where(n.callFrame)]));
const key = (w) => `${w.fn}  ${w.src}${w.line ? `:${w.line}` : ""}`;

const selfFn = new Map();
const selfSrc = new Map();
for (const [id, us] of selfUs) {
  const w = at.get(id);
  selfFn.set(key(w), (selfFn.get(key(w)) ?? 0) + us);
  selfSrc.set(w.src, (selfSrc.get(w.src) ?? 0) + us);
}
// Inclusive, a function counted once per stack.
const incl = new Map();
const walk = (id, seen) => {
  const n = byId.get(id);
  const k = key(at.get(id));
  let sum = selfUs.get(id) ?? 0;
  const fresh = !seen.has(k);
  if (fresh) seen.add(k);
  for (const c of n.children ?? []) sum += walk(c, seen);
  if (fresh) { seen.delete(k); incl.set(k, (incl.get(k) ?? 0) + sum); }
  return sum;
};
walk(profile.nodes[0].id, new Set());

const n = Number(frames);
const ms = (us) => (us / 1000).toFixed(1).padStart(8);
const pct = (us) => `${((100 * us) / totalUs).toFixed(1).padStart(5)}%`;
const per = (us) => (n > 0 ? `  ${(us / 1000 / n).toFixed(2).padStart(6)} ms/frame` : "");
const idle = [...selfFn.entries()].filter(([k]) => k.startsWith("(idle)")).reduce((a, [, v]) => a + v, 0);
console.log(`sampled ${(totalUs / 1000).toFixed(0)} ms; idle ${(idle / 1000).toFixed(0)} ms; busy ${((totalUs - idle) / 1000).toFixed(0)} ms${n ? ` over ${n} frames` : ""}`);
console.log("\nself time by package or file:");
for (const [k, v] of [...selfSrc.entries()].sort((a, b) => b[1] - a[1]).slice(0, 28)) console.log(`${ms(v)} ms ${pct(v)}${per(v)}  ${k}`);
console.log("\nself time by function:");
for (const [k, v] of [...selfFn.entries()].sort((a, b) => b[1] - a[1]).slice(0, 40)) console.log(`${ms(v)} ms ${pct(v)}${per(v)}  ${k}`);
console.log("\ninclusive time by function (the app's own and React Flow's):");
const own = [...incl.entries()].filter(([k]) => /  (src\/|@xyflow|zustand|d3-|use-sync)/.test(k));
for (const [k, v] of own.sort((a, b) => b[1] - a[1]).slice(0, 50)) console.log(`${ms(v)} ms ${pct(v)}${per(v)}  ${k}`);
