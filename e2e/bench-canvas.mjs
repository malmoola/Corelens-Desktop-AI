// Canvas benchmark: opening, idle, pan, zoom and drag, each measured
// separately — a change that wins on idle and loses on drag is not a win (the
// protocol).
//
// The diagram is invented (bench-project.mjs): devices named BENCH-00001… on
// a grid, linked in fixed passes. Nothing about a real network.
//
// What is measured is the browser's frame pacing while each scenario runs:
// requestAnimationFrame intervals, so a frame the main thread was too busy to
// paint shows as a long interval. Headless Chromium paces at 60 Hz, so ~16.7 ms
// is the floor and every interval is close to a whole number of 16.7 ms steps.
// Numbers are for comparing builds on the same machine, not absolute truths
// about any other.
//
//     npm run dev            # in another terminal
//     SIZES=1000,5000 OUT=bench.json node e2e/bench-canvas.mjs
//
// With none of the options below set, it runs and prints what it always did:
// 1,000, 5,000 and 10,000 devices, each linked to its right-hand neighbour.
//
// The gated rows, against a production build with the store left reachable
// (monitoring is staged through it):
//
//     VITE_BENCH=1 npx vite build --outDir /tmp/cv-dist
//     npx vite preview --outDir /tmp/cv-dist --port 4174
//     CV_URL=http://localhost:4174/ ROW=G1 RUNS=3 CHECK=1 node e2e/bench-canvas.mjs
//
// scripts/bench-gate.sh runs both rows on two builds, interleaved, and
// compares them.
//
// - ROW=G1: 500 devices, 2,000 links, smoothstep, no labels, the view fitted
//   to the window as it opens (far below the far-zoom threshold).
// - ROW=G2: the same grid with bezier links, a port name at both ends of every
//   link and a centre label on one in five, monitoring results arriving; open
//   at fit, then pan, zoom and drag at 100% zoomed about the centre, and a
//   second drag at 60%.
// - ROW=S1: the site a discovery draws (bench-project.mjs, `siteProject`):
//   150 devices and 190 links in a star, long names, a drawing on most
//   devices, a port name at both ends of every link; at 60%. bench-site.mjs
//   measures the same page in the window a person has it in, panels open.
// - ROW=X1 and ROW=X5: an estate of such sites, 1,000 and 5,000 devices
//   (`scaleProject`), measured twice: zoomed in at 100% on the middle site,
//   and fitted to the window, far out.
//   These three rows measure, at each view (`@1`, `@fit`): a pan, a zoom,
//   a drag of a device with one link, a drag of a core with seventy or more
//   (`drag@1-core`, zoomed in only) and a selection box drawn over half the
//   pane (`box@1`).
//   Far out such a page folds its fans, and a page may leave what is out of
//   sight undrawn, so the open is over when what is drawn has stopped
//   changing; the run counts the devices in sight at 100% that are drawn,
//   and CHECK fails a run where one is missing.
// - ROW=R1 and ROW=RX: S1's site and X1's estate with every link one that
//   finds its way round the devices (`auto`). A drag draws such a link as
//   a plain run and its way round is found after the drop, so these rows
//   say what a drag and its drop cost where every link is routed.
// - ROW=IM and ROW=IMA: 640 devices and 654 links as a sheet's import puts
//   them down (`importedProject`), nobody having arranged them, at 100% on
//   the middle of the page; and the same page after Arrange by layer.
// - SIZES, LINKS, PATH_TYPE=smoothstep|bezier|auto, LABELS=0|1, ART=0|1
//   (an invented 20 KB drawing on every device), MONITOR=0|1, ZOOM=fit|1|0.6
//   and STEPS override the row. BROWSER=webkit runs Playwright's WebKit.
// - On those rows: SCENARIOS=pan,zoom,drag,core,box and VIEWS=1,fit choose
//   what is measured; TRACE=<gesture as printed, or all> (Chromium) adds
//   the engine's trace of it summed by stage; PROFILE=<gesture> with
//   PROFILE_OUT=file.cpuprofile writes a CPU profile of it (PROFILE=open:
//   of the open), which profile-site.mjs sums by source; CSS=… adds a rule
//   first.
// - DIAG=1 draws a twelve-hop diagnosed path over the row's devices before
//   anything is measured, so the row is measured with the overlay on.
// - RUNS=n opens the project n times and reports the median of each metric.
// - CHECK=1 judges the medians against the budget and prints PASS or FAIL per
//   line (bench-lib.mjs, `judge`): open 2.0 s; pan and zoom mean 20 ms, p95
//   50 ms, no frame over 100 ms after the first of the gesture; drag mean
//   33 ms, p95 66 ms, no frame over 100 ms with the press and the release
//   counted. A p95 passes within 1 ms of its budget. It also fails a run whose
//   drawn devices or links differ from what was generated, a gesture that
//   moved nothing, a scenario cut short and monitoring asked for and not
//   running. Exits 1 on any FAIL.
// - OUT=file.json writes every run, the medians and the verdict.
//
// Open is timed from the press on the project to the moment every generated
// device and link is in the DOM and the page has finished its work (no long
// task for 500 ms; the 500 ms is not counted). The old definition, the device
// count unchanged for a second, is printed beside it.
//
// Before each gesture the view is brought back to the row's (fitted, or the
// zoom asked for about the centre) with the wheel and the middle button, and
// the page left to go quiet. Gestures longer than 60 steps go back and forth
// over the ground the 60-step gesture covers rather than off the page. A pan
// starts on empty canvas: a middle press on a device does not pan.
import { writeFileSync } from "node:fs";
import { KNOWN_LINK_SUMS, SITE, importedProject, linkSum, project, scaleCore, scaleLeaf, scaleProject, siteLeaf, siteProject } from "./bench-project.mjs";
import {
  FRAME_MS, deviceNear, domCensus, emptySpot, everyProbeAnswered, gestures, judge, kindOf, launch, measure, medians,
  newBenchPage, openProject, paneCentre, panTo, phaseNamer, printStages, quiet, setView, startSamples, startTrace, stopSamples, styleWrites,
  alignMark, traceStages, viewOf, zoomTo,
} from "./bench-lib.mjs";

const env = process.env;
const URL = env.CV_URL ?? "http://localhost:5173/";

/** The rows the speed gate judges. */
const ROWS = {
  G1: { sizes: [500], links: 2000, pathType: "smoothstep", labels: false, art: false, monitor: false, zoom: "fit", steps: 150, drag2: null },
  G2: { sizes: [500], links: 2000, pathType: "bezier", labels: true, art: false, monitor: true, zoom: "1", steps: 150, drag2: "0.6" },
  S1: { shape: "site", sizes: [150], pathType: "bezier", labels: true, art: true, monitor: false, views: ["0.6"], steps: 150 },
  X1: { shape: "estate", sizes: [1000], pathType: "bezier", labels: true, art: true, monitor: false, views: ["1", "fit"], steps: 150 },
  X5: { shape: "estate", sizes: [5000], pathType: "bezier", labels: true, art: true, monitor: false, views: ["1", "fit"], steps: 150 },
  R1: { shape: "site", sizes: [150], pathType: "auto", labels: true, art: true, monitor: false, views: ["0.6"], steps: 150 },
  IM: { shape: "imported", sizes: [640], labels: true, art: false, monitor: false, views: ["1"], steps: 150, scenarios: ["pan", "zoom", "drag"] },
  IMA: { shape: "imported", arranged: true, sizes: [640], labels: true, art: false, monitor: false, views: ["1"], steps: 150, scenarios: ["pan", "zoom", "drag"] },
  RX: { shape: "estate", sizes: [1000], pathType: "auto", labels: true, art: true, monitor: false, views: ["1", "fit"], steps: 150 },
};

const NEW = ["ROW", "LINKS", "PATH_TYPE", "LABELS", "ART", "MONITOR", "ZOOM", "RUNS", "BROWSER", "CHECK", "DIAG", "VIEWS"];
const legacy = NEW.every((k) => !env[k]);
const flag = (v, d) => (v === undefined || v === "" ? d : v === "1" || v === "true");
const row = env.ROW ? ROWS[env.ROW] : null;
if (env.ROW && !row) {
  console.error(`ROW=${env.ROW}: there is no such row (${Object.keys(ROWS).join(", ")})`);
  process.exit(2);
}
const cfg = {
  row: env.ROW ?? null,
  sizes: env.SIZES ? env.SIZES.split(",").map(Number) : (row?.sizes ?? [1000, 5000, 10000]),
  links: env.LINKS ? Number(env.LINKS) : row?.links,
  pathType: env.PATH_TYPE || row?.pathType || "smoothstep",
  labels: flag(env.LABELS, row?.labels ?? false),
  art: flag(env.ART, row?.art ?? false),
  monitor: flag(env.MONITOR, row?.monitor ?? false),
  zoom: env.ZOOM || row?.zoom || "fit",
  drag2: row?.drag2 ?? null,
  shape: row?.shape ?? null,
  views: env.VIEWS ? env.VIEWS.split(",") : (row?.views ?? null),
  scenarios: env.SCENARIOS ? env.SCENARIOS.split(",") : (row?.scenarios ?? ["pan", "zoom", "drag", "core", "box"]),
  arranged: row?.arranged ?? false,
  css: env.CSS || null,
  steps: Number(env.STEPS ?? row?.steps ?? 60),
  runs: Math.max(1, Number(env.RUNS ?? 1)),
  browser: env.BROWSER || "chromium",
  check: env.CHECK === "1",
  monitorRate: Number(env.MONITOR_RATE ?? 60),
  diag: env.DIAG === "1",
};
/** A scenario stops after this long and reports how many steps it managed —
 *  at 10k devices a slow build would otherwise take hours to say it is slow. */
measure.budgetMs = Number(env.BUDGET_MS ?? (legacy ? 90_000 : 300_000));

const OLD_KEYS = ["wallMs", "steps", "frames", "meanMs", "p95Ms", "maxMs", "over50Pct"];
const pick = (o, keys) => Object.fromEntries(keys.map((k) => [k, o[k]]));
const strip = (o) => Object.fromEntries(Object.entries(o).filter(([k]) => !k.startsWith("_")));

const row1 = (name, s) =>
  `  ${name.padEnd(5)} mean ${String(s.meanMs).padStart(6)} ms  p95 ${String(s.p95Ms).padStart(6)} ms  ` +
  `max ${String(s.maxMs).padStart(7)} ms  >50ms ${String(s.over50Pct).padStart(5)}%  (${s.frames} frames, ${s.steps} steps, ${s.wallMs} ms)`;

/** The bench as it always ran: no view restored between gestures, the pan
 *  and the drag from the middle of the pane. */
async function benchLegacy(browser, engine, n) {
  const p = project(n);
  const { context, page, cdp } = await newBenchPage(browser, engine, p, { label: String(n) });
  await page.goto(URL, { waitUntil: "networkidle" });
  const open = await openProject(page, { nodes: n, edges: p.document.edges.length });
  // Links finish registering their paths a little after the devices appear; a
  // large page is given longer so the first scenario does not measure that.
  await page.waitForTimeout(Number(env.SETTLE_MS ?? 1000));
  const { x: cx, y: cy } = await paneCentre(page);
  const idle = await measure(page, cdp, () => page.waitForTimeout(2000));
  const pan = await measure(page, cdp, (step) => gestures.pan(page, { x: cx, y: cy }, cfg.steps, step));
  const zoom = await measure(page, cdp, (step) => gestures.zoom(page, { x: cx, y: cy }, cfg.steps, step));
  const target = await deviceNear(page, { x: cx, y: cy });
  const drag = target
    ? await measure(page, cdp, (step) => gestures.drag(page, target, cfg.steps, step))
    : { error: "no device on screen to drag" };
  const domNodes = await page.locator(".react-flow__node").count();
  await context.close();
  const old = (s) => (s.error ? s : pick(s, OLD_KEYS));
  return { size: n, open: open.old, idle: old(idle), pan: old(pan), zoom: old(zoom), drag: old(drag), domNodesAfter: domNodes };
}

/** One run of a row: open, then each gesture from the row's view. */
async function benchRow(browser, engine, n, runNo) {
  const p = project(n, { links: cfg.links, pathType: cfg.pathType, labels: cfg.labels, art: cfg.art, monitoring: cfg.monitor });
  const edges = p.document.edges.length;
  const sum = linkSum(p.document.edges);
  const known = KNOWN_LINK_SUMS[`${n}x${edges}`];
  if (cfg.links !== undefined && known && known !== sum) {
    throw new Error(`the ${n} x ${edges} link list is not the one measured before (sum ${sum}, expected ${known})`);
  }
  const { context, page, cdp } = await newBenchPage(browser, engine, p, { label: `${n}, run ${runNo}` });
  try {
    await page.goto(URL, { waitUntil: "networkidle" });
    const open = await openProject(page, { nodes: n, edges });
    await quiet(page, 500);
    let diagnosis = null;
    if (cfg.diag) {
      diagnosis = await showDiagnosis(page, p);
      await quiet(page, 500);
    }
    const centre = await paneCentre(page);
    const fit = await viewOf(page);

    let monitoring = null;
    if (cfg.monitor) {
      const started = await startSamples(page, cfg.monitorRate);
      monitoring = started
        ? { perSecond: cfg.monitorRate, ...(await everyProbeAnswered(page)) }
        : { error: "the store is not reachable: build with VITE_BENCH=1 or use the dev server" };
      await quiet(page, 500);
    }

    const back = async (v) => {
      await setView(page, v, centre);
      await quiet(page, 500);
    };
    /** The pointer goes to where the gesture starts before the clock does:
     *  what hovering there costs is not the gesture's. */
    const pointAt = async (pt) => {
      await page.mouse.move(pt.x, pt.y);
      await quiet(page, 500);
    };
    /** The view at a row's zoom: fitted as opened, or that zoom about the
     *  middle of the pane from the fitted view. */
    const viewAt = async (zoom) => {
      if (zoom === "fit") return fit;
      await back(fit);
      await zoomTo(page, Number(zoom), centre);
      await quiet(page, 500);
      return viewOf(page);
    };
    const view = await viewAt(cfg.zoom);
    const census = await domCensus(page);

    const scenarios = {};
    scenarios.idle = await measure(page, cdp, () => page.waitForTimeout(2000));
    await back(view);
    const from = await emptySpot(page, centre);
    if (from) await pointAt(from);
    scenarios.pan = from
      ? await styleWrites(page, ".react-flow__viewport", () => measure(page, cdp, (step) => gestures.pan(page, from, cfg.steps, step)))
      : { error: "no empty canvas near the middle to pan from" };
    await back(view);
    await pointAt(centre);
    scenarios.zoom = await styleWrites(page, ".react-flow__viewport", () => measure(page, cdp, (step) => gestures.zoom(page, centre, cfg.steps, step)));
    const dragAt = async (v) => {
      await back(v);
      const target = await deviceNear(page, centre);
      if (!target) return { error: "no device on screen to drag" };
      await pointAt(target);
      const sel = `.react-flow__node[data-id="${target.id}"]`;
      return { ...(await styleWrites(page, sel, () => measure(page, cdp, (step) => gestures.drag(page, target, cfg.steps, step)), target.id)), device: target.id };
    };
    scenarios.drag = await dragAt(view);
    if (cfg.drag2) scenarios[`drag@${cfg.drag2}`] = await dragAt(await viewAt(cfg.drag2));
    if (cfg.monitor) await stopSamples(page);
    return {
      run: runNo, size: n, links: edges, linkSum: sum, linkSumKnown: known ? known === sum : null,
      engine, open, view: { fit, row: view }, census, monitoring, diagnosis,
      scenarios: Object.fromEntries(Object.entries(scenarios).map(([k, v]) => [k, strip(v)])),
    };
  } finally {
    await context.close();
  }
}

/**
 * One run of a row drawn the way a discovery draws (S1, X1, X5): open,
 * then at each of the row's views a pan, a zoom, a device with one link
 * dragged, a core dragged and a selection box drawn.
 */
async function benchShaped(browser, engine, n, runNo) {
  const estate = cfg.shape === "estate";
  const imported = cfg.shape === "imported";
  const p = imported
    ? importedProject(n, { labels: cfg.labels, lineJumps: env.JUMPS !== "0" })
    : estate
      ? scaleProject(n, { art: cfg.art, labels: cfg.labels, pathType: cfg.pathType })
      : siteProject({ art: cfg.art, labels: cfg.labels, pathType: cfg.pathType });
  const nodes = p.document.nodes;
  const edges = p.document.edges.length;
  const sum = linkSum(p.document.edges);
  const posOf = new Map(nodes.map((nd) => [nd.id, nd.position]));
  const mid = {
    x: (Math.min(...nodes.map((nd) => nd.position.x)) + Math.max(...nodes.map((nd) => nd.position.x))) / 2,
    y: (Math.min(...nodes.map((nd) => nd.position.y)) + Math.max(...nodes.map((nd) => nd.position.y))) / 2,
  };
  /** The device nearest the middle of the page. */
  const middleMost = () => {
    const xs = [...posOf.values()];
    const c = { x: (Math.min(...xs.map((q) => q.x)) + Math.max(...xs.map((q) => q.x))) / 2, y: (Math.min(...xs.map((q) => q.y)) + Math.max(...xs.map((q) => q.y))) / 2 };
    return [...posOf.entries()].sort((a, b) => Math.hypot(a[1].x - c.x, a[1].y - c.y) - Math.hypot(b[1].x - c.x, b[1].y - c.y))[0][0];
  };
  let core = imported ? middleMost() : estate ? scaleCore(p, mid) : SITE.core;
  const { context, page, cdp } = await newBenchPage(browser, engine, p, { label: `${n}, run ${runNo}` });
  try {
    await page.goto(URL, { waitUntil: "networkidle" });
    const profileOpen = cdp && env.PROFILE === "open";
    if (profileOpen) {
      await cdp.send("Profiler.enable");
      await cdp.send("Profiler.setSamplingInterval", { interval: 200 });
      await cdp.send("Profiler.start");
    }
    const open = await openProject(page, { nodes: n, edges }, { part: true });
    if (profileOpen) {
      const { profile } = await cdp.send("Profiler.stop");
      if (env.PROFILE_OUT) writeFileSync(env.PROFILE_OUT, JSON.stringify(profile));
    }
    await quiet(page, 500);
    // The same page after Arrange by layer, fitted again: the devices are
    // where the arrangement put them from here on.
    if (cfg.arranged) {
      const placed = await page.evaluate(() => {
        const st = window.__cvStore;
        if (!st) return null;
        st.getState().flowLayout();
        st.getState().requestFit();
        const s = st.getState();
        return s.doc.pages.find((pg) => pg.id === s.doc.activePageId).nodes.map((nd) => [nd.id, nd.position]);
      });
      if (!placed) throw new Error("the store is not reachable: build with VITE_BENCH=1 or use the dev server");
      for (const [nid, at] of placed) posOf.set(nid, at);
      core = middleMost();
      await page.waitForTimeout(1500);
      await quiet(page, 500);
    }
    if (cfg.css) { await page.addStyleTag({ content: cfg.css }); await quiet(page, 300); }
    const centre = await paneCentre(page);
    const fit = await viewOf(page);
    /** Where a device's middle is in the window under a view. */
    const spot = (id, v) => ({ x: centre.box.x + v.x + (posOf.get(id).x + 38) * v.zoom, y: centre.box.y + v.y + (posOf.get(id).y + 38) * v.zoom });
    const inPane = (pt, pad = 30) => pt.x > centre.box.x + pad && pt.x < centre.box.x + centre.box.width - pad && pt.y > centre.box.y + pad && pt.y < centre.box.y + centre.box.height - pad;
    /** Where the wheel is turned: empty canvas by the middle of the pane.
     *  Over a folded fan's chip a turn of the wheel is the chip's, and the
     *  view stays where it is. */
    const wheelSpot = async () => (await emptySpot(page, centre)) ?? centre;
    const back = async (v) => {
      await setView(page, v, await wheelSpot());
      await quiet(page, 500);
    };
    const pointAt = async (pt) => {
      await page.mouse.move(pt.x, pt.y);
      await quiet(page, 500);
    };
    /** The row's view at a zoom: fitted as opened, or that zoom with the
     *  core of the middle site in the middle of the pane. */
    const viewAt = async (zoom) => {
      if (zoom === "fit") return fit;
      await back(fit);
      await zoomTo(page, Number(zoom), await wheelSpot());
      await quiet(page, 300);
      const v = await viewOf(page);
      const at = spot(core, v);
      await panTo(page, v.x + centre.x - at.x, v.y + centre.y - at.y, centre);
      await quiet(page, 500);
      return viewOf(page);
    };
    /** A device as the pointer finds it: its element, in the pane, the
     *  thing a press at its middle lands on. */
    const held = async (id, v) => {
      const pt = spot(id, v);
      if (!inPane(pt)) return null;
      // Far out a device is a few pixels across and its neighbours' names
      // and marks lie over parts of it: the points of its own square are
      // tried from the middle outwards.
      const reach = Math.max(1, Math.floor(30 * v.zoom));
      return page.evaluate(({ x, y, id, reach }) => {
        // Its element; or, on a page drawn from far out, what the far view
        // says a press there lands on.
        const at = (px, py) => document.elementFromPoint(px, py)?.closest(".react-flow__node")?.getAttribute("data-id") ?? window.__cvFar?.at(px, py) ?? null;
        for (let r = 0; r <= reach; r++) {
          for (const [dx, dy] of r === 0 ? [[0, 0]] : [[r, 0], [-r, 0], [0, r], [0, -r], [r, r], [-r, -r], [r, -r], [-r, r]]) {
            if (at(x + dx, y + dy) === id) return { x: x + dx, y: y + dy, id };
          }
        }
        return null;
      }, { ...pt, id, reach });
    };
    /** The device with one link nearest the core that can be held. */
    const leafAt = async (v) => {
      const c = posOf.get(core);
      const degree = new Map();
      for (const e of p.document.edges) for (const end of [e.source, e.target]) degree.set(end, (degree.get(end) ?? 0) + 1);
      const first = imported ? core : estate ? scaleLeaf(p, c) : siteLeaf(p);
      const rest = nodes.filter((nd) => degree.get(nd.id) === 1).map((nd) => nd.id)
        .sort((a, b) => Math.hypot(posOf.get(a).x - c.x, posOf.get(a).y - c.y) - Math.hypot(posOf.get(b).x - c.x, posOf.get(b).y - c.y));
      for (const id of [first, ...rest].slice(0, 40)) {
        const at = await held(id, v);
        if (at) return at;
      }
      return null;
    };

    const scenarios = {};
    let census = null;
    let inView = null;
    /** One gesture measured, with the engine's trace of it summed by stage
     *  when TRACE names it (Chromium). */
    const timed = async (as, run) => {
      const stop = cdp && (env.TRACE === as || env.TRACE === "all") ? await startTrace(cdp) : null;
      const markMs = stop ? await alignMark(page) : 0;
      const profiling = cdp && env.PROFILE === as;
      if (profiling) {
        await cdp.send("Profiler.enable");
        await cdp.send("Profiler.setSamplingInterval", { interval: 200 });
        await cdp.send("Profiler.start");
      }
      const m = await measure(page, cdp, run);
      if (profiling) {
        const { profile } = await cdp.send("Profiler.stop");
        if (env.PROFILE_OUT) writeFileSync(env.PROFILE_OUT, JSON.stringify(profile));
      }
      if (stop) {
        const events = await stop();
        const fr = m._frames;
        const names = phaseNamer(fr, m._inputs);
        console.log(`  trace of ${as}:`);
        printStages(traceStages(events, { markMs, from: fr[0], to: fr[fr.length - 1], frames: fr, namer: (i) => names.name(i) }), "    ");
      }
      return m;
    };
    scenarios.idle = await measure(page, cdp, () => page.waitForTimeout(2000));
    for (const zoom of cfg.views) {
      const view = await viewAt(zoom);
      const tag = (name, more = "") => `${name}@${zoom}${more}`;
      census ??= await domCensus(page);
      // The devices this view has in sight, and how many of them the page
      // draws: counted where nothing is folded for being far out.
      if (!inView && view.zoom >= 0.45) {
        const want = nodes.filter((nd) => inPane(spot(nd.id, view), -20)).map((nd) => nd.id);
        const drawn = await page.evaluate((ids) => ids.filter((id) => document.querySelector(`.react-flow__node[data-id="${id}"]`)).length, want);
        inView = { want: want.length, drawn, zoom: +view.zoom.toFixed(2) };
      }
      for (const name of cfg.scenarios) {
        await back(view);
        if (name === "pan") {
          const from = await emptySpot(page, centre);
          if (from) await pointAt(from);
          scenarios[tag("pan")] = from
            ? await styleWrites(page, ".react-flow__viewport", () => timed(tag("pan"), (step) => gestures.pan(page, from, cfg.steps, step)))
            : { error: "no empty canvas near the middle to pan from" };
        } else if (name === "zoom") {
          const at = await wheelSpot();
          await pointAt(at);
          scenarios[tag("zoom")] = await styleWrites(page, ".react-flow__viewport", () => timed(tag("zoom"), (step) => gestures.zoom(page, at, cfg.steps, step)));
        } else if (name === "drag" || name === "core") {
          // Far out a core is a few pixels under its neighbours' marks, and
          // whether the pointer finds it is a matter of a pixel: it is
          // dragged where it can be read.
          if (name === "core" && view.zoom < 0.4) continue;
          const target = name === "core" ? await held(core, view) : await leafAt(view);
          const as = tag("drag", name === "core" ? "-core" : "");
          if (!target) { scenarios[as] = { error: "the device is not where the pointer can take it" }; continue; }
          await pointAt(target);
          const sel = `.react-flow__node[data-id="${target.id}"]`;
          scenarios[as] = { ...(await styleWrites(page, sel, () => timed(as, (step) => gestures.drag(page, target, cfg.steps, step)), target.id)), device: target.id };
        } else if (name === "box") {
          // Over the middle half of the pane, from empty canvas, corner to corner.
          const w = centre.box.width * 0.5;
          const h = centre.box.height * 0.5;
          const from = await emptySpot(page, { x: centre.x - w / 2, y: centre.y - h / 2 });
          if (!from) { scenarios[tag("box")] = { error: "no empty canvas to start a box on" }; continue; }
          await pointAt(from);
          const m = await timed(tag("box"), async (step) => {
            await page.mouse.down();
            for (let i = 1; i <= cfg.steps && step(); i++) await page.mouse.move(from.x + (w * i) / cfg.steps, from.y + (h * i) / cfg.steps);
            await page.mouse.up();
          });
          // Counted in the document where it can be reached: a page drawn
          // from far out has no element to carry the mark.
          const selected = await page.evaluate(() => {
            const s = window.__cvStore?.getState();
            const nodes = s?.doc.pages.find((p) => p.id === s.doc.activePageId)?.nodes;
            return nodes ? nodes.filter((n) => n.selected).length : document.querySelectorAll(".react-flow__node.selected").length;
          });
          // A box that caught nothing measured nothing.
          scenarios[tag("box")] = { ...m, selected, styleWrites: selected };
          await page.mouse.click(from.x - 3, from.y - 3);
          await quiet(page, 500);
        }
      }
    }
    return {
      run: runNo, size: n, links: edges, linkSum: sum, linkSumKnown: null,
      engine, open: { ...open, full: open.full && open.drawnNodes > 0 }, view: { fit, row: fit }, census, inView, monitoring: null, diagnosis: null,
      scenarios: Object.fromEntries(Object.entries(scenarios).map(([k, v]) => [k, strip(v)])),
    };
  } finally {
    await context.close();
  }
}

/** A diagnosed path of twelve hops along the bench's own links, drawn on
 *  the map (DIAG=1): it breaks at the ninth, the fourth has port errors.
 *  The view is fitted to the page again afterwards, so the row measures
 *  from where it always does, with the overlay on. */
async function showDiagnosis(page, p) {
  const label = new Map(p.document.nodes.map((nd) => [nd.id, nd.data.label]));
  const out = new Map();
  for (const e of p.document.edges) {
    if (!out.has(e.source)) out.set(e.source, []);
    out.get(e.source).push(e);
  }
  const hops = [];
  let at = p.document.nodes[0].id;
  let inPort = "";
  const seen = new Set();
  while (hops.length < 12 && at && !seen.has(at)) {
    seen.add(at);
    const next = (out.get(at) ?? []).find((e) => !seen.has(e.target));
    hops.push({
      device: label.get(at), inPort, outPort: next?.data.sourcePortLabel ?? "",
      checks: hops.length === 3 ? [{ what: "errors", ok: true, warn: true, detail: "CRC" }] : hops.length === 8 ? [{ what: "up", ok: false, detail: "down" }] : [],
    });
    inPort = next?.data.targetPortLabel ?? "";
    at = next?.target;
  }
  const shown = await page.evaluate((path) => {
    const st = window.__cvStore;
    if (!st) return null;
    st.getState().showDiagnosis({
      id: "bench", scope: { kind: "path", src: path[0].device, dst: path.at(-1).device }, depth: "quick", symptom: null, startedMs: 0, finishedMs: 0, cancelled: false,
      summary: [], devices: [], causes: [], findings: [], passed: [], notChecked: [], plan: [], diff: null, playbooks: [],
      path: { src: path[0].device, dst: path.at(-1).device, hops: path, firstBreak: Math.min(8, path.length - 1), probe: [], note: "" },
    });
    return true;
  }, hops);
  if (!shown) return { error: "the store is not reachable: build with VITE_BENCH=1 or use the dev server" };
  await page.waitForTimeout(600);
  await page.evaluate(() => window.__cvStore.getState().requestFit());
  await page.waitForTimeout(800);
  const drawn = await page.evaluate(() => ({
    overlay: document.querySelectorAll('[data-region="diagnosis-overlay"]').length,
    steps: document.querySelectorAll(".cv-diag-step").length,
    badges: document.querySelectorAll(".cv-diag-badge").length,
  }));
  return { hops: hops.length, ...drawn };
}

const fmt = (v) => (v === null || v === undefined ? "-" : String(v));
function printScenario(name, s) {
  if (s.error) { console.log(`  ${name.padEnd(9)} ${s.error}`); return; }
  const extra = kindOf(name) === "drag" || kindOf(name) === "box"
    ? `press ${fmt(s.pressMs)}  release ${fmt(s.releaseMs)}`
    : name === "idle" ? "" : `first ${fmt(s.firstMs)}  worst after first ${fmt(s.worstAfterFirstMs)}`;
  console.log(`  ${name.padEnd(9)} mean ${fmt(s.meanMs).padStart(6)}  p95 ${fmt(s.p95Ms).padStart(6)}  max ${fmt(s.maxMs).padStart(7)} ms  ` +
    `${extra}${extra ? "  " : ""}busy ${fmt(s.busyMs)} ms  (${fmt(s.frames)} frames, ${fmt(s.steps)} steps${s.wallMs ? `, ${s.wallMs} ms` : ""})`);
}

const describeCfg = (n, links, sum, known) =>
  `${n} devices, ${links} links (${sum}${known === true ? ", the list measured before" : ""}), ${cfg.pathType}, ` +
  `labels ${cfg.labels ? "on" : "off"}, art ${cfg.art ? "on" : "off"}, monitoring ${cfg.monitor ? "on" : "off"}, ` +
  `${cfg.views ? `views ${cfg.views.join(" and ")}` : `zoom ${cfg.zoom}`}${cfg.drag2 ? ` (second drag at ${cfg.drag2})` : ""}, ${cfg.steps} steps, ${cfg.browser}`;

const { browser, engine } = await launch(cfg.browser);
let failed = false;
if (legacy) {
  const results = [];
  for (const n of cfg.sizes) {
    process.stdout.write(`benchmarking ${n} devices…\n`);
    const r = await benchLegacy(browser, engine, n);
    results.push(r);
    console.log(`  open  ${r.open.wallMs} ms, ${r.open.renderedNodes} device elements`);
    for (const k of ["idle", "pan", "zoom", "drag"]) console.log(row1(k, r[k]));
  }
  await browser.close();
  if (env.OUT) writeFileSync(env.OUT, `${JSON.stringify({ at: new Date().toISOString(), steps: cfg.steps, results }, null, 2)}\n`);
} else {
  const results = [];
  for (const n of cfg.sizes) {
    const runs = [];
    for (let i = 1; i <= cfg.runs; i++) {
      const r = cfg.shape ? await benchShaped(browser, engine, n, i) : await benchRow(browser, engine, n, i);
      runs.push(r);
      console.log(`${cfg.row ?? "bench"} run ${i}/${cfg.runs}: ${describeCfg(n, r.links, r.linkSum, r.linkSumKnown)}`);
      const o = r.open;
      console.log(`  open      ${fmt(o.wallMs)} ms to everything drawn and quiet (old definition ${o.old.wallMs} ms); ` +
        `${o.drawnNodes}/${o.wantNodes} devices, ${o.drawnEdges}/${o.wantEdges} links${o.full ? "" : "  NOT ALL DRAWN"}`);
      console.log(`  view      zoom ${r.view.row.zoom.toFixed(3)} (fit ${r.view.fit.zoom.toFixed(3)})`);
      if (r.inView) console.log(`  in sight  ${r.inView.drawn} of ${r.inView.want} devices drawn at zoom ${r.inView.zoom}${r.inView.drawn < r.inView.want ? "  NOT ALL DRAWN" : ""}`);
      const c = r.census;
      console.log(`  dom       ${c.all} elements, ${c.flow} in the flow (${c.boxedInFlow} with a layout box); ` +
        `${c.perDevice} per device, ${c.perLink} per link (${c.perLinkOwn} in the link's own element)`);
      if (r.diagnosis) {
        console.log(`  diagnosis ${r.diagnosis.error ?? `${r.diagnosis.hops} hops, ${r.diagnosis.steps} links and ${r.diagnosis.badges} badges drawn`}`);
      }
      if (r.monitoring) {
        console.log(`  monitor   ${r.monitoring.error ?? `${r.monitoring.answered}/${r.monitoring.probes} probes answered, ${r.monitoring.perSecond} results a second`}`);
      }
      for (const [name, s] of Object.entries(r.scenarios)) printScenario(name, s);
    }
    const med = medians(runs);
    if (cfg.runs > 1) {
      console.log(`median of ${cfg.runs} runs: open ${fmt(med.openMs)} ms (old definition ${fmt(med.openOldMs)} ms)`);
      for (const [name, s] of Object.entries(med.scenarios)) printScenario(name, s);
    }
    const verdict = cfg.check ? judge(runs, med, { steps: cfg.steps, monitor: cfg.monitor }) : null;
    if (verdict) {
      console.log(`CHECK ${cfg.row ? `${cfg.row}, ` : ""}${n} devices (median of ${cfg.runs}; frame step ${FRAME_MS.toFixed(1)} ms):`);
      for (const v of verdict) console.log(`  ${v.ok ? "PASS" : "FAIL"}  ${v.line}: ${v.value} (limit ${v.limit})`);
      if (verdict.some((v) => !v.ok)) failed = true;
    }
    results.push({ size: n, runs, median: med, check: verdict });
  }
  await browser.close();
  if (env.OUT) {
    const { sizes, ...config } = cfg;
    writeFileSync(env.OUT, `${JSON.stringify({ at: new Date().toISOString(), url: URL, engine, config, sizes, results }, null, 2)}\n`);
  }
  if (cfg.check) console.log(failed ? "CHECK: FAIL" : "CHECK: PASS");
}
process.exit(failed ? 1 : 0);
