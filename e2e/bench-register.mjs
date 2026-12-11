// Address register benchmark: how long the register screen takes to open on
// a large register, and how long one edit takes to show while it is open.
// Reported, never asserted: the numbers are for comparing two builds on the
// same machine.
//
// The register is invented (src/lib/ipamScale.fixture.ts): addresses in
// 198.18.0.0/15, the benchmarking range, devices named BENCH-00001 and so on.
//
// Against a production build, which is the one to measure; VITE_BENCH=1
// leaves the store reachable so the edits can be made through it:
//
//     VITE_BENCH=1 npx vite build --outDir /tmp/cv-bench
//     npx vite preview --outDir /tmp/cv-bench --port 4174
//     CV_URL=http://localhost:4174/ SIZES=2000x20000 RUNS=5 node e2e/bench-register.mjs
//
// SIZES is a list of <subnets>x<addresses> (default 500x5000,2000x20000);
// RUNS edits of each kind are made (default 5) and the median and slowest
// printed. OUT=file.json writes every number.
//
// What is timed, each from the moment it is asked for to the first frame
// painted after it:
// - open: pressing Addresses until the subnet tree has its rows;
// - edit register: renaming a subnet, which changes the register;
// - edit page: renaming a device, which changes the pages the register
//   reads its addresses from;
// - edit elsewhere: changing a check's interval, which changes neither.
import { build } from "esbuild";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

import { chromium } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;
const RUNS = Math.max(Number(process.env.RUNS ?? 5) || 5, 1);
const SIZES = (process.env.SIZES ?? "500x5000,2000x20000")
  .split(",")
  .map((s) => s.trim().split("x").map(Number))
  .filter(([s, a]) => s > 0 && a > 0);

async function generator() {
  const dir = mkdtempSync(join(tmpdir(), "bench-register-"));
  try {
    const out = join(dir, "fixture.mjs");
    await build({
      stdin: { contents: "export { scaleRegister } from './src/lib/ipamScale.fixture';", resolveDir: resolve(dirname(fileURLToPath(import.meta.url)), ".."), loader: "ts" },
      bundle: true, format: "esm", platform: "node", outfile: out, logLevel: "error",
    });
    return (await import(pathToFileURL(out).href)).scaleRegister;
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
}

const median = (xs) => [...xs].sort((a, b) => a - b)[Math.floor(xs.length / 2)];
const fmt = (xs) => `median ${median(xs).toFixed(0)} ms, slowest ${Math.max(...xs).toFixed(0)} ms`;

const scaleRegister = await generator();
const browser = await chromium.launch();
const results = [];

for (const [subnets, addresses] of SIZES) {
  const { nodes, ipam } = scaleRegister({ subnets, addresses });
  // Laid out on a grid, so the canvas behind the register is an ordinary one.
  nodes.forEach((n, i) => { n.position = { x: (i % 40) * 160, y: Math.floor(i / 40) * 140 }; n.width = 76; n.height = 76; });
  const probe = { id: "bench-probe", objectId: nodes[0].id, kind: "icmp", target: "198.18.0.1", enabled: false, intervalMs: 5000, timeoutMs: 1000, failureThreshold: 3 };
  const project = {
    meta: { id: "bench-register", name: "Register bench", customer: "", site: "", ticket: "", engineer: "", description: "", createdAt: NOW, updatedAt: NOW, archived: false },
    documentVersion: 1,
    document: { nodes, edges: [], probes: [probe], canvas: {}, ipam },
  };

  const page = await browser.newPage({ viewport: { width: 1600, height: 1000 } });
  page.on("pageerror", (e) => console.log("  PAGE EXCEPTION:", String(e).slice(0, 300)));
  await page.addInitScript(({ p }) => {
    let next = 1;
    window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
    window.__TAURI_INTERNALS__ = {
      transformCallback() { return next++; },
      invoke(cmd) {
        if (cmd === "plugin:event|listen") return Promise.resolve(next++);
        const meta = { id: p.meta.id, name: p.meta.name, customer: "", site: "", ticket: "", engineer: "", description: "", created_at: p.meta.createdAt, updated_at: p.meta.updatedAt, archived: false };
        if (cmd === "list_projects") return Promise.resolve([meta]);
        if (cmd === "load_project") return Promise.resolve({ meta, document_version: p.documentVersion, document: p.document });
        if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1" });
        return Promise.resolve([]);
      },
    };
    // The time from now to the first frame painted after the work it starts.
    window.__painted = (t0) => new Promise((done) => requestAnimationFrame(() => setTimeout(() => done(performance.now() - t0), 0)));
  }, { p: project });

  await page.goto(URL, { waitUntil: "networkidle" });
  await page.locator(".cv-project-open").first().click();
  await page.waitForFunction(() => Boolean(window.__cvStore?.getState().meta), null, { timeout: 240_000 }).catch(() => undefined);
  if (!(await page.evaluate(() => Boolean(window.__cvStore)))) {
    console.log("the store is not reachable: build with VITE_BENCH=1 or use the dev server");
    process.exit(1);
  }
  await page.waitForTimeout(1000);

  const t0 = Date.now();
  await page.locator(".cv-nav-item", { hasText: /^Addresses$/ }).click();
  await page.locator('[data-region="subnet-tree"] .cv-subnet-row:not(.is-all)').first().waitFor({ timeout: 240_000 });
  const openMs = Date.now() - t0;
  await page.waitForTimeout(500);

  const edit = (kind, i) => page.evaluate(({ kind, i }) => {
    const store = window.__cvStore.getState();
    const t0 = performance.now();
    if (kind === "register") {
      const s = store.doc.ipam.subnets[i % store.doc.ipam.subnets.length];
      store.updateIpamSubnet(s.id, { name: `RENAMED-${i}` });
    } else if (kind === "page") {
      const n = store.doc.pages[0].nodes[i % store.doc.pages[0].nodes.length];
      store.updateNodeData(n.id, { label: `BENCH-RENAMED-${i}` });
    } else {
      store.upsertProbe({ ...store.doc.probes[0], intervalMs: 5000 + i });
    }
    return window.__painted(t0);
  }, { kind, i });

  const row = { subnets, addresses, openMs, register: [], page: [], elsewhere: [] };
  for (let i = 0; i < RUNS; i++) {
    for (const kind of ["register", "page", "elsewhere"]) {
      row[kind].push(await edit(kind, i));
      await page.waitForTimeout(200);
    }
  }
  results.push(row);
  console.log(`${subnets} subnets, ${addresses} addresses`);
  console.log(`  open the register: ${openMs} ms`);
  console.log(`  edit the register: ${fmt(row.register)}`);
  console.log(`  edit a page:       ${fmt(row.page)}`);
  console.log(`  edit elsewhere:    ${fmt(row.elsewhere)}`);
  await page.close();
}

await browser.close();
if (process.env.OUT) writeFileSync(process.env.OUT, JSON.stringify(results, null, 2));
