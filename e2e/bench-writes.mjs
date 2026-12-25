// What a write costs: the work the window does around the canvas when the
// document or the store changes, apart from painting.
//
// bench-site.mjs and bench-canvas.mjs measure frames while something moves.
// This measures the four things that write and move nothing, on the same
// pages: a click that selects a device, a device let go after a drag,
// a key typed into a field of the inspector, and checks running. For each:
// React commits, the components rendered, and the main thread's script
// time (Chromium's own count).
//
//     VITE_BENCH=1 npx vite build --outDir /tmp/cv-dist
//     npx vite preview --outDir /tmp/cv-dist --port 4311
//     CV_URL=http://localhost:4311/ node e2e/bench-writes.mjs
//
// - ROW: S1 (150 devices, 190 links, 336 checks, at 60%) or X1 (an estate
//   of 1,000 devices and 1,309 links with a check on each, at 100% on the
//   middle site).
// - ACTIONS: select,drop,type,checks,save (all by default). `save` is one
//   save of the project as autosave makes it, the backend stubbed: the
//   page's own part of it.
// - DOCK: discover (the dock on Discover devices with a finished run, as
//   bench-site has it), objects (the monitored objects' table), folded.
//   INSPECTOR=0: the inspector closed.
// - REPEAT (10): clicks and keys measured; DROPS (5); SECONDS (5) of checks.
// - PROFILE=select|drop|type|checks PROFILE_OUT=file.cpuprofile: a CPU
//   profile of that action, for profile-site.mjs.
// - Names of components want an unminified build (`--minify false`).
// - RUNS (1), OUT=file.json.
import { writeFileSync } from "node:fs";
import { SITE, scaleCore, scaleLeaf, scaleProject, siteCollection, siteLeaf, siteProject } from "./bench-project.mjs";
import {
  commitCounter, launch, newBenchPage, openProject, paneCentre, panTo, quiet, startSamples, stopSamples, viewOf, zoomTo, emptySpot,
} from "./bench-lib.mjs";

const env = process.env;
const URL = env.CV_URL ?? "http://localhost:5173/";
const cfg = {
  row: env.ROW ?? "S1",
  actions: (env.ACTIONS ?? "select,drop,type,checks,save").split(","),
  dock: env.DOCK ?? "discover",
  inspector: env.INSPECTOR !== "0",
  repeat: Number(env.REPEAT ?? 10),
  drops: Number(env.DROPS ?? 5),
  seconds: Number(env.SECONDS ?? 5),
  runs: Math.max(1, Number(env.RUNS ?? 1)),
  viewport: { width: 1728, height: 1050 },
};
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const r1 = (x) => +x.toFixed(1);

/** The page the row names, a check on every device, and what is pressed. */
function rowProject() {
  if (cfg.row === "S1") {
    const p = siteProject();
    return { p, zoom: 0.6, core: SITE.core, leaf: siteLeaf(p) };
  }
  const p = scaleProject(1000);
  const nodes = p.document.nodes;
  p.document.probes = nodes.filter((n) => n.type === "device").map((n, k) => ({
    id: `p-${n.id}`, projectId: p.meta.id, objectKind: "node", objectId: n.id, name: "ICMP", kind: "icmp",
    target: `198.51.${100 + Math.floor(k / 250)}.${1 + (k % 250)}`, intervalSeconds: 30, timeoutMs: 1000, failureThreshold: 3, recoveryThreshold: 2,
    enabled: true, maintenance: false, isPrimary: true,
  }));
  const mid = {
    x: (Math.min(...nodes.map((n) => n.position.x)) + Math.max(...nodes.map((n) => n.position.x))) / 2,
    y: (Math.min(...nodes.map((n) => n.position.y)) + Math.max(...nodes.map((n) => n.position.y))) / 2,
  };
  return { p, zoom: 1, core: scaleCore(p, mid), leaf: scaleLeaf(p, mid) };
}

const deviceAt = (page, id) => page.evaluate((id) => {
  const el = document.querySelector(`.react-flow__node[data-id="${id}"]`);
  if (!el) return null;
  const r = (el.querySelector(".cv-glyph-hit, .cv-glyph-art") ?? el).getBoundingClientRect();
  return { id, x: r.x + r.width / 2, y: r.y + r.height / 2 };
}, id);

/** Two devices with one link each, in sight and clear of the window's edges. */
const twoLeaves = (page, edges) => page.evaluate((edges) => {
  const degree = new Map();
  for (const [a, b] of edges) for (const end of [a, b]) degree.set(end, (degree.get(end) ?? 0) + 1);
  const pane = document.querySelector(".react-flow__pane").getBoundingClientRect();
  const out = [];
  for (const el of document.querySelectorAll(".react-flow__node")) {
    const id = el.getAttribute("data-id");
    if (degree.get(id) !== 1) continue;
    const r = (el.querySelector(".cv-glyph-hit, .cv-glyph-art") ?? el).getBoundingClientRect();
    const x = r.x + r.width / 2;
    const y = r.y + r.height / 2;
    if (x < pane.x + 70 || x > pane.right - 70 || y < pane.y + 70 || y > pane.bottom - 70) continue;
    if (document.elementFromPoint(x, y)?.closest(".react-flow__node") !== el) continue;
    out.push({ id, x, y, d: Math.hypot(x - (pane.x + pane.width / 2), y - (pane.y + pane.height / 2)) });
  }
  return out.sort((a, b) => a.d - b.d).slice(0, 2);
}, edges);

/** The dock and the inspector as the run wants them. */
async function panels(page) {
  const dock = page.locator(".cv-panel");
  const collapsed = (await page.locator(".cv-panel.is-collapsed").count()) > 0;
  if (cfg.dock === "folded") {
    if (!collapsed) await dock.locator("button", { hasText: /^Hide$/ }).first().click();
  } else {
    if (collapsed) await page.locator(".cv-panel.is-collapsed button", { hasText: "Show status and events" }).click();
    if (cfg.dock === "discover") {
      await dock.locator('button[role="tab"]', { hasText: "Discover devices" }).click();
      const adv = page.locator("details.cv-discover-advanced");
      if ((await adv.count()) && !(await adv.evaluate((el) => el.open))) await adv.locator("summary").click();
      const run = page.locator('[data-region="collect"] [data-region="run-timeline"] li[data-run="col-site"] .cv-timeline-run');
      if (await run.waitFor({ timeout: 5_000 }).then(() => true, () => false)) await run.click();
      await page.waitForSelector('[data-region="collect-tables"]', { timeout: 15_000 }).catch(() => {});
    } else {
      await dock.locator('button[role="tab"]').first().click();
    }
  }
  const rail = page.locator(".cv-rail-right");
  const shown = (await rail.getAttribute("aria-expanded")) === "true";
  if (cfg.inspector !== shown) await rail.click();
  await quiet(page, 500);
  return page.evaluate(() => ({
    inspector: (() => { const el = document.querySelector(".cv-inspector"); return el ? el.getBoundingClientRect().width > 40 : false; })(),
    dock: !document.querySelector(".cv-panel.is-collapsed"),
    dockTab: document.querySelector('.cv-panel button[role="tab"][aria-selected="true"]')?.textContent ?? null,
    drawn: document.querySelectorAll(".react-flow__node").length,
    links: document.querySelectorAll(".react-flow__edge").length,
    probes: window.__cvStore.getState().doc.probes.length,
  }));
}

/** What the page did between `start` and the value returned by it. */
async function counter(page, cdp, name = "") {
  const profiling = env.PROFILE === name && env.PROFILE_OUT;
  if (profiling) {
    await cdp.send("Profiler.enable");
    await cdp.send("Profiler.setSamplingInterval", { interval: 100 });
    await cdp.send("Profiler.start");
  }
  const metrics = async () => Object.fromEntries((await cdp.send("Performance.getMetrics")).metrics.map((m) => [m.name, m.value]));
  await page.evaluate(() => {
    window.__writes = 0;
    window.__unsub?.();
    window.__unsub = window.__cvStore.subscribe(() => { window.__writes += 1; });
    window.__commits.start();
  });
  const m0 = await metrics();
  return async (per) => {
    const m1 = await metrics();
    if (profiling) writeFileSync(env.PROFILE_OUT, JSON.stringify((await cdp.send("Profiler.stop")).profile));
    const got = await page.evaluate(() => {
      window.__unsub?.();
      window.__unsub = null;
      return { ...window.__commits.stop(400), writes: window.__writes };
    });
    const ms = (k) => (m1[k] - m0[k]) * 1000;
    return {
      per,
      commits: r1(got.commits / per),
      storeWrites: r1(got.writes / per),
      scriptMs: r1(ms("ScriptDuration") / per),
      styleLayoutMs: r1((ms("RecalcStyleDuration") + ms("LayoutDuration")) / per),
      taskMs: r1(ms("TaskDuration") / per),
      rendered: got.rendered.map(([n, c]) => [n, r1(c / per)]),
      renders: r1(got.rendered.reduce((a, [, c]) => a + c, 0) / per),
    };
  };
}
const frames = (page, n = 2) => page.evaluate((n) => new Promise((done) => {
  const step = (k) => (k === 0 ? done() : requestAnimationFrame(() => step(k - 1)));
  step(n);
}), n);

async function benchOnce(browser, engine, runNo) {
  const { p, zoom, core, leaf } = rowProject();
  const { context, page, cdp } = await newBenchPage(browser, engine, p, { label: `${cfg.row}, run ${runNo}`, answers: siteCollection(p.meta.id), viewport: cfg.viewport });
  await page.addInitScript(commitCounter);
  await page.addInitScript(() => {
    try { localStorage.setItem("corelens.view.dockPlacements", JSON.stringify({ crawl: "bottom", discover: "bottom" })); } catch { /* the default */ }
  });
  try {
    await page.goto(URL, { waitUntil: "networkidle" });
    await openProject(page, { nodes: p.document.nodes.length, edges: p.document.edges.length }, { part: cfg.row !== "S1" });
    await quiet(page, 500);
    const state = await panels(page);
    let centre = await paneCentre(page);
    await zoomTo(page, zoom, (await emptySpot(page, centre)) ?? centre);
    await quiet(page, 300);
    // The row's core, or the site's leaf, in the middle of the pane.
    const posOf = new Map(p.document.nodes.map((n) => [n.id, n.position]));
    const v = await viewOf(page);
    const anchor = posOf.get(leaf ?? core);
    await panTo(page, centre.box.width / 2 - (anchor.x + 38) * v.zoom, centre.box.height / 2 - (anchor.y + 38) * v.zoom, centre);
    await quiet(page, 500);
    centre = await paneCentre(page);
    const [a, b] = await twoLeaves(page, p.document.edges.map((e) => [e.source, e.target]));
    if (!a || !b) throw new Error("two devices with one link each are not in sight");
    const out = {};
    const settle = async () => { await frames(page, 2); await sleep(250); await quiet(page, 150); };
    // An autosave that falls due is let through before a measure starts, and
    // none falls due inside one: what a save costs is its own row.
    const saved = async () => {
      for (let i = 0; i < 80 && (await page.evaluate(() => window.__cvStore.getState().dirty)); i++) await sleep(100);
      await quiet(page, 200);
    };

    if (cfg.actions.includes("select")) {
      await page.mouse.click(a.x, a.y);
      await settle();
      await saved();
      const stop = await counter(page, cdp, "select");
      for (let i = 0; i < cfg.repeat; i++) {
        const at = i % 2 === 0 ? b : a;
        await page.mouse.click(at.x, at.y);
        await settle();
      }
      out.select = await stop(cfg.repeat);
    }

    if (cfg.actions.includes("drop")) {
      await page.mouse.click(a.x, a.y);
      await settle();
      let total = null;
      for (let i = 0; i < cfg.drops; i++) {
        await saved();
        const at = await deviceAt(page, a.id);
        const dx = i % 2 === 0 ? 30 : -30;
        await page.mouse.move(at.x, at.y);
        await page.mouse.down();
        for (let k = 1; k <= 6; k++) { await page.mouse.move(at.x + (dx * k) / 6, at.y + (10 * k) / 6); await frames(page, 1); }
        await sleep(200);
        const stop = await counter(page, cdp, i === 0 ? "drop" : "");
        await page.mouse.up();
        // The drop, and what follows it by itself within the second: the
        // registers settling, the sheet growing.
        await frames(page, 2);
        await sleep(900);
        const one = await stop(1);
        if (!total) total = { ...one, rendered: new Map(one.rendered) };
        else {
          for (const k of ["commits", "storeWrites", "scriptMs", "styleLayoutMs", "taskMs", "renders"]) total[k] += one[k];
          for (const [n, c] of one.rendered) total.rendered.set(n, (total.rendered.get(n) ?? 0) + c);
        }
      }
      for (const k of ["commits", "storeWrites", "scriptMs", "styleLayoutMs", "taskMs", "renders"]) total[k] = r1(total[k] / cfg.drops);
      total.rendered = [...total.rendered.entries()].map(([n, c]) => [n, r1(c / cfg.drops)]).sort((x, y) => y[1] - x[1]);
      total.per = cfg.drops;
      out.drop = total;
    }

    if (cfg.actions.includes("type") && cfg.inspector) {
      const at = await deviceAt(page, a.id);
      await page.mouse.click(at.x, at.y);
      await settle();
      await page.locator('.cv-inspector-tabs button[role="tab"]', { hasText: "Identity" }).click();
      const field = page.locator(".cv-inspector input.cv-input").first();
      await field.click();
      await page.keyboard.press("End");
      await settle();
      await saved();
      const stop = await counter(page, cdp, "type");
      for (let i = 0; i < cfg.repeat; i++) {
        await page.keyboard.type(String(i % 10));
        await frames(page, 2);
        await sleep(60);
      }
      out.type = await stop(cfg.repeat);
      out.type.field = await field.evaluate((el) => el.closest("label")?.querySelector(".cv-field-label")?.textContent ?? el.getAttribute("aria-label"));
      await page.locator('.cv-inspector-tabs button[role="tab"]', { hasText: "Status" }).click();
      await settle();
    }

    if (cfg.actions.includes("checks")) {
      await saved();
      // Every check answering once in five seconds.
      const perSecond = Math.max(10, Math.round(p.document.probes.length / 5));
      await startSamples(page, perSecond);
      await sleep(6500);
      const stop = await counter(page, cdp, "checks");
      await sleep(cfg.seconds * 1000);
      out.checks = { ...(await stop(cfg.seconds)), resultsPerSecond: perSecond };
      await stopSamples(page);
      await page.evaluate(() => window.__cvStore.setState({ session: { id: null, state: "stopped", startedAt: null } }));
      await settle();
    }

    if (cfg.actions.includes("save")) {
      await saved();
      // Twenty steps to undo, as an hour's work leaves.
      for (let i = 0; i < 20; i++) {
        await page.evaluate((id) => {
          const s = window.__cvStore.getState();
          s.commit();
          s.updateNodeData(id, { description: `bench ${Math.random()}` });
        }, a.id);
      }
      await frames(page, 2);
      const stop = await counter(page, cdp, "save");
      await page.evaluate(() => window.__cvStore.getState().saveProject({ auto: true }));
      await frames(page, 2);
      await sleep(300);
      out.save = await stop(1);
    }
    return { run: runNo, state, actions: out };
  } finally {
    await context.close();
  }
}

const { browser, engine } = await launch("chromium");
const runs = [];
console.log(`${cfg.row}: dock ${cfg.dock}, inspector ${cfg.inspector ? "open" : "closed"}; per click, per drop, per key, per second of checks, per save`);
for (let i = 1; i <= cfg.runs; i++) {
  const r = await benchOnce(browser, engine, i);
  runs.push(r);
  console.log(`run ${i}/${cfg.runs}: ${JSON.stringify(r.state)}`);
  for (const [name, s] of Object.entries(r.actions)) {
    console.log(`  ${name.padEnd(7)} commits ${String(s.commits).padStart(6)}  renders ${String(s.renders).padStart(7)}  store writes ${String(s.storeWrites).padStart(5)}  ` +
      `script ${String(s.scriptMs).padStart(7)} ms  style+layout ${String(s.styleLayoutMs).padStart(6)} ms  task ${String(s.taskMs).padStart(7)} ms` +
      (s.resultsPerSecond ? `  (${s.resultsPerSecond} results a second)` : "") + (s.field ? `  (field: ${s.field})` : ""));
    if (env.NAMES !== "0") console.log(`          ${s.rendered.slice(0, Number(env.NAMES ?? 26)).map(([n, c]) => `${n} ${c}`).join(", ")}`);
  }
}
await browser.close();
if (env.OUT) writeFileSync(env.OUT, `${JSON.stringify({ at: new Date().toISOString(), url: URL, config: cfg, runs }, null, 2)}\n`);
