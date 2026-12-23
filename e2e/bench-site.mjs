// Canvas benchmark on a site the size and shape a discovery draws (row S1).
//
// bench-canvas.mjs measures scale on a grid of neighbours; this measures the
// page a person works on after discovering a site, in the window as they
// have it: 150 devices and 190 links in a star (bench-project.mjs,
// `siteProject`), names of 30 to 45 characters, a drawing on most devices, a
// port name at both ends of every link, the Links legend, 336 monitored
// objects with checks not running, the inspector open on the selected
// device, the dock open on a finished collection run, the view at 60%.
//
//     VITE_BENCH=1 npx vite build --outDir /tmp/cv-dist
//     npx vite preview --outDir /tmp/cv-dist --port 4311
//     CV_URL=http://localhost:4311/ node e2e/bench-site.mjs
//     CV_URL=http://localhost:4311/ BROWSER=webkit node e2e/bench-site.mjs
//
// What is measured, per gesture: the intervals between the frames the page
// drew from the first input it handled to the frame after the last one, the
// frames over 50 ms among them, the long tasks the engine reports
// (Chromium), and how long after the last input was sent its frame was
// drawn. Input is sent at the pace a mouse sends it (PACE ms apart, 16 by
// default) whether or not the page keeps up, and the clock stops when the
// page has caught up, not a fixed time after the last input: an engine that
// queues input it has not handled yet is measured to the end of the queue.
//
// - SCENARIOS: which gestures, in order (all by default):
//   dragLeaf (one selected device with one link, panels open),
//   dragLeafClosed (the same with the inspector and the dock closed),
//   dragCore (a device with about seventy links), pan, zoom,
//   boxSelect (a box drawn round about thirty devices) and dragBox (those
//   thirty dragged as one).
// - STEPS (120): input events per gesture. PACE (16): ms between them.
//   STEPPED=1: each input waits for the frame the one before it was drawn
//   in, so every input is drawn and the mean interval is what one drawn
//   input costs. For an engine too slow to draw more than a few frames of a
//   paced gesture, where a mean over four frames says little.
// - ZOOM (0.6). SCALE (1): device pixel ratio; 2 is a Retina screen.
//   VIEWPORT (1728x1050): the window.
// - ART=0, LABELS=0, LEGEND=0, HOPS=0, PATH_TYPE: the page without its
//   drawings, port names, legend, line hops; or with another link shape.
// - PANELS=0: every gesture with the inspector and the dock closed.
//   INSPECTOR=0 or DOCK=0: one of them closed where both would be open.
//   DOCK_SIDE=right: the dock where Discover devices opens unless it was
//   moved (down the right); the row has it along the bottom.
// - COMMITS=1: React commits and the components rendered per input event
//   (names want an unminified build: `--minify false`).
// - PROFILE=<scenario> (Chromium): a CPU profile of that gesture, written to
//   PROFILE_OUT (a .cpuprofile); profile-site.mjs sums it by source.
// - TRACE=<scenario> (Chromium): the engine's trace of that gesture summed
//   by stage (script, style, layout, paint, layerize, raster, hit-test, GC).
// - CSS=…: a rule added before measuring. RUNS (1), OUT=file.json.
import { writeFileSync } from "node:fs";
import { SITE, siteCollection, siteLeaf, siteProject } from "./bench-project.mjs";
import {
  alignMark, domCensus, emptySpot, launch, legOffset, newBenchPage, openProject, paneCentre, panTo, phaseNamer, printStages, quiet, startTrace,
  stats, traceStages, viewOf,
} from "./bench-lib.mjs";

const env = process.env;
const URL = env.CV_URL ?? "http://localhost:5173/";
const flag = (v, d) => (v === undefined || v === "" ? d : v === "1" || v === "true");
const ALL = ["dragLeaf", "dragLeafClosed", "dragCore", "pan", "zoom", "boxSelect", "dragBox"];
const cfg = {
  scenarios: env.SCENARIOS ? env.SCENARIOS.split(",") : ALL,
  steps: Number(env.STEPS ?? 120),
  pace: Number(env.PACE ?? 16),
  stepped: env.STEPPED === "1",
  zoom: Number(env.ZOOM ?? 0.6),
  scale: Number(env.SCALE ?? 1),
  art: flag(env.ART, true),
  labels: flag(env.LABELS, true),
  legend: flag(env.LEGEND, true),
  hops: flag(env.HOPS, true),
  pathType: env.PATH_TYPE || "bezier",
  panels: flag(env.PANELS, true),
  inspector: flag(env.INSPECTOR, true),
  dock: flag(env.DOCK, true),
  dockSide: env.DOCK_SIDE || "bottom",
  commits: env.COMMITS === "1",
  profile: env.PROFILE || null,
  trace: env.TRACE === "all" ? "all" : env.TRACE || null,
  runs: Math.max(1, Number(env.RUNS ?? 1)),
  browser: env.BROWSER || "chromium",
  // The window of a 16-inch laptop at its default scaling, less its title bar.
  viewport: (([w, h]) => ({ width: Number(w), height: Number(h) }))((env.VIEWPORT || "1728x1050").split("x")),
};
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const r1 = (x) => (x === null || x === undefined || Number.isNaN(x) ? null : +x.toFixed(1));

/** Runs in the page before React loads: counts commits and the components
 *  each one rendered, through the hook React reports its commits to. */
function commitCounter() {
  const c = (window.__commits = { on: false, commits: 0, rendered: new Map() });
  const RENDERS = new Set([0, 1, 11, 14, 15]);
  const nameOf = (f) => {
    const t = f.type;
    const inner = t && typeof t === "object" ? (t.type ?? t.render ?? t) : t;
    return (inner && (inner.displayName || inner.name)) || (t && t.displayName) || "(anonymous)";
  };
  const walk = (f) => {
    for (; f; f = f.sibling) {
      const prev = f.alternate;
      if (RENDERS.has(f.tag) && (f.flags & 1) !== 0) {
        const n = nameOf(f);
        c.rendered.set(n, (c.rendered.get(n) ?? 0) + 1);
      }
      // A subtree React did not go into keeps the fibers it had.
      if (!prev || f.child !== prev.child) walk(f.child);
    }
  };
  window.__REACT_DEVTOOLS_GLOBAL_HOOK__ = {
    supportsFiber: true, renderers: new Map(), checkDCE() {}, inject() { return 1; },
    onCommitFiberUnmount() {}, onPostCommitFiberRoot() {}, onScheduleFiberRoot() {},
    onCommitFiberRoot(_id, root) {
      if (!c.on) return;
      c.commits += 1;
      try { walk(root.current.child); } catch { /* counting only */ }
    },
  };
  c.start = () => { c.commits = 0; c.rendered = new Map(); c.on = true; };
  c.stop = () => { c.on = false; return { commits: c.commits, rendered: [...c.rendered.entries()].sort((a, b) => b[1] - a[1]).slice(0, 40) }; };
}

/** Where a device is drawn, in page pixels, and whether it is in sight. */
const deviceAt = (page, id) => page.evaluate((id) => {
  const el = document.querySelector(`.react-flow__node[data-id="${id}"]`);
  if (!el) return null;
  // What a press lands on: the drawing, not the name under it.
  const r = (el.querySelector(".cv-glyph-hit, .cv-glyph-art") ?? el).getBoundingClientRect();
  return { id, x: r.x + r.width / 2, y: r.y + r.height / 2 };
}, id);

/** The zoom brought to `zoom` with the wheel, waiting for the page to go
 *  quiet after each turn however long the engine takes over it. */
async function zoomSet(page, zoom, at) {
  let perPx = 0.002;
  for (let i = 0; i < 24; i++) {
    const v = await viewOf(page);
    const need = Math.log2(zoom / v.zoom);
    if (Math.abs(need) < 0.0015) return v;
    const dy = Math.max(-1500, Math.min(1500, -need / perPx));
    // A turn of less than a pixel is one some engines do not deliver.
    if (Math.abs(dy) < 1) return v;
    await page.mouse.move(at.x, at.y);
    await page.mouse.wheel(0, dy);
    let w = v;
    for (let k = 0; k < 300 && Math.abs(w.zoom - v.zoom) < 1e-9; k++) { await sleep(50); w = await viewOf(page); }
    await quiet(page, 400);
    w = await viewOf(page);
    const got = Math.log2(w.zoom / v.zoom);
    if (Math.abs(got) > 1e-4 && Math.abs(dy) >= 1) perPx = Math.min(0.02, Math.max(0.0002, -got / dy));
  }
  throw new Error(`the zoom could not be brought to ${zoom}`);
}

/** Brings a device to a point of the window by panning. */
async function bring(page, id, to) {
  for (let i = 0; i < 3; i++) {
    const at = await deviceAt(page, id);
    if (Math.abs(at.x - to.x) < 2 && Math.abs(at.y - to.y) < 2) return;
    const v = await viewOf(page);
    await panTo(page, v.x + to.x - at.x, v.y + to.y - at.y, to);
  }
}

/**
 * One gesture, measured. `run(send)` makes it: every input goes through
 * `send`, which keeps the pace. `last` is the input type that ends it
 * (`pointerup`, or `wheel` for a zoom).
 */
async function measure(page, cdp, name, run, watch = ".react-flow__node.selected, .react-flow__viewport") {
  await page.evaluate((sel) => {
    window.__styleWrites = 0;
    window.__styleObs?.disconnect();
    window.__styleObs = new MutationObserver((list) => { window.__styleWrites += list.length; });
    for (const el of document.querySelectorAll(sel)) window.__styleObs.observe(el, { attributes: true, attributeFilter: ["style"] });
  }, watch);
  const metrics = async () => (cdp ? Object.fromEntries((await cdp.send("Performance.getMetrics")).metrics.map((m) => [m.name, m.value])) : null);
  if (cfg.commits) await page.evaluate(() => window.__commits.start());
  await page.evaluate(() => new Promise((resolve) => {
    const b = window.__bench;
    b.inputs = [];
    b.recording = true;
    b.frames = [];
    b.framesOn = true;
    b.longList = [];
    const tick = (t) => {
      if (!b.framesOn) return;
      b.frames.push(performance.now());
      if (b.frames.length === 1) resolve();
      requestAnimationFrame(tick);
    };
    requestAnimationFrame(tick);
  }));
  const profiling = cdp && cfg.profile === name;
  if (profiling) {
    await cdp.send("Profiler.enable");
    await cdp.send("Profiler.setSamplingInterval", { interval: 200 });
    await cdp.send("Profiler.start");
  }
  const stopTrace = cdp && (cfg.trace === name || cfg.trace === "all") ? await startTrace(cdp) : null;
  const markMs = stopTrace ? await alignMark(page) : 0;
  const m0 = await metrics();
  let sent = 0;
  let lastSentAt = 0;
  const started = Date.now();
  const send = async (fn) => {
    const due = started + sent * cfg.pace;
    const now = Date.now();
    if (now < due) await sleep(due - now);
    sent += 1;
    lastSentAt = Date.now();
    await fn();
    if (cfg.stepped) await page.evaluate(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r))));
  };
  await run(send);
  const sendMs = Date.now() - started;
  // Until the page has caught up: nothing new handled for 300 ms, a frame
  // drawn since the last input, and nothing keeping it busy.
  let state = null;
  for (let waited = 0; waited < 300_000; waited += 50) {
    state = await page.evaluate(() => {
      const b = window.__bench;
      const now = performance.now();
      const lastInput = b.inputs.length ? b.inputs[b.inputs.length - 1][1] : 0;
      const after = b.frames.filter((t) => t > lastInput).length;
      return { n: b.inputs.length, sinceInput: now - lastInput, framesAfter: after, sinceBusy: now - b.quietFrom() };
    });
    if (state.n > 0 && state.sinceInput >= 300 && state.framesAfter >= 3 && state.sinceBusy >= 300) break;
    await sleep(50);
  }
  const profile = profiling ? (await cdp.send("Profiler.stop")).profile : null;
  const events = stopTrace ? await stopTrace() : null;
  const m1 = await metrics();
  const got = await page.evaluate(() => {
    const b = window.__bench;
    b.framesOn = false;
    b.recording = false;
    window.__styleObs?.disconnect();
    return { frames: b.frames, inputs: b.inputs, long: b.longList, longtask: b.longtask, origin: performance.timeOrigin, writes: window.__styleWrites };
  });
  const commits = cfg.commits ? await page.evaluate(() => window.__commits.stop()) : null;
  if (profile && env.PROFILE_OUT) writeFileSync(env.PROFILE_OUT, JSON.stringify(profile));

  const pressAt = (got.inputs.find(([type]) => type === "pointerdown" || type === "wheel") ?? got.inputs[0])?.[1] ?? 0;
  const lastAt = got.inputs.length ? got.inputs[got.inputs.length - 1][1] : 0;
  // From the frame before the first input to the second frame after the last.
  let i0 = 0;
  while (i0 + 1 < got.frames.length && got.frames[i0 + 1] <= pressAt) i0++;
  let i1 = got.frames.findIndex((t) => t > lastAt);
  if (i1 < 0) i1 = got.frames.length - 1;
  i1 = Math.min(got.frames.length - 1, i1 + 1);
  const fr = got.frames.slice(i0, i1 + 1);
  const intervals = fr.slice(1).map((t, i) => t - fr[i]);
  const s = stats(intervals);
  const long = got.long.filter(([at]) => at >= pressAt - 20 && at <= fr[fr.length - 1]);
  const moves = got.inputs.filter(([type]) => type === "pointermove" || type === "wheel").length;
  const caughtUpAt = got.frames.find((t) => t > lastAt) ?? lastAt;
  const ms = (k) => (m0 && m1 ? Math.round((m1[k] - m0[k]) * 1000) : null);
  const stages = events
    ? traceStages(events, { markMs, from: fr[0], to: fr[fr.length - 1], frames: fr, namer: (i) => phaseNamer(got.frames, got.inputs).name(i + i0) })
    : null;
  return {
    stages,
    sent, handled: got.inputs.length, moves, styleWrites: got.writes,
    frames: s.frames, meanMs: s.meanMs, p95Ms: s.p95Ms, maxMs: s.maxMs,
    over50: intervals.filter((x) => x > 50).length, over100: intervals.filter((x) => x > 100).length,
    fps: s.frames ? r1((1000 * s.frames) / (fr[fr.length - 1] - fr[0])) : null,
    longTasks: got.longtask ? long.length : null,
    longTaskMs: got.longtask ? Math.round(long.reduce((a, [, d]) => a + d, 0)) : null,
    worstTaskMs: got.longtask ? Math.round(Math.max(0, ...long.map(([, d]) => d))) : null,
    sendMs,
    gestureMs: Math.round(fr[fr.length - 1] - fr[0]),
    // What one input cost from start to drawn, where every input was drawn
    // (STEPPED=1) or the page never caught up; otherwise the pace.
    perInputMs: moves ? r1((fr[fr.length - 1] - fr[0]) / moves) : null,
    // How long after the last input left the harness its frame was drawn.
    lagMs: Math.round(got.origin + caughtUpAt - lastSentAt),
    scriptMs: ms("ScriptDuration"), styleMs: ms("RecalcStyleDuration"), layoutMs: ms("LayoutDuration"), taskMs: ms("TaskDuration"),
    stylePasses: m0 ? m1.RecalcStyleCount - m0.RecalcStyleCount : null, layoutPasses: m0 ? m1.LayoutCount - m0.LayoutCount : null,
    commits: commits?.commits ?? null,
    rendered: commits?.rendered ?? null,
    worst: intervals.map((x, i) => ({ ms: r1(x), i })).sort((a, b) => b.ms - a.ms).slice(0, 5).map((x) => `${x.ms}@${x.i}`).join(" "),
  };
}

const moveBy = (dx, dy) => (i) => { const o = legOffset(i, 60); return { x: o * dx, y: o * dy }; };

const gestures = {
  async drag(page, from, send, steps, by = moveBy(5, 2.5)) {
    await page.mouse.move(from.x, from.y);
    await send(() => page.mouse.down());
    for (let i = 1; i <= steps; i++) {
      const o = by(i);
      await send(() => page.mouse.move(from.x + o.x, from.y + o.y));
    }
    await send(() => page.mouse.up());
  },
  async pan(page, from, send, steps) {
    await page.mouse.move(from.x, from.y);
    await send(() => page.mouse.down({ button: "middle" }));
    for (let i = 1; i <= steps; i++) {
      const o = legOffset(i, 60);
      await send(() => page.mouse.move(from.x - o * 5, from.y - o * 2.5));
    }
    await send(() => page.mouse.up({ button: "middle" }));
  },
  async zoom(page, at, send, steps) {
    await page.mouse.move(at.x, at.y);
    for (let i = 0; i < steps; i++) await send(() => page.mouse.wheel(0, Math.floor(i / 15) % 2 === 0 ? -40 : 40));
  },
};

async function panels(page, open) {
  const dock = page.locator(".cv-panel");
  const collapsed = (await page.locator(".cv-panel.is-collapsed").count()) > 0;
  const rail = page.locator(".cv-rail-right");
  const shown = (await rail.getAttribute("aria-expanded")) === "true";
  if (open && cfg.dock) {
    if (collapsed) await page.locator(".cv-panel.is-collapsed button", { hasText: "Show status and events" }).click();
    await dock.locator('button[role="tab"]', { hasText: "Discover devices" }).click();
    const adv = page.locator("details.cv-discover-advanced");
    if ((await adv.count()) && !(await adv.evaluate((el) => el.open))) await adv.locator("summary").click();
    // The finished run, chosen in the engine's own view.
    const runs = page.locator('[data-region="collect"] select', { has: page.locator('option[value="col-site"]') });
    if (await runs.count()) await runs.first().selectOption("col-site");
    await page.waitForSelector('[data-region="collect-tables"]', { timeout: 15_000 }).catch(() => {});
  } else if (!collapsed) {
    await dock.locator("button", { hasText: /^Hide$/ }).first().click();
  }
  if ((open && cfg.inspector) !== shown) await rail.click();
  await quiet(page, 500);
  return page.evaluate(() => ({
    inspector: (() => { const el = document.querySelector(".cv-inspector"); return el ? el.getBoundingClientRect().width > 40 : false; })(),
    inspectorTab: document.querySelector('.cv-inspector-tabs button[aria-selected="true"]')?.textContent ?? null,
    history: document.querySelectorAll(".cv-inspector .cv-history").length,
    dock: !document.querySelector(".cv-panel.is-collapsed"),
    dockTab: document.querySelector('.cv-panel button[role="tab"][aria-selected="true"]')?.textContent ?? null,
    tables: document.querySelectorAll('[data-region="collect-tables"] button').length,
    dockElements: document.querySelector(".cv-panel")?.getElementsByTagName("*").length ?? 0,
    drawn: document.querySelectorAll(".react-flow__node").length,
    links: document.querySelectorAll(".react-flow__edge").length,
    legend: document.querySelectorAll('[data-region="link-legend"]').length,
    dirty: window.__cvStore ? window.__cvStore.getState().dirty : null,
    probes: window.__cvStore ? window.__cvStore.getState().doc.probes.length : null,
    pane: (() => { const r = document.querySelector(".react-flow__pane").getBoundingClientRect(); return `${Math.round(r.width)}x${Math.round(r.height)}`; })(),
  }));
}

async function benchOnce(browser, engine, runNo) {
  const p = siteProject({ art: cfg.art, labels: cfg.labels, legend: cfg.legend, pathType: cfg.pathType, lineJumps: cfg.hops });
  const leaf = siteLeaf(p);
  const { context, page, cdp } = await newBenchPage(browser, engine, p, { label: `site, run ${runNo}`, answers: siteCollection(p.meta.id), scale: cfg.scale, viewport: cfg.viewport });
  if (cfg.commits) await page.addInitScript(commitCounter);
  await page.addInitScript((side) => {
    try { localStorage.setItem("corelens.view.dockPlacements", JSON.stringify({ crawl: side, discover: side })); } catch { /* the default */ }
  }, cfg.dockSide);
  try {
    await page.goto(URL, { waitUntil: "networkidle" });
    const open = await openProject(page, { nodes: p.document.nodes.length, edges: p.document.edges.length });
    await quiet(page, 500);
    let centre = await paneCentre(page);
    await zoomSet(page, cfg.zoom, centre);
    await quiet(page, 500);
    // A device moved a little: the project has unsaved changes.
    {
      const at = await deviceAt(page, "s-acc-000");
      if (at && at.x > centre.box.x + 20 && at.y > centre.box.y + 20) {
        await page.mouse.move(at.x, at.y); await page.mouse.down(); await page.mouse.move(at.x + 6, at.y + 4, { steps: 3 }); await page.mouse.up();
      } else if (await page.evaluate(() => Boolean(window.__cvStore))) {
        await page.evaluate(() => window.__cvStore.setState({ dirty: true }));
      }
      await quiet(page, 300);
    }
    const select = async (id) => {
      const at = await deviceAt(page, id);
      await page.mouse.click(at.x, at.y);
      await quiet(page, 300);
    };
    const stage = async (open, id) => {
      // The device in sight first, so it can be pressed; then the panels,
      // which change the size of the pane; then the device to its middle.
      centre = await paneCentre(page);
      await bring(page, id, centre);
      await select(id);
      const state = await panels(page, open);
      centre = await paneCentre(page);
      const v = await viewOf(page);
      if (Math.abs(v.zoom - cfg.zoom) > 0.002) await zoomSet(page, cfg.zoom, centre);
      await bring(page, id, centre);
      await quiet(page, 500);
      if (env.CSS) { await page.addStyleTag({ content: env.CSS }); await quiet(page, 300); }
      return state;
    };

    const out = {};
    let state = null;
    let census = null;
    for (const name of cfg.scenarios) {
      const shut = name === "dragLeafClosed" || !cfg.panels;
      if (name === "dragLeaf" || name === "dragLeafClosed") {
        state = await stage(!shut, leaf);
        census ??= await domCensus(page);
        const from = await deviceAt(page, leaf);
        await page.mouse.move(from.x, from.y);
        await quiet(page, 300);
        out[name] = { ...(await measure(page, cdp, name, (send) => gestures.drag(page, from, send, cfg.steps))), panels: state };
      } else if (name === "dragCore") {
        state = await stage(!shut, SITE.core);
        const from = await deviceAt(page, SITE.core);
        await page.mouse.move(from.x, from.y);
        await quiet(page, 300);
        out[name] = { ...(await measure(page, cdp, name, (send) => gestures.drag(page, from, send, cfg.steps))), panels: state };
      } else if (name === "pan" || name === "zoom") {
        state = await stage(!shut, leaf);
        const from = name === "pan" ? await emptySpot(page, centre) : centre;
        await page.mouse.move(from.x, from.y);
        await quiet(page, 300);
        out[name] = { ...(await measure(page, cdp, name, (send) => gestures[name](page, from, send, cfg.steps))), panels: state };
        const v = await viewOf(page);
        if (Math.abs(v.zoom - cfg.zoom) > 0.002) await zoomSet(page, cfg.zoom, centre);
      } else if (name === "boxSelect" || name === "dragBox") {
        state = await stage(!shut, leaf);
        // A box round about thirty devices: from empty canvas left of and
        // above the middle, over some five columns and four rows of the
        // page's grid (a device the box touches is caught).
        // Kept inside the pane: a box taken to its edge pans the page.
        const w = Math.min(6.5 * SITE.dx * cfg.zoom, centre.box.width * 0.8);
        const h = Math.min(4.5 * SITE.dy * cfg.zoom, centre.box.height * 0.8);
        const start = await emptySpot(page, { x: centre.x - w / 2, y: centre.y - h / 2 });
        const boxBy = (i) => ({ x: (w * Math.min(i, cfg.steps)) / cfg.steps, y: (h * Math.min(i, cfg.steps)) / cfg.steps });
        const box = (send) => gestures.drag(page, start, send, cfg.steps, boxBy);
        if (name === "boxSelect") {
          out[name] = { ...(await measure(page, cdp, name, box)), panels: state };
          out[name].selected = await page.locator(".react-flow__node.selected").count();
          await page.mouse.click(start.x, start.y);
        } else {
          await box(async (fn) => fn());
          await quiet(page, 500);
          const selected = await page.locator(".react-flow__node.selected").count();
          // Held by one of the selected devices, the one nearest the middle.
          const from = await page.evaluate(({ x, y }) => {
            let best = null;
            for (const el of document.querySelectorAll(".react-flow__node.selected")) {
              const r = (el.querySelector(".cv-glyph-hit, .cv-glyph-art") ?? el).getBoundingClientRect();
              const d = Math.hypot(r.x + r.width / 2 - x, r.y + r.height / 2 - y);
              if (!best || d < best.d) best = { d, x: r.x + r.width / 2, y: r.y + r.height / 2 };
            }
            return best;
          }, centre) ?? centre;
          await page.mouse.move(from.x, from.y);
          await quiet(page, 300);
          out[name] = { ...(await measure(page, cdp, name, (send) => gestures.drag(page, from, send, cfg.steps, moveBy(2, 1)))), panels: state, selected };
          await page.mouse.click(start.x - 4, start.y - 4);
        }
      }
      await quiet(page, 500);
      if (env.SHOTS) await page.screenshot({ path: `${env.SHOTS}/${cfg.browser}-${name}.png` });
    }
    return { run: runNo, engine, open, census, scenarios: out };
  } finally {
    await context.close();
  }
}

const fmt = (v) => (v === null || v === undefined ? "-" : String(v));
/** One line per gesture (BRIEF=1), for a table of experiments. */
function brief(name, s) {
  const per = (v) => (v === null || !s.frames ? "-" : (v / s.frames).toFixed(1));
  const st = s.stages?.perFrame;
  console.log(`BRIEF ${(env.TAG ?? "").padEnd(14)} ${name.padEnd(15)} mean ${fmt(s.meanMs).padStart(6)} p95 ${fmt(s.p95Ms).padStart(6)} worst ${fmt(s.maxMs).padStart(7)} fps ${fmt(s.fps).padStart(5)} ` +
    `>50 ${fmt(s.over50).padStart(3)}/${fmt(s.frames)} long ${fmt(s.longTasks)}/${fmt(s.longTaskMs)}ms perInput ${fmt(s.perInputMs)} lag ${s.lagMs} writes ${s.styleWrites}` +
    (s.taskMs !== null ? ` | per frame: script ${per(s.scriptMs)} style ${per(s.styleMs)} layout ${per(s.layoutMs)} rest ${per(s.taskMs - s.scriptMs - s.styleMs - s.layoutMs)}; script per input ${(s.scriptMs / Math.max(1, s.moves)).toFixed(1)}` : "") +
    (st ? ` | traced: paint ${st.paint} layerize ${st.layerize} raster ${st.raster} hit ${st["hit-test"]} gc ${st.gc}` : "") +
    (s.selected !== undefined ? ` | ${s.selected} selected` : "") + ` | pane ${s.panels?.pane}`);
}
function print(name, s) {
  if (env.BRIEF === "1") return brief(name, s);
  console.log(`  ${name.padEnd(15)} mean ${fmt(s.meanMs).padStart(6)}  p95 ${fmt(s.p95Ms).padStart(6)}  worst ${fmt(s.maxMs).padStart(7)} ms  ` +
    `${fmt(s.fps).padStart(5)} fps  >50ms ${fmt(s.over50).padStart(3)}  >100ms ${fmt(s.over100).padStart(3)}  of ${fmt(s.frames)} frames; ` +
    `long tasks ${fmt(s.longTasks)} (${fmt(s.longTaskMs)} ms, worst ${fmt(s.worstTaskMs)}); ` +
    `sent ${s.sent} in ${s.sendMs} ms, handled ${s.handled}, ${fmt(s.perInputMs)} ms an input, caught up ${s.lagMs} ms after the last; ${s.styleWrites} position writes${s.styleWrites === 0 ? " (NOTHING MOVED)" : ""}`);
  if (s.taskMs !== null) {
    console.log(`  ${"".padEnd(15)} main thread ${s.taskMs} ms: script ${s.scriptMs}, style ${s.styleMs} (${s.stylePasses} passes), layout ${s.layoutMs} (${s.layoutPasses} passes), ` +
      `the rest ${s.taskMs - s.scriptMs - s.styleMs - s.layoutMs}`);
  }
  if (s.stages) printStages(s.stages, "                  ");
  if (s.selected !== undefined) console.log(`  ${"".padEnd(15)} ${s.selected} devices selected`);
  if (s.commits !== null) {
    console.log(`  ${"".padEnd(15)} ${s.commits} React commits (${(s.commits / Math.max(1, s.moves)).toFixed(2)} per input); rendered, per input:`);
    console.log(`  ${"".padEnd(15)} ${s.rendered.slice(0, 24).map(([n, c]) => `${n} ${(c / Math.max(1, s.moves)).toFixed(1)}`).join(", ")}`);
  }
}

const { browser, engine } = await launch(cfg.browser);
const runs = [];
console.log(`S1: ${SITE.devices} devices, ${SITE.links} links, ${cfg.pathType}, art ${cfg.art ? "on" : "off"}, labels ${cfg.labels ? "on" : "off"}, ` +
  `legend ${cfg.legend ? "on" : "off"}, hops ${cfg.hops ? "on" : "off"}, zoom ${cfg.zoom}, window ${cfg.viewport.width}x${cfg.viewport.height} at scale ${cfg.scale}, ` +
  `${cfg.steps} steps ${cfg.stepped ? "each drawn before the next" : `${cfg.pace} ms apart`}, ${cfg.browser}`);
for (let i = 1; i <= cfg.runs; i++) {
  const r = await benchOnce(browser, engine, i);
  runs.push(r);
  const o = r.open;
  // Fitted to the window the page is below the zoom at which fans fold, so
  // it opens with fewer than every device drawn; at the row's zoom all are.
  console.log(`run ${i}/${cfg.runs}: open ${fmt(o.wallMs)} ms (${o.drawnNodes} of ${o.wantNodes} devices and ${o.drawnEdges} of ${o.wantEdges} links drawn at the fitted view)`);
  const c = r.census;
  if (c) console.log(`  dom ${c.all} elements, ${c.flow} in the flow; ${c.perDevice} per device, ${c.perLink} per link`);
  const st = Object.values(r.scenarios)[0]?.panels;
  if (st) console.log(`  window ${JSON.stringify(st)}`);
  for (const [name, s] of Object.entries(r.scenarios)) print(name, s);
}
await browser.close();
if (env.OUT) writeFileSync(env.OUT, `${JSON.stringify({ at: new Date().toISOString(), url: URL, engine, config: cfg, runs }, null, 2)}\n`);
