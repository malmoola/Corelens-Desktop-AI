// What the canvas bench and its profilers share: the stubbed backend a bench
// project is opened through, the open timed to the last link drawn and the
// page gone quiet, the view set with the wheel and the middle button the way
// a person sets it, frame intervals around one gesture with its press and
// release frames picked out, the engine's trace summed by stage and by frame,
// call counts from V8's precise coverage, and a census of the canvas's DOM.
//
// Imported only; running it does nothing. The `bench-` prefix keeps it out of
// scripts/run-harnesses.sh.
import { chromium, webkit } from "playwright";
import { TAIL_MS, caughtUp, gestureFrames } from "./bench-window.mjs";

export const VIEWPORT = { width: 1500, height: 950 };

/** Headless Chromium paces frames at 60 Hz: a frame interval is a whole
 *  number of these, give or take scheduling noise. */
export const FRAME_MS = 1000 / 60;

export async function launch(name = "chromium") {
  const engine = name === "webkit" ? "webkit" : "chromium";
  const browser = await (engine === "webkit" ? webkit : chromium).launch();
  return { browser, engine };
}

/**
 * Runs in the page before anything else. The backend is a stub that serves
 * the one project; the rest is the bench's own instruments, all in the
 * page's clock (performance.now): the input events a gesture is made of,
 * the long tasks the engine reports where it reports them, and a frame
 * counter for the open.
 */
function benchInit({ p, answers, arts }) {
  // The drawings came once each, not once per device that shows one.
  if (arts) for (const n of p.document.nodes) if (typeof n.data.imageDataUrl === "number") n.data.imageDataUrl = arts[n.data.imageDataUrl];
  // Past ~5 MB the browser refuses this; the stubbed backend below serves the
  // project either way.
  try {
    localStorage.setItem("corelens.projects.v1", JSON.stringify({ [p.meta.id]: p }));
  } catch {
    /* quota */
  }
  let next = 1;
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__TAURI_INTERNALS__ = {
    transformCallback() { return next++; },
    invoke(cmd) {
      if (cmd === "plugin:event|listen") return Promise.resolve(next++);
      const meta = { id: p.meta.id, name: p.meta.name, customer: "", site: "", ticket: "", engineer: "",
        description: "", created_at: p.meta.createdAt, updated_at: p.meta.updatedAt, archived: false };
      if (cmd === "list_projects") return Promise.resolve([meta]);
      if (cmd === "load_project")
        return Promise.resolve({ meta, document_version: p.documentVersion, document: p.document });
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1", welcomeSeen: "1" });
      if (answers && Object.hasOwn(answers, cmd)) return Promise.resolve(answers[cmd]);
      return Promise.resolve([]);
    },
  };

  const b = (window.__bench = { inputs: [], recording: false, longEnd: 0, longTasks: 0, longList: [], longtask: false, gapEnd: 0 });
  for (const type of ["pointerdown", "pointermove", "pointerup", "wheel"]) {
    addEventListener(type, (e) => {
      if (b.recording) b.inputs.push([type, performance.now(), e.button ?? -1]);
    }, { capture: true, passive: true });
  }
  try {
    if (PerformanceObserver.supportedEntryTypes?.includes("longtask")) {
      new PerformanceObserver((list) => {
        for (const e of list.getEntries()) {
          b.longEnd = Math.max(b.longEnd, e.startTime + e.duration);
          b.longTasks += 1;
          b.longList.push([e.startTime, e.duration]);
        }
      }).observe({ type: "longtask", buffered: true });
      b.longtask = true;
    }
  } catch {
    /* no long-task timing in this engine: frame gaps stand in for it */
  }

  /** Busy is a long task where the engine reports them (Chromium). An engine
   *  without long-task timing (WebKit) has only its frames: a frame later
   *  than 50 ms stands in for one.
   *
   *  The watchers run once a frame, and the frame after a long task can run
   *  before the engine has reported the task. That frame is late, though:
   *  its gap is taken from the clock when it runs (a frame's own timestamp
   *  can be the one it was due at), from when watching started for the
   *  first, and what decides that the page is quiet reads the later of the
   *  two, so a task not yet reported still counts. */
  let running = false;
  let prev = null;
  const tick = () => {
    if (b.watch.size === 0) { running = false; prev = null; return; }
    const now = performance.now();
    if (now - prev > 50) b.gapEnd = now;
    prev = now;
    for (const w of b.watch) w();
    requestAnimationFrame(tick);
  };
  b.watch = new Set();
  b.addWatch = (fn) => {
    b.watch.add(fn);
    if (!running) {
      running = true;
      prev = performance.now();
      requestAnimationFrame(tick);
    }
  };
  b.dropWatch = (fn) => {
    b.watch.delete(fn);
  };
  /** When the page was last seen busy, as measured: the last long task's
   *  end, or in an engine without them the last late frame. */
  b.busyEnd = () => (b.longtask ? b.longEnd : b.gapEnd);
  /** When the page was last seen busy, for deciding it is quiet. */
  b.quietFrom = () => Math.max(b.busyEnd(), b.gapEnd);

  /** Resolves once nothing has kept the page busy for `ms`. */
  b.quiet = (ms, limitMs = 60_000) => new Promise((resolve) => {
    const from = performance.now();
    const w = () => {
      const now = performance.now();
      if (now - Math.max(b.quietFrom(), from) >= ms || now - from > limitMs) {
        b.dropWatch(w);
        resolve(now - from);
      }
    };
    b.addWatch(w);
  });

  /**
   * The open, from the press on the project to the moment every device and
   * every link is in the DOM and the page has finished its work. The quiet
   * 500 ms that confirms it is not counted, as the old definition did not
   * count the second it waited for the device count to hold. It is decided
   * over in a frame, where a late frame is seen, and measured to the end of
   * the last long task (in WebKit, the last late frame).
   */
  /** What a large page from far out is drawn on: one canvas, which says
   *  how many devices and links its picture holds. */
  b.far = () => {
    const el = document.querySelector('[data-region="far-view"]');
    return el ? { devices: Number(el.dataset.devices ?? 0), links: Number(el.dataset.links ?? 0), paints: el.paints ?? 0, live: el.dataset.live === "true" } : null;
  };
  b.watchOpen = (wantNodes, wantEdges, part = false) => {
    const nodes = document.getElementsByClassName("react-flow__node");
    const edges = document.getElementsByClassName("react-flow__edge");
    const o = (b.open = { wantNodes, wantEdges, part, clickAt: null, countsAt: null, changedAt: performance.now(), key: "", nodes: 0, edges: 0 });
    addEventListener("pointerdown", () => { if (o.clickAt === null) o.clickAt = performance.now(); }, { capture: true, once: true });
    o.w = () => {
      const now = performance.now();
      // Drawn as elements, or on the far view's canvas.
      const far = b.far();
      o.nodes = nodes.length + (far?.devices ?? 0);
      o.edges = edges.length + (far?.links ?? 0);
      const key = `${o.nodes},${o.edges}`;
      if (key !== o.key) { o.key = key; o.changedAt = now; }
      // A page that folds its fans far out, or draws only what is in
      // sight, never shows every element: there, the counts are in once
      // devices are drawn and nothing has come or gone for 300 ms, and
      // they were in when they last changed.
      const full = part ? o.nodes > 0 && now - o.changedAt >= 300 : o.nodes === wantNodes && o.edges === wantEdges;
      if (!full) o.countsAt = null;
      else if (o.countsAt === null) o.countsAt = part ? o.changedAt : now;
      if (o.clickAt === null || o.result) return;
      const state = b.openAt(now);
      if (state.done) {
        b.dropWatch(o.w);
        o.result = state;
      }
    };
    b.addWatch(o.w);
  };
  /** The open as it stands at `now`. */
  b.openAt = (now) => {
    const o = b.open;
    const full = o.countsAt !== null;
    const settledAt = Math.max(full ? o.countsAt : o.changedAt, b.busyEnd());
    const quietFor = now - Math.max(settledAt, b.quietFrom());
    // Short of every element, it is over when nothing has changed for 5 s.
    const done = full ? quietFor >= 500 : o.nodes > 0 && quietFor >= 5000;
    return { done, full, ms: settledAt - o.clickAt, nodes: o.nodes, edges: o.edges, countsMs: full ? o.countsAt - o.clickAt : null };
  };
  b.openState = () => {
    const o = b.open;
    if (!o || o.clickAt === null) return { done: false };
    // Once over, it stays as it was decided: later work is not the open's.
    // Until then, where it stands, decided only in a frame.
    return o.result ?? { ...b.openAt(performance.now()), done: false };
  };
}

/**
 * The project as it is sent to the page: each distinct drawing once, and
 * every device that shows it naming it by number. Five thousand devices
 * each carrying its own copy of a 27 KB drawing is more than a browser
 * takes in one message.
 */
function packed(p, answers) {
  const index = new Map();
  const nodes = p.document.nodes.map((n) => {
    const url = n.data?.imageDataUrl;
    if (typeof url !== "string") return n;
    if (!index.has(url)) index.set(url, index.size);
    return { ...n, data: { ...n.data, imageDataUrl: index.get(url) } };
  });
  if (index.size === 0) return { p, answers, arts: null };
  return { p: { ...p, document: { ...p.document, nodes } }, answers, arts: [...index.keys()] };
}

/** A fresh context and page with the project behind a stubbed backend. */
export async function newBenchPage(browser, engine, p, { cpu = 1, label = "", answers = null, viewport = VIEWPORT, scale = 1 } = {}) {
  const context = await browser.newContext({ viewport, deviceScaleFactor: scale });
  const page = await context.newPage();
  await page.addInitScript(benchInit, packed(p, answers));
  page.on("pageerror", (e) => console.log(`  PAGE EXCEPTION${label ? ` (${label})` : ""}:`, String(e).slice(0, 300)));
  let cdp = null;
  if (engine === "chromium") {
    cdp = await context.newCDPSession(page);
    if (cpu > 1) await cdp.send("Emulation.setCPUThrottlingRate", { rate: cpu });
    await cdp.send("Performance.enable");
  }
  return { context, page, cdp };
}

/**
 * Presses the project open and waits for it.
 *
 * `old` is the definition the earlier numbers were taken with: from the
 * press until the device count in the DOM has not changed for a second.
 * `ms` is the one the gate uses: until every generated device and link is
 * drawn and no long task (in WebKit, no long frame) has been seen for 500 ms. `full`
 * is false when the drawn counts never reached what was generated.
 *
 * `part`: the page is one that does not draw everything it holds when it
 * opens (fans folded far out, devices out of sight not drawn). The open is
 * then over when what it draws has stopped changing and the page is quiet,
 * and the run says whether what is in sight is drawn another way (`inView`).
 */
export async function openProject(page, { nodes, edges }, { timeoutMs = 240_000, part = false } = {}) {
  await page.evaluate(({ nodes, edges, part }) => window.__bench.watchOpen(nodes, edges, part), { nodes, edges, part });
  const opened = Date.now();
  await page.locator(".cv-project-open").first().click();
  let last = -1;
  let stableSince = Date.now();
  for (;;) {
    const count = await page.evaluate(() => document.getElementsByClassName("react-flow__node").length + (window.__bench.far()?.devices ?? 0));
    if (count !== last) { last = count; stableSince = Date.now(); }
    else if (count > 0 && Date.now() - stableSince > 1000) break;
    if (Date.now() - opened > timeoutMs) break;
    await page.waitForTimeout(200);
  }
  const old = { wallMs: stableSince - opened, renderedNodes: last };
  if (await page.locator(".cv-recovery").count()) {
    await page.locator(".cv-recovery button", { hasText: "Keep what was saved" }).click();
  }
  let state;
  try {
    await page.waitForFunction(() => window.__bench.openState().done, null, { timeout: Math.max(10_000, timeoutMs - (Date.now() - opened)), polling: 100 });
    state = await page.evaluate(() => window.__bench.openState());
  } catch {
    state = { ...(await page.evaluate(() => window.__bench.openState())), timedOut: true };
  }
  const longtask = await page.evaluate(() => window.__bench.longtask);
  return {
    wallMs: state.done ? Math.round(state.ms) : null,
    countsMs: state.countsMs === null || state.countsMs === undefined ? null : Math.round(state.countsMs),
    drawnNodes: state.nodes, drawnEdges: state.edges, wantNodes: nodes, wantEdges: edges,
    full: Boolean(state.full), timedOut: Boolean(state.timedOut),
    quietBy: longtask ? "long tasks" : "frames over 50 ms",
    old,
  };
}

/** Waits until the page has been quiet for `ms`, and says how long that took. */
export const quiet = (page, ms = 500) => page.evaluate((ms) => window.__bench.quiet(ms), ms);

/** The flow's transform as drawn: translate in pane pixels, and the zoom. */
export async function viewOf(page) {
  return page.evaluate(() => {
    const el = document.querySelector(".react-flow__viewport");
    if (!el) return null;
    const m = new DOMMatrixReadOnly(getComputedStyle(el).transform);
    return { x: m.e, y: m.f, zoom: m.a };
  });
}

async function settledView(page, from) {
  let last = null;
  for (let i = 0; i < 40; i++) {
    await page.waitForTimeout(50);
    const v = await viewOf(page);
    const moved = !from || Math.abs(v.zoom - from.zoom) > 1e-9 || Math.abs(v.x - from.x) > 0.01 || Math.abs(v.y - from.y) > 0.01;
    if (last && moved && v.x === last.x && v.y === last.y && v.zoom === last.zoom) return v;
    last = v;
  }
  return last;
}

/** The middle of the canvas pane, in page pixels. */
export async function paneCentre(page) {
  const pane = await page.locator(".react-flow__pane").boundingBox();
  return { x: pane.x + pane.width / 2, y: pane.y + pane.height / 2, box: pane };
}

/**
 * The nearest point to `near` where the pointer is on empty canvas. A press
 * of the middle button on a device does not pan (devices carry React Flow's
 * `nopan`), so a pan has to start on the pane itself.
 */
export async function emptySpot(page, near) {
  return page.evaluate(({ x, y }) => {
    for (let r = 0; r <= 420; r += 6) {
      const steps = r === 0 ? 1 : Math.max(8, Math.round((2 * Math.PI * r) / 6));
      for (let k = 0; k < steps; k++) {
        const a = (2 * Math.PI * k) / steps;
        const px = x + r * Math.cos(a);
        const py = y + r * Math.sin(a);
        const el = document.elementFromPoint(px, py);
        // On a page drawn from far out the pane is under every device:
        // what the far view says is there is asked as well.
        if (el && el.classList.contains("react-flow__pane") && !window.__cvFar?.at(px, py)) return { x: px, y: py };
      }
    }
    return null;
  }, near);
}

/** Zooms with the wheel at `at` until the zoom is `zoom`. React Flow
 *  multiplies the zoom by 2^(−deltaY × 0.002) per wheel event; the factor is
 *  re-measured after each event, so a change there only costs a step. */
export async function zoomTo(page, zoom, at) {
  let perPx = 0.002;
  for (let i = 0; i < 24; i++) {
    const v = await viewOf(page);
    const need = Math.log2(zoom / v.zoom);
    if (Math.abs(need) < 0.0015) return v;
    const dy = Math.max(-1500, Math.min(1500, -need / perPx));
    await page.mouse.move(at.x, at.y);
    await page.mouse.wheel(0, dy);
    // A page of thousands of devices can take seconds over one turn of the
    // wheel: it is waited for, however long, before the view is read.
    for (let k = 0; k < 600; k++) {
      const now = await viewOf(page);
      if (Math.abs(now.zoom - v.zoom) > 1e-9) break;
      await page.waitForTimeout(50);
    }
    await quiet(page, 300);
    const w = await settledView(page, v);
    const got = Math.log2(w.zoom / v.zoom);
    if (Math.abs(got) > 1e-4 && Math.abs(dy) >= 1) perPx = Math.min(0.02, Math.max(0.0002, -got / dy));
  }
  throw new Error(`the zoom could not be brought to ${zoom}`);
}

/** Pans with the middle button, from empty canvas near `at`, until the
 *  flow's translation is `x`, `y`. */
export async function panTo(page, x, y, at) {
  for (let i = 0; i < 4; i++) {
    const v = await viewOf(page);
    const dx = x - v.x;
    const dy = y - v.y;
    if (Math.abs(dx) < 0.75 && Math.abs(dy) < 0.75) return v;
    const from = await emptySpot(page, at);
    if (!from) throw new Error("no empty canvas to pan from");
    await page.mouse.move(from.x, from.y);
    await page.mouse.down({ button: "middle" });
    const n = Math.max(2, Math.ceil(Math.hypot(dx, dy) / 40));
    for (let k = 1; k <= n; k++) await page.mouse.move(from.x + (dx * k) / n, from.y + (dy * k) / n);
    await page.mouse.up({ button: "middle" });
    await settledView(page, v);
  }
  return viewOf(page);
}

/** Brings the view to `view` (as `viewOf` gave it): the zoom about `at`,
 *  then the translation. */
export async function setView(page, view, at) {
  await zoomTo(page, view.zoom, at);
  return panTo(page, view.x, view.y, at);
}

/** The device whose element's centre is nearest the point, with that centre. */
export async function deviceNear(page, { x, y }) {
  return page.evaluate(({ x, y }) => {
    let best = null;
    for (const el of document.querySelectorAll(".react-flow__node")) {
      const r = el.getBoundingClientRect();
      if (r.width === 0) continue;
      const d = Math.hypot(r.x + r.width / 2 - x, r.y + r.height / 2 - y);
      if (!best || d < best.d) best = { d, x: r.x + r.width / 2, y: r.y + r.height / 2, id: el.getAttribute("data-id") };
    }
    if (best || !window.__cvFar || !window.__cvStore) return best;
    // A page drawn from far out has no element per device: the nearest one
    // the far view says a press would land on, from where the document has
    // it.
    const flow = document.querySelector(".react-flow");
    const vp = document.querySelector(".react-flow__viewport");
    if (!flow || !vp) return null;
    const box = flow.getBoundingClientRect();
    const m = new DOMMatrixReadOnly(getComputedStyle(vp).transform);
    const st = window.__cvStore.getState();
    const nodes = st.doc.pages.find((p) => p.id === st.doc.activePageId)?.nodes ?? [];
    const near = [];
    for (const n of nodes) {
      const px = box.left + (n.position.x + (n.width ?? 76) / 2) * m.a + m.e;
      const py = box.top + (n.position.y + (n.height ?? 76) / 2) * m.a + m.f;
      if (px < box.left + 20 || py < box.top + 20 || px > box.right - 20 || py > box.bottom - 20) continue;
      near.push({ d: Math.hypot(px - x, py - y), x: px, y: py, id: n.id });
    }
    near.sort((a, b) => a.d - b.d);
    return near.slice(0, 50).find((c) => window.__cvFar.at(c.x, c.y) === c.id) ?? null;
  }, { x, y });
}

/** Where a device's element is drawn on the flow, from its own transform. */
export async function nodeOffset(page, id) {
  return page.evaluate((id) => {
    const el = document.querySelector(`.react-flow__node[data-id="${CSS.escape(id)}"]`);
    if (!el) return null;
    const m = new DOMMatrixReadOnly(getComputedStyle(el).transform);
    return { x: m.e, y: m.f };
  }, id);
}

/**
 * Where step i of a gesture is, as a whole number of unit moves out from the
 * start. A gesture longer than one leg goes back and forth over the same
 * ground instead of running off the page: 60 steps is the one leg the earlier
 * numbers were taken with, so 60 steps is that gesture exactly.
 */
export const legOffset = (i, leg) => {
  const k = i % (2 * leg);
  return k <= leg ? k : 2 * leg - k;
};

/** The three gestures. `step()` is called once per input event and returns
 *  false when the scenario has run out of time. */
export const gestures = {
  async pan(page, from, steps, step) {
    await page.mouse.move(from.x, from.y);
    await page.mouse.down({ button: "middle" });
    for (let i = 1; i <= steps && step(); i++) {
      const o = legOffset(i, 60);
      await page.mouse.move(from.x - o * 6, from.y - o * 3);
    }
    await page.mouse.up({ button: "middle" });
  },
  /** Half the wheel events in and half out, as before, up to 60 of them;
   *  past that, 30 in, 30 out, and again. */
  async zoom(page, at, steps, step) {
    const half = Math.max(1, Math.min(30, Math.floor(steps / 2)));
    await page.mouse.move(at.x, at.y);
    for (let i = 0; i < steps && step(); i++) await page.mouse.wheel(0, Math.floor(i / half) % 2 === 0 ? -60 : 60);
  },
  async drag(page, target, steps, step) {
    await page.mouse.move(target.x, target.y);
    await page.mouse.down();
    for (let i = 1; i <= steps && step(); i++) {
      const o = legOffset(i, 60);
      await page.mouse.move(target.x + o * 4, target.y + o * 2);
    }
    await page.mouse.up();
  },
};

/** Mean, p95, max and the share over 50 ms of a list of frame intervals. */
export const stats = (intervals) => {
  const d = [...intervals].sort((a, b) => a - b);
  if (d.length === 0) return { frames: 0, meanMs: null, p95Ms: null, maxMs: null, over50Pct: null };
  const mean = d.reduce((s, x) => s + x, 0) / d.length;
  return {
    frames: d.length,
    meanMs: +mean.toFixed(1),
    p95Ms: +d[Math.min(d.length - 1, Math.floor(d.length * 0.95))].toFixed(1),
    maxMs: +d[d.length - 1].toFixed(1),
    over50Pct: +((100 * d.filter((x) => x > 50).length) / d.length).toFixed(1),
  };
};

/** Main-thread task time so far, from the engine's own counters (Chromium). */
async function taskMs(cdp) {
  if (!cdp) return null;
  const { metrics } = await cdp.send("Performance.getMetrics");
  const m = metrics.find((x) => x.name === "TaskDuration");
  return m ? m.value * 1000 : null;
}

/**
 * Names frame interval i (from frames[i] to frames[i + 1]) by the input
 * handled in it: the press, the release, which move or which wheel event,
 * or the frames after the release.
 */
export function phaseNamer(frames, inputs) {
  const at = (t) => {
    let lo = 0;
    let hi = frames.length - 2;
    if (hi < 0 || t < frames[0]) return -1;
    while (lo < hi) {
      const mid = (lo + hi + 1) >> 1;
      if (frames[mid] <= t) lo = mid; else hi = mid - 1;
    }
    return t < frames[lo + 1] ? lo : -1;
  };
  const tags = new Map();
  let moves = 0;
  let wheels = 0;
  let pressed = false;
  for (const [type, t] of inputs) {
    const i = at(t);
    // Moves are numbered from the press, so move k is step k of a drag or
    // a pan; a move with no button down is the pointer arriving.
    if (type === "pointerdown") { pressed = true; moves = 0; }
    if (type === "pointermove") moves += 1;
    if (type === "wheel") wheels += 1;
    if (i < 0) continue;
    const prev = tags.get(i);
    const name = type === "pointerdown" ? "press" : type === "pointerup" ? "release"
      : type === "wheel" ? (wheels === 1 ? "first wheel" : `wheel ${wheels}`) : pressed ? `move ${moves}` : "pointer arriving";
    // The press and the release name their frame over any move in it.
    if (!prev || name === "press" || name === "release" || (prev !== "press" && prev !== "release")) tags.set(i, name);
  }
  // A frame no input was handled in is named after the last one before it.
  const names = [];
  let last = null;
  for (let i = 0; i < frames.length - 1; i++) {
    const tag = tags.get(i);
    if (tag) last = tag;
    names.push(tag ?? (last ? `after ${last}` : "before any input"));
  }
  return { indexOf: at, name: (i) => names[i] ?? `frame ${i}` };
}

/**
 * Runs one gesture and measures it from the frames the page drew.
 *
 * The mean, p95, max and share over 50 ms are over every frame interval
 * from the start of the gesture to 250 ms after the last input the page
 * handled (bench-window.mjs): where the page keeps up with its input that
 * is 250 ms after the last one sent, as it always was.
 * Picked out of those: the press frame (the interval the press was handled
 * in), the release frame (the longer of the interval the release was
 * handled in and the one after, where work it scheduled lands), the first
 * frame (the interval of the first input of any kind), the worst frame, and
 * the worst apart from the first. `moves` are the intervals between the
 * press frame and the release. `busyMs` is the main thread's task time
 * over the gesture from the engine's counters (Chromium only). `longest`
 * are the ten longest intervals, each named by the input handled in it.
 */
export async function measure(page, cdp, run) {
  let steps = 0;
  const started0 = Date.now();
  const budget = measure.budgetMs;
  const step = () => {
    steps += 1;
    return Date.now() - started0 < budget;
  };
  await page.evaluate(() => new Promise((resolve) => {
    const b = window.__bench;
    b.inputs = [];
    b.recording = true;
    b.frames = [];
    b.framesOn = true;
    const tick = (t) => {
      if (!b.framesOn) return;
      b.frames.push(t);
      if (b.frames.length === 1) resolve();
      requestAnimationFrame(tick);
    };
    requestAnimationFrame(tick);
  }));
  const busy0 = await taskMs(cdp);
  const started = Date.now();
  await run(step);
  // Let the last frames of the gesture land before stopping the clock, and
  // then wait for the page itself: an engine that queues input it has not
  // handled yet (WebKit, on a slow page) is still drawing the gesture long
  // after the last input was sent.
  await page.waitForTimeout(TAIL_MS);
  for (let waited = 0; waited < measure.catchUpMs; waited += 50) {
    const state = await page.evaluate(() => {
      const b = window.__bench;
      const now = performance.now();
      const last = b.inputs.length ? b.inputs[b.inputs.length - 1][1] : 0;
      return { handled: b.inputs.length, sinceInputMs: now - last, framesAfter: b.frames.filter((t) => t > last).length, sinceBusyMs: now - b.quietFrom() };
    });
    if (caughtUp(state)) break;
    await page.waitForTimeout(50);
  }
  const wallMs = Date.now() - started;
  const got = await page.evaluate(() => {
    const b = window.__bench;
    b.framesOn = false;
    b.recording = false;
    return { frames: b.frames, inputs: b.inputs };
  });
  const inputs = got.inputs;
  const frames = gestureFrames(got.frames, inputs);
  const busy1 = await taskMs(cdp);
  const intervals = frames.slice(1).map((t, i) => t - frames[i]);
  const ph = phaseNamer(frames, inputs);
  const firstInput = inputs.find(([type]) => type === "pointerdown" || type === "wheel");
  const down = inputs.find(([type]) => type === "pointerdown");
  const up = inputs.find(([type]) => type === "pointerup");
  const firstI = firstInput ? ph.indexOf(firstInput[1]) : -1;
  const downI = down ? ph.indexOf(down[1]) : -1;
  const upI = up ? ph.indexOf(up[1]) : -1;
  const r1 = (x) => (x === null || x === undefined ? null : +x.toFixed(1));
  const releaseMs = upI >= 0 ? Math.max(intervals[upI], intervals[upI + 1] ?? 0) : null;
  const moves = downI >= 0 && upI > downI ? intervals.slice(downI + 1, upI) : [];
  const longest = intervals.map((ms, i) => ({ ms: r1(ms), i, phase: ph.name(i) })).sort((a, b) => b.ms - a.ms).slice(0, 10);
  return {
    wallMs, steps, ...stats(intervals),
    firstMs: firstI >= 0 ? r1(intervals[firstI]) : null,
    pressMs: downI >= 0 ? r1(intervals[downI]) : null,
    releaseMs: r1(releaseMs),
    worstAfterFirstMs: intervals.length ? r1(Math.max(0, ...intervals.filter((_, i) => i !== firstI))) : null,
    moves: stats(moves),
    busyMs: busy0 === null || busy1 === null ? null : Math.round(busy1 - busy0),
    longest,
    _frames: frames,
    _inputs: inputs,
  };
}
measure.budgetMs = 90_000;
/** How long a page is waited for to work through a gesture it was sent. */
measure.catchUpMs = 300_000;

/** How many times the element's style was written while `run` ran: a pan or
 *  a zoom writes the flow's transform, a drag the device's. None means the
 *  gesture moved nothing and its frames measured nothing.
 *
 *  A device of a page drawn from far out has no element: there, a drag is
 *  counted by the pictures the far view drew while it ran, and only if the
 *  document has the device (`moved`) somewhere else afterwards. */
export async function styleWrites(page, selector, run, moved = null) {
  const before = await page.evaluate(({ selector, moved }) => {
    const el = document.querySelector(selector);
    window.__styleWrites = 0;
    window.__styleObs?.disconnect();
    const at = (id) => {
      const s = window.__cvStore?.getState();
      const n = s?.doc.pages.find((p) => p.id === s.doc.activePageId)?.nodes.find((x) => x.id === id);
      return n ? { x: n.position.x, y: n.position.y } : null;
    };
    window.__benchAt = at;
    if (el) {
      window.__styleObs = new MutationObserver((list) => { window.__styleWrites += list.length; });
      window.__styleObs.observe(el, { attributes: true, attributeFilter: ["style", "transform"] });
    }
    return { element: Boolean(el), paints: window.__bench.far()?.paints ?? 0, at: moved ? at(moved) : null };
  }, { selector, moved });
  const out = await run();
  const writes = await page.evaluate(({ before, moved }) => {
    window.__styleObs?.disconnect();
    if (before.element || !moved) return window.__styleWrites;
    const now = window.__benchAt(moved);
    const went = before.at && now && (now.x !== before.at.x || now.y !== before.at.y);
    return went ? (window.__bench.far()?.paints ?? 0) - before.paints : 0;
  }, { before, moved });
  return { ...out, styleWrites: writes, far: !before.element && Boolean(moved) };
}

// ---------------------------------------------------------------------------
// The budget and the verdict.

/** The budget, per line, on the 2-core machine it was set on. */
export const BUDGET = {
  openMs: 2000,
  pan: { meanMs: 20, p95Ms: 50 },
  zoom: { meanMs: 20, p95Ms: 50 },
  drag: { meanMs: 33, p95Ms: 66 },
  /** A selection box drawn with the pointer: a drag of another thing. */
  box: { meanMs: 33, p95Ms: 66 },
  worstFrameMs: 100,
  /** A p95 is a whole number of frame steps give or take scheduling noise;
   *  it passes within this much of its budget. */
  p95SlackMs: 1,
};

/** What a scenario is judged as: `drag@0.6` is a drag. */
export const kindOf = (name) => name.split("@")[0];

export const SCENARIO_KEYS = ["meanMs", "p95Ms", "maxMs", "over50Pct", "firstMs", "pressMs", "releaseMs", "worstAfterFirstMs", "busyMs", "frames", "steps"];

/** The median of the numbers; null when any is missing. */
export const median = (xs) => {
  const v = xs.filter((x) => typeof x === "number" && Number.isFinite(x)).sort((a, b) => a - b);
  if (v.length === 0 || v.length < xs.length) return null;
  const m = v.length >> 1;
  return v.length % 2 ? v[m] : +((v[m - 1] + v[m]) / 2).toFixed(1);
};

/** The median of every metric over the runs of one size. */
export function medians(runs) {
  const names = [...new Set(runs.flatMap((r) => Object.keys(r.scenarios)))];
  const scenarios = {};
  for (const s of names) {
    const each = runs.map((r) => r.scenarios[s]).filter((x) => x && !x.error);
    scenarios[s] = Object.fromEntries(SCENARIO_KEYS.map((k) => [k, each.length ? median(each.map((x) => x[k])) : null]));
  }
  return {
    openMs: median(runs.map((r) => r.open.wallMs)),
    openOldMs: median(runs.map((r) => r.open.old.wallMs)),
    scenarios,
  };
}

/**
 * The verdict on one size's runs: the budget lines on the medians, and each
 * run's integrity — everything generated drawn, the link list the one
 * measured before, monitoring running where asked, every step taken, every
 * gesture moving something. Each entry is `{ line, ok, value, limit }`.
 */
export function judge(runs, med, { steps, monitor }) {
  const out = [];
  const line = (name, ok, value, limit) => out.push({ line: name, ok, value, limit });
  for (const r of runs) {
    if (!r.open.full) {
      line(`run ${r.run}: everything generated is drawn`, false,
        `${r.open.drawnNodes}/${r.open.wantNodes} devices, ${r.open.drawnEdges}/${r.open.wantEdges} links`, "all");
    }
    if (r.inView && r.inView.drawn < r.inView.want) {
      line(`run ${r.run}: every device in sight is drawn`, false, `${r.inView.drawn}/${r.inView.want} at zoom ${r.inView.zoom}`, "all");
    }
    if (r.linkSumKnown === false) line(`run ${r.run}: link list as measured before`, false, r.linkSum, "the known sum");
    if (monitor && (!r.monitoring || r.monitoring.error || r.monitoring.answered < r.monitoring.probes)) {
      line(`run ${r.run}: monitoring running`, false,
        r.monitoring?.error ?? `${r.monitoring?.answered}/${r.monitoring?.probes} probes answered`, "every probe answered");
    }
    for (const [name, s] of Object.entries(r.scenarios)) {
      if (name === "idle") continue;
      if (s.error) { line(`run ${r.run}: ${name}`, false, s.error, "ran"); continue; }
      if (s.steps < steps) line(`run ${r.run}: ${name} ran every step`, false, `${s.steps} steps`, `${steps}`);
      if (s.styleWrites === 0) line(`run ${r.run}: ${name} moved something`, false, "nothing moved", "the view or the device");
    }
  }
  if (med.openMs === null) line("open", false, "not reached in every run", `${BUDGET.openMs} ms`);
  else line("open", med.openMs <= BUDGET.openMs, `${med.openMs} ms`, `${BUDGET.openMs} ms`);
  for (const [name, m] of Object.entries(med.scenarios)) {
    const b = BUDGET[kindOf(name)];
    if (!b) continue;
    line(`${name} mean`, m.meanMs !== null && m.meanMs <= b.meanMs, `${m.meanMs} ms`, `${b.meanMs} ms`);
    line(`${name} p95`, m.p95Ms !== null && m.p95Ms <= b.p95Ms + BUDGET.p95SlackMs, `${m.p95Ms} ms`, `${b.p95Ms} ms + ${BUDGET.p95SlackMs}`);
    if (kindOf(name) === "drag" || kindOf(name) === "box") {
      line(`${name} worst frame, press and release included`, m.maxMs !== null && m.maxMs <= BUDGET.worstFrameMs,
        `${m.maxMs} ms (press ${m.pressMs}, release ${m.releaseMs})`, `${BUDGET.worstFrameMs} ms`);
    } else {
      line(`${name} worst frame after the first`, m.worstAfterFirstMs !== null && m.worstAfterFirstMs <= BUDGET.worstFrameMs,
        `${m.worstAfterFirstMs} ms (first ${m.firstMs})`, `${BUDGET.worstFrameMs} ms`);
    }
  }
  return out;
}

/**
 * Monitoring results arriving the way bench-real.mjs sends them, one probe
 * after another at `perSecond`, through the store's own `applyEngineEvent`.
 * The engine does not slow down for a busy page, so neither do these: a
 * timer that fires late sends every result that fell due meanwhile, as the
 * events queued behind a long task would arrive. Needs the store, which the
 * dev server and a build made with VITE_BENCH=1 leave reachable.
 */
export async function startSamples(page, perSecond) {
  return page.evaluate((perSecond) => {
    const s = window.__cvStore;
    if (!s) return false;
    s.setState({ session: { id: "bench", state: "running", startedAt: Date.now() }, runtime: new Map() });
    const probes = s.getState().doc.probes;
    const from = performance.now();
    let i = 0;
    window.__samples = setInterval(() => {
      const due = Math.floor(((performance.now() - from) * perSecond) / 1000);
      for (; i < due; i++) {
        const p = probes[i % probes.length];
        s.getState().applyEngineEvent({ kind: "sample", sessionId: "bench", status: "healthy",
          result: { probeId: p.id, rttMs: 1 + (i % 7), summary: "reply", timestampMs: Date.now(), outcome: "success" } });
      }
    }, 1000 / perSecond);
    return true;
  }, perSecond);
}

export const stopSamples = (page) => page.evaluate(() => clearInterval(window.__samples));

/** Waits until every probe has a result; returns how many have one. */
export async function everyProbeAnswered(page, timeoutMs = 60_000) {
  try {
    await page.waitForFunction(() => {
      const st = window.__cvStore.getState();
      return st.runtime.size >= st.doc.probes.length;
    }, null, { timeout: timeoutMs, polling: 200 });
  } catch {
    /* reported below */
  }
  return page.evaluate(() => {
    const st = window.__cvStore.getState();
    return { answered: st.runtime.size, probes: st.doc.probes.length };
  });
}

/**
 * What the canvas's DOM is made of: elements inside device elements, inside
 * link elements, and in the layer React Flow draws link labels into, per
 * device and per link; the rest of the flow; and how many of the flow's
 * elements have a layout box at all (an element under `display: none` has
 * none, and costs no layout or paint).
 */
export async function domCensus(page) {
  return page.evaluate(() => {
    const inside = (sel) => {
      let n = 0;
      for (const el of document.querySelectorAll(sel)) n += el.getElementsByTagName("*").length + 1;
      return n;
    };
    const flowEl = document.querySelector(".react-flow");
    const flowAll = flowEl ? [...flowEl.getElementsByTagName("*")] : [];
    const devices = document.querySelectorAll(".react-flow__node").length;
    const links = document.querySelectorAll(".react-flow__edge").length;
    const inDevices = inside(".react-flow__node");
    const inLinks = inside(".react-flow__edge");
    const labelLayer = document.querySelector(".react-flow__edgelabel-renderer");
    const inLabels = labelLayer ? labelLayer.getElementsByTagName("*").length : 0;
    const boxed = flowAll.filter((el) => el.getClientRects().length > 0).length;
    const r1 = (x) => +x.toFixed(1);
    return {
      all: document.getElementsByTagName("*").length,
      flow: flowAll.length,
      boxedInFlow: boxed,
      devices, links,
      inDevices, inLinks, inLabels,
      perDevice: devices ? r1(inDevices / devices) : null,
      perLink: links ? r1((inLinks + inLabels) / links) : null,
      perLinkOwn: links ? r1(inLinks / links) : null,
      restOfFlow: flowAll.length - inDevices - inLinks - inLabels,
    };
  });
}

// ---------------------------------------------------------------------------
// The engine's trace, summed by stage.

/** The categories profile-pan.mjs traced with, and three more: `toplevel`
 *  for the tasks themselves (main-thread busy time), `blink.user_timing` for
 *  the mark that lines the trace's clock up with the page's, and V8's own GC
 *  events. */
export const TRACE_CATEGORIES = [
  "devtools.timeline", "disabled-by-default-devtools.timeline", "cc", "blink",
  "toplevel", "blink.user_timing", "v8", "disabled-by-default-v8.gc",
];

export async function startTrace(cdp) {
  const events = [];
  const onData = (e) => events.push(...e.value);
  cdp.on("Tracing.dataCollected", onData);
  await cdp.send("Tracing.start", { traceConfig: { includedCategories: TRACE_CATEGORIES }, transferMode: "ReportEvents" });
  return async () => {
    const done = new Promise((r) => cdp.once("Tracing.tracingComplete", r));
    await cdp.send("Tracing.end");
    await done;
    cdp.off("Tracing.dataCollected", onData);
    return events;
  };
}

/** Puts a mark in the trace and returns its time in the page's clock, so
 *  the two clocks can be lined up. */
export const alignMark = (page) => page.evaluate(() => performance.mark("cv-bench-align").startTime);

export const STAGES = ["script", "style", "layout", "paint", "layerize", "raster", "hit-test", "gc", "other"];

/**
 * Which stage a trace event's own time belongs to, by its name, in the
 * order the rules are tried. An event no rule names (a task, a message, a
 * lifecycle wrapper) takes the stage of the nearest enclosing event that has
 * one, and is `other` with none: so the time inside Layout is layout however
 * finely the engine names its parts, and a task's own overhead is other.
 */
const STAGE_RULES = [
  ["gc", /^(MinorGC|MajorGC|V8\.GC|V8\.Scavenge|V8\.MarkCompact|BlinkGC\.|CppGC\.|ThreadState::(performIdleLazySweep|completeSweep))/],
  ["hit-test", /^(HitTest$|Blink\.HitTestDocumentUpdate\.|LayoutView::HitTest|EventHandler::HitTest)/],
  ["script", /^(FunctionCall|ProfileCall|EvaluateScript|v8\.|V8\.(Execute|Compile|Parse|Deoptimize|StackGuard)|TimerFire|EventDispatch|FireAnimationFrame|RunMicrotasks|FireIdleCallback|XHRReadyStateChange|XHRLoad)/],
  ["style", /^(UpdateLayoutTree|RecalculateStyles|ParseAuthorStyleSheet|Document::(recalcStyle|updateStyle|UpdateStyleAndLayoutTree)|StyleEngine::|Blink\.Style\.)/],
  ["layout", /^(Layout$|LocalFrameView::(layout|performLayout)|Blink\.(Layout|ForcedStyleAndLayout|IntersectionObservation)\.|ComputeIntersections|LayoutView::|LayoutBlock|LayoutNG)/],
  ["paint", /^(Paint$|PaintImage|PrePaint|UpdateLayerTree|PaintSetup|Blink\.(PrePaint|Paint)\.|LocalFrameView::Run(PrePaint|Paint)LifecyclePhase|PaintController|PaintLayerPainter)/],
  ["layerize", /^(Layerize|Commit$|CompositeLayers|UpdateLayer$|PaintArtifactCompositor|LocalFrameView::pushPaintArtifactToCompositor|Blink\.Compositing|ProxyMain::BeginMainFrame::commit|LayerTreeHost::(WaitForCommitCompletion|FinishCommit))/],
  ["raster", /^(RasterTask|Rasterize|ImageDecodeTask|Decode Image|Decode LazyPixelRef|DisplayItemList::Raster|ZeroCopyRasterBuffer|OneCopyRasterBuffer|GpuRasterBuffer)/],
];

const stageOf = (name) => STAGE_RULES.find(([, re]) => re.test(name))?.[0] ?? null;

/** A short, readable name for a trace event, with what it ran. */
function describe(e) {
  const d = e.args?.data ?? {};
  if (e.name === "FunctionCall" || e.name === "ProfileCall") {
    const where = d.url ? ` ${String(d.url).split("/").pop().split("?")[0]}:${d.lineNumber ?? "?"}` : "";
    return `${e.name} ${d.functionName || "(anonymous)"}${where}`;
  }
  if (e.name === "EventDispatch") return `EventDispatch ${d.type ?? ""}`;
  if (e.name === "TimerFire") return "TimerFire (setTimeout/setInterval)";
  return e.name;
}

/**
 * Sums a trace by stage over a window of the page's clock.
 *
 * Main-thread events are nested, so each is counted by its self time (its
 * length less its children's) and attributed to its stage (STAGE_RULES).
 * Raster runs on the page's worker threads and is summed there, so the
 * stages can add up to more than the main thread's busy time. `frames` are
 * frame times in the page's clock; each event goes to the frame interval it
 * started in, which is the interval it delayed. `markMs` is `alignMark`'s
 * time.
 */
export function traceStages(events, { markMs, from, to, frames = [], namer = null }) {
  const mark = events.find((e) => e.name === "cv-bench-align");
  if (!mark) return null;
  const offsetUs = mark.ts - markMs * 1000;
  const toUs = (ms) => ms * 1000 + offsetUs;
  const lo = toUs(from);
  const hi = toUs(to);
  const main = `${mark.pid}:${mark.tid}`;

  // Complete events per thread, B/E pairs made into complete ones.
  const byThread = new Map();
  const open = new Map();
  for (const e of events) {
    const key = `${e.pid}:${e.tid}`;
    let x = null;
    if (e.ph === "X" && e.dur !== undefined) x = { name: e.name, ts: e.ts, dur: e.dur, args: e.args };
    else if (e.ph === "B") { const s = open.get(key) ?? []; s.push(e); open.set(key, s); }
    else if (e.ph === "E") {
      const s = open.get(key);
      const b = s?.pop();
      if (b) x = { name: b.name, ts: b.ts, dur: e.ts - b.ts, args: { ...b.args, ...e.args } };
    }
    if (!x || x.ts + x.dur < lo || x.ts > hi) continue;
    if (!byThread.has(key)) byThread.set(key, []);
    byThread.get(key).push(x);
  }

  const totals = Object.fromEntries(STAGES.map((s) => [s, 0]));
  let busyUs = 0;
  const frameUs = frames.map(toUs);
  const perFrame = frames.length > 1 ? frames.slice(1).map(() => ({ stages: Object.fromEntries(STAGES.map((s) => [s, 0])), items: new Map() })) : [];
  const frameOf = (ts) => {
    let a = 0;
    let b = frameUs.length - 2;
    if (b < 0 || ts < frameUs[0] || ts >= frameUs[frameUs.length - 1]) return -1;
    while (a < b) {
      const m = (a + b + 1) >> 1;
      if (frameUs[m] <= ts) a = m; else b = m - 1;
    }
    return a;
  };

  for (const [key, list] of byThread) {
    const isMain = key === main;
    // Off the main thread only the page's own raster workers are its frame work.
    if (!isMain && !key.startsWith(`${mark.pid}:`)) continue;
    list.sort((a, b) => a.ts - b.ts || b.dur - a.dur);
    const stack = [];
    for (const e of list) {
      while (stack.length && stack[stack.length - 1].ts + stack[stack.length - 1].dur <= e.ts) stack.pop();
      const parent = stack[stack.length - 1];
      e.child = 0;
      e.stage = stageOf(e.name) ?? parent?.stage ?? null;
      if (parent) parent.child += Math.min(e.dur, parent.ts + parent.dur - e.ts);
      else if (isMain) busyUs += Math.min(e.ts + e.dur, hi) - Math.max(e.ts, lo);
      stack.push(e);
    }
    for (const e of list) {
      const stage = e.stage ?? "other";
      if (!isMain && stage !== "raster") continue;
      const self = Math.max(0, e.dur - e.child) / 1000;
      if (self === 0) continue;
      totals[stage] += self;
      const fi = frameOf(e.ts);
      if (fi < 0) continue;
      const f = perFrame[fi];
      f.stages[stage] += self;
      const label = isMain ? describe(e) : `${e.name} (raster worker)`;
      f.items.set(label, (f.items.get(label) ?? 0) + self);
    }
  }

  const r1 = (x) => +x.toFixed(1);
  const intervals = frames.slice(1).map((t, i) => t - frames[i]);
  const longest = intervals.map((ms, i) => ({ ms, i })).sort((a, b) => b.ms - a.ms).slice(0, 10).map(({ ms, i }) => ({
    ms: r1(ms),
    phase: namer ? namer(i) : `frame ${i}`,
    stages: Object.fromEntries(STAGES.map((s) => [s, r1(perFrame[i]?.stages[s] ?? 0)])),
    top: [...(perFrame[i]?.items ?? new Map()).entries()].sort((a, b) => b[1] - a[1]).slice(0, 4).map(([k, v]) => `${k} ${r1(v)} ms`),
  }));
  const n = Math.max(1, intervals.length);
  return {
    windowMs: r1(to - from),
    frames: intervals.length,
    busyMs: r1(busyUs / 1000),
    totals: Object.fromEntries(STAGES.map((s) => [s, r1(totals[s])])),
    perFrame: Object.fromEntries(STAGES.map((s) => [s, r1(totals[s] / n)])),
    longest,
  };
}

export function printStages(t, indent = "  ") {
  if (!t) {
    console.log(`${indent}(no alignment mark in the trace: stages not summed)`);
    return;
  }
  const head = STAGES.map((s) => s.padStart(9)).join("");
  console.log(`${indent}main-thread busy ${t.busyMs} ms over ${t.windowMs} ms, ${t.frames} frames`);
  console.log(`${indent}${"".padEnd(10)}${head}`);
  console.log(`${indent}${"total ms".padEnd(10)}${STAGES.map((s) => String(t.totals[s]).padStart(9)).join("")}`);
  console.log(`${indent}${"per frame".padEnd(10)}${STAGES.map((s) => String(t.perFrame[s]).padStart(9)).join("")}`);
  const nonScript = STAGES.filter((s) => s !== "script" && s !== "other").reduce((a, s) => a + t.perFrame[s], 0);
  console.log(`${indent}non-script stages per frame: ${nonScript.toFixed(1)} ms (style, layout, paint, layerize, raster, hit-test, gc)`);
  console.log(`${indent}the ${t.longest.length} longest frames:`);
  for (const f of t.longest) {
    const split = STAGES.filter((s) => f.stages[s] >= 0.5).map((s) => `${s} ${f.stages[s]}`).join(", ");
    // What the main thread was not seen doing in the interval: waiting on
    // the compositor or the GPU, or not given a CPU at all.
    const seen = STAGES.filter((s) => s !== "raster").reduce((a, s) => a + f.stages[s], 0);
    const unseen = f.ms - seen >= 0.5 ? `; not traced ${(f.ms - seen).toFixed(1)}` : "";
    console.log(`${indent}  ${String(f.ms).padStart(7)} ms  ${f.phase.padEnd(14)} ${split || "(nothing traced on the main thread)"}${unseen}`);
    if (f.top.length) console.log(`${indent}${"".padEnd(28)}${f.top.join("; ")}`);
  }
}

// ---------------------------------------------------------------------------
// Call counts from V8's precise coverage.

/** Decodes a source map's mappings into, per generated line, sorted
 *  `[column, sourceIndex]` pairs. */
function decodeMappings(mappings) {
  const chars = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
  const val = new Map([...chars].map((c, i) => [c, i]));
  const lines = [];
  let src = 0;
  for (const line of mappings.split(";")) {
    const segs = [];
    let col = 0;
    for (const seg of line.split(",")) {
      if (!seg) continue;
      const nums = [];
      let shift = 0;
      let acc = 0;
      for (const c of seg) {
        const d = val.get(c);
        acc += (d & 31) << shift;
        if (d & 32) shift += 5;
        else {
          nums.push(acc & 1 ? -(acc >>> 1) : acc >>> 1);
          acc = 0;
          shift = 0;
        }
      }
      col += nums[0];
      if (nums.length >= 4) {
        src += nums[1];
        segs.push([col, src]);
      }
    }
    lines.push(segs);
  }
  return lines;
}

/** Where in the original sources each offset of a script comes from, when
 *  the build left a map beside it (`vite build --sourcemap hidden`). */
async function sourceOf(url) {
  let text = "";
  let map = null;
  try {
    text = await (await fetch(url)).text();
    const res = await fetch(`${url}.map`);
    if (res.ok) map = await res.json();
  } catch {
    /* no source: functions are named by script and offset */
  }
  const starts = [0];
  for (let i = 0; i < text.length; i++) if (text.charCodeAt(i) === 10) starts.push(i + 1);
  const lines = map ? decodeMappings(map.mappings) : null;
  const lineOf = (offset) => {
    let a = 0;
    let b = starts.length - 1;
    while (a < b) {
      const m = (a + b + 1) >> 1;
      if (starts[m] <= offset) a = m; else b = m - 1;
    }
    return a;
  };
  return {
    text,
    hasMap: Boolean(map),
    file(offset) {
      if (!lines) return null;
      const line = lineOf(offset);
      const col = offset - starts[line];
      const segs = lines[line] ?? [];
      let best = null;
      for (const s of segs) if (s[0] <= col) best = s; else break;
      if (!best) for (let l = line - 1; l >= 0 && !best; l--) best = lines[l]?.[lines[l].length - 1] ?? null;
      return best ? map.sources[best[1]] : null;
    },
    line: (offset) => lineOf(offset) + 1,
  };
}

/** Starts counting calls. Only an unminified build has the names worth
 *  counting by: `npx vite build --minify false --sourcemap hidden`. */
export async function startCounting(cdp) {
  await cdp.send("Profiler.enable");
  await cdp.send("Profiler.startPreciseCoverage", { callCount: true, detailed: false });
  // Taking the coverage resets the counters: what is taken next is from here.
  await cdp.send("Profiler.takePreciseCoverage");
}

const shortFile = (f) => {
  if (!f) return null;
  const s = f.replace(/^(\.\.\/)+/, "").replace(/^.*?node_modules\//, "node_modules/");
  const m = /node_modules\/(@[^/]+\/[^/]+|[^/]+)(?:\/node_modules\/(@[^/]+\/[^/]+|[^/]+))?/.exec(s);
  if (m) return m[2] ? `${m[2]} (${m[1]}'s copy)` : m[1];
  return s.replace(/^.*?\bsrc\//, "src/");
};

/**
 * The calls made since `startCounting`, per function, with each function's
 * original file where the build has a map. Returns every function called at
 * least once, most calls first.
 */
export async function takeCounts(cdp) {
  const { result } = await cdp.send("Profiler.takePreciseCoverage");
  const sources = new Map();
  const out = [];
  for (const script of result) {
    if (!/^https?:/.test(script.url)) continue;
    if (!sources.has(script.url)) sources.set(script.url, await sourceOf(script.url));
    const src = sources.get(script.url);
    for (const fn of script.functions) {
      const r = fn.ranges[0];
      if (!r || r.count === 0) continue;
      const file = src.file(r.startOffset);
      out.push({
        name: fn.functionName || "(anonymous)",
        count: r.count,
        file: shortFile(file),
        where: file ? shortFile(file) : `${script.url.split("/").pop()}:${src.line(r.startOffset)}`,
        length: r.endOffset - r.startOffset,
        body: src.text.slice(r.startOffset, Math.min(r.endOffset, r.startOffset + 400)),
      });
    }
  }
  out.hasMap = [...sources.values()].some((s) => s.hasMap);
  return out.sort((a, b) => b.count - a.count);
}

/** Components and functions worth a line of their own. */
const NAMED = ["Canvas", "CanvasFlow", "Page", "InkStrokes", "LinkDots", "ClusterChips", "LiveEdgeInner", "LiveEdge",
  "DeviceNodeInner", "DeviceNode", "Rulers", "ColourLegend", "GuidePanel", "PageTabs", "HealthMiniMap", "StatusPanel",
  "TopBar", "layoutLinks", "getEdgePosition", "updateNodeInternals", "adoptUserNodes", "updateNodePositions"];

/**
 * The call counts the canvas work is judged by, per frame of the gesture.
 * Store updates are zustand's `setState`, told apart by the copy it is in:
 * React Flow's own (zustand 4, nested under @xyflow/react) or the app's.
 * React Flow's `useStore` selectors run through use-sync-external-store's
 * `memoizedSelector`, which the app's own store does not use.
 */
export function printCounts(counts, frames) {
  const per = (n) => (frames > 0 ? (n / frames).toFixed(1) : "-");
  const sum = (pred) => counts.filter(pred).reduce((s, f) => s + f.count, 0);
  // The build numbers a function whose name another binding in its module
  // takes: `const Page = memo(function Page …)` is called `Page2`. Counted
  // under the name it was written with.
  const named = (f) => f.name.replace(/(?<=[A-Za-z])\d+$/, "");
  if (!counts.some((f) => f.name === "Canvas" || f.name === "LiveEdgeInner")) {
    console.log("  (no function named Canvas or LiveEdgeInner was called: is this build minified? " +
      "COUNT=1 wants `npx vite build --minify false --sourcemap hidden`)");
  }
  const rfUpdates = sum((f) => f.name === "setState" && /@xyflow\/react's copy/.test(f.file ?? ""));
  const appUpdates = sum((f) => f.name === "setState" && f.file === "zustand");
  const selectors = sum((f) => f.name === "memoizedSelector");
  const labelSel = sum((f) => f.length < 300 && f.body.includes("react-flow__edgelabel-renderer"));
  console.log(`  call counts over ${frames} frames (per frame):`);
  if (counts.hasMap) {
    console.log(`    React Flow store updates     ${String(rfUpdates).padStart(8)}  (${per(rfUpdates)})`);
    console.log(`    app store updates            ${String(appUpdates).padStart(8)}  (${per(appUpdates)})`);
  } else {
    console.log("    store updates: the build has no source map to tell React Flow's zustand from the app's (--sourcemap hidden)");
  }
  console.log(`    React Flow selector calls    ${String(selectors).padStart(8)}  (${per(selectors)}${rfUpdates ? `; ${(selectors / rfUpdates).toFixed(1)} per React Flow update` : ""})`);
  console.log(`    EdgeLabelRenderer selector   ${String(labelSel).padStart(8)}  (${per(labelSel)})`);
  for (const name of NAMED) {
    const n = sum((f) => named(f) === name);
    console.log(`    ${name.padEnd(28)} ${String(n).padStart(8)}  (${per(n)})`);
  }
  const components = counts.filter((f) => /^[A-Z]/.test(f.name) && (f.file ?? "").startsWith("src/components/") && !NAMED.includes(named(f)));
  if (components.length) {
    console.log("    other components rendered:");
    for (const f of components.slice(0, 30)) console.log(`      ${f.name.padEnd(26)} ${String(f.count).padStart(8)}  (${per(f.count)})  ${f.where}`);
  }
  console.log("    most called:");
  for (const f of counts.slice(0, 25)) console.log(`      ${String(f.count).padStart(9)}  ${f.name}  ${f.where}`);
}

// ---------------------------------------------------------------------------
// The profilers: profile-drag.mjs and profile-pan.mjs.

/** Functions whose inclusive time the sampling profile lists by name. */
const WANT = /^(Canvas|CanvasFlow|LiveEdgeInner|DeviceNodeInner|NoteNode|layoutLinks|HealthMiniMap|MiniMap\w*|StatusPanel|TopBar|Inspector\w*|NodeRenderer\w*|EdgeRenderer\w*|EdgeWrapper|NodeWrapper|ReactFlow\w*|GraphView\w*|Page|InkStrokes|ClusterChips|Rulers|PageTabs|NavRail|Palette|GuidePanel|ColourLegend|LinkDots|draw|commitRoot\w*|performSyncWorkOnRoot|flushSync\w*|adoptUserNodes|updateNodeInternals|onNodesChange|route|portAnchors|jumpPointsOf|jumpsFor|pushChips|chipPush|litNodes|collapseView|branchFolder|setLinkLayout|notifyLinkLayout|StoreUpdater|useSyncExternalStore\w*|memoizedSelector|updateNodePositions|getEdgePosition|commitMutationEffects\w*|commitLayoutEffects\w*|flushPassiveEffects\w*|renderRootSync|recalculateStyle|.*MiniMap.*)\d*$/;
const REACT = /^(render|perform|flush|commit|begin|mount|reconcile|invoke|call|dispatch|batched|process|work|schedule|recursively|execute|bubble|complete|create|diff|validate|warn|check|should|prepare|finalize|append|insert|mark|ReactElement|jsx|safely|attempt|bail|clone|push|pop|accumulate|extract|traverse|coerce|throw|resolve|enqueue|entangle|ensure|request|find|unstable|restore|detach|track|construct|describe|print|error|console|capture|logCaptured|basic|force|did|will|pick|include|scheduler|handle|update[A-Z]|set[A-Z]|get[A-Z]|use[A-Z]|is[A-Z]|has[A-Z])/;

/** The sampling profile as the profilers always printed it: inclusive time
 *  of the functions worth naming (every function that is not React's own
 *  with ALL=1), then self time. */
function printSampled(profile, all) {
  const self = new Map();
  const byId = new Map(profile.nodes.map((n) => [n.id, n]));
  profile.samples.forEach((id, i) => {
    const n = byId.get(id);
    const key = `${n.callFrame.functionName || "(anon)"} ${n.callFrame.url.split("/").pop().split("?")[0]}:${n.callFrame.lineNumber}`;
    self.set(key, (self.get(key) ?? 0) + (profile.timeDeltas[i] ?? 0));
  });
  const total = [...self.values()].reduce((s, x) => s + x, 0);
  // Inclusive time by function name, counting a name once per stack.
  const selfById = new Map();
  profile.samples.forEach((id, i) => selfById.set(id, (selfById.get(id) ?? 0) + (profile.timeDeltas[i] ?? 0)));
  const incl = new Map();
  const walk = (id, seen) => {
    const n = byId.get(id);
    let sum = selfById.get(id) ?? 0;
    const name = n.callFrame.functionName;
    const fresh = name && !seen.has(name);
    if (fresh) seen.add(name);
    for (const c of n.children ?? []) sum += walk(c, seen);
    if (fresh) { seen.delete(name); incl.set(name, (incl.get(name) ?? 0) + sum); }
    return sum;
  };
  walk(profile.nodes[0].id, new Set());
  console.log("inclusive:");
  for (const [k, v] of [...incl.entries()].filter(([k]) => (all ? !REACT.test(k) : WANT.test(k))).sort((a, b) => b[1] - a[1]).slice(0, 40)) {
    console.log(`${((100 * v) / total).toFixed(1).padStart(5)}%  ${k}`);
  }
  console.log("self:");
  for (const [k, v] of [...self.entries()].sort((a, b) => b[1] - a[1]).slice(0, 26)) console.log(`${((100 * v) / total).toFixed(1).padStart(5)}%  ${k}`);
}

/**
 * Where the main thread goes during one gesture, on the campus fixture
 * (bench-real.mjs) or, with GRID=n, on the bench grid of a row.
 *
 * - GRID=n LINKS=m and the bench's row options: ROW=G1|G2 (which also sets
 *   GRID=500 when it is not given), PATH_TYPE, LABELS, ART, MONITOR and
 *   ZOOM=fit|1|0.6, the zoom of the bench row being explained. ROW=G2
 *   profiles at 100%; ZOOM=0.6 explains its second drag.
 * - CPU: the slowdown Chromium is asked for. 1 on the grid, where the gate
 *   rows are measured unthrottled; 4 on the campus, as before.
 * - STEPS: input events in the gesture (50).
 * - TRACE=1: the engine's trace summed by stage (script, style, layout,
 *   paint, layerize, raster, hit-test, GC), per frame, and the ten longest
 *   frames named by the input handled in them, each split by stage with the
 *   work that filled it.
 * - COUNT=1: call counts per frame from V8's precise coverage, against an
 *   unminified build with its map beside it, which names the functions and
 *   tells React Flow's own store from the app's:
 *       VITE_BENCH=1 npx vite build --minify false --sourcemap hidden --outDir /tmp/cv-count
 *   Counting slows the page, so its frame times are not measurements.
 * - LIVE=1 (campus): every probe set healthy before the gesture.
 * - ALL=1: every non-React function in the inclusive list. CSS=…: a rule
 *   added before measuring.
 */
export async function profileMain({ kind }) {
  const env = process.env;
  const url = env.CV_URL ?? "http://localhost:5173/";
  const rows = {
    G1: { links: 2000, pathType: "smoothstep", labels: false, monitor: false, zoom: "fit" },
    G2: { links: 2000, pathType: "bezier", labels: true, monitor: true, zoom: "1" },
  };
  const row = env.ROW ? rows[env.ROW] : null;
  if (env.ROW && !row) throw new Error(`ROW=${env.ROW}: there is no such row (G1 or G2)`);
  const grid = env.GRID ? Number(env.GRID) : row ? 500 : null;
  const flagOf = (v, d) => (v === undefined || v === "" ? d : v === "1" || v === "true");
  const cpu = Number(env.CPU ?? (grid ? 1 : 4));
  const steps = Number(env.STEPS ?? 50);

  let p;
  let zoom = null;
  let monitor = false;
  if (grid) {
    const { project } = await import("./bench-project.mjs");
    monitor = flagOf(env.MONITOR, row?.monitor ?? false);
    p = project(grid, {
      links: env.LINKS ? Number(env.LINKS) : row?.links,
      pathType: env.PATH_TYPE || row?.pathType || "smoothstep",
      labels: flagOf(env.LABELS, row?.labels ?? false),
      art: flagOf(env.ART, false),
      monitoring: monitor,
    });
    zoom = env.ZOOM || row?.zoom || "fit";
  } else {
    const { campus } = await import("./bench-real.mjs");
    p = campus(env.PATH_TYPE ?? "bezier");
  }
  const { browser } = await launch("chromium");
  const { context, page, cdp } = await newBenchPage(browser, "chromium", p, { cpu });
  page.on("console", (m) => { if (m.type() === "error") console.log("CONSOLE:", m.text().slice(0, 300)); });
  try {
    await page.goto(url, { waitUntil: "networkidle" });
    const open = await openProject(page, { nodes: p.document.nodes.length, edges: p.document.edges.length }, { timeoutMs: 120_000 });
    console.log(`${grid ? `grid ${grid} devices, ${p.document.edges.length} links` : "campus"} at CPU x${cpu}: open ${open.wallMs ?? "-"} ms, ` +
      `${open.drawnNodes}/${open.wantNodes} devices and ${open.drawnEdges}/${open.wantEdges} links drawn`);
    await quiet(page, 500);
    const centre = await paneCentre(page);
    if (grid) {
      if (monitor) {
        const started = await startSamples(page, Number(env.MONITOR_RATE ?? 60));
        console.log(started ? `monitoring: ${JSON.stringify(await everyProbeAnswered(page))}` : "monitoring: the store is not reachable (VITE_BENCH=1)");
      }
      if (zoom !== "fit") await zoomTo(page, Number(zoom), centre);
    } else {
      // The campus as it was always profiled: six notches in on the middle.
      await page.mouse.move(centre.x, centre.y);
      for (let i = 0; i < 6; i++) await page.mouse.wheel(0, -120);
      await page.waitForTimeout(800);
      if (env.LIVE === "1") {
        await page.evaluate(() => {
          const s = window.__cvStore;
          const runtime = new Map();
          for (const pr of s.getState().doc.probes) runtime.set(pr.id, { probeId: pr.id, status: "healthy", lastRttMs: 2, lastSuccessMs: Date.now(), lastFailureMs: null, lastSummary: "reply", consecutiveFailures: 0, failureThreshold: 3 });
          s.setState({ session: { id: "bench", state: "running", startedAt: Date.now() }, runtime });
        });
        await page.waitForTimeout(1500);
      }
    }
    await quiet(page, 500);
    const view = await viewOf(page);
    const census = await domCensus(page);
    console.log(`view: zoom ${view.zoom.toFixed(3)}`);
    console.log(`dom: ${census.all} elements, ${census.flow} in the flow (${census.boxedInFlow} with a layout box); ` +
      `${census.perDevice} per device, ${census.perLink} per link (${census.perLinkOwn} in the link's own element, ` +
      `${census.inLabels} in the label layer), ${census.restOfFlow} elsewhere in the flow`);

    // Where the gesture starts.
    const target = await deviceNear(page, centre);
    let from = null;
    if (kind === "drag") {
      from = target;
      console.log("dragging", target.id, await page.evaluate(({ x, y }) => {
        const e = document.elementFromPoint(x, y);
        return `${e?.tagName}.${e?.className?.baseVal ?? e?.className}`;
      }, target));
    } else if (kind === "pan") {
      from = grid ? await emptySpot(page, centre) : { x: centre.x + 200, y: centre.y + 200 };
      if (!from) throw new Error("no empty canvas near the middle to pan from");
    } else {
      from = centre;
    }
    const posOf = async () => {
      const viaStore = await page.evaluate((id) => {
        const s = window.__cvStore;
        if (!s) return null;
        const d = s.getState().doc;
        const pg = d.pages.find((x) => x.id === d.activePageId) ?? d.pages[0];
        return pg.nodes.find((n) => n.id === id)?.position ?? null;
      }, target.id);
      return viaStore ?? nodeOffset(page, target.id);
    };
    const before = await posOf();
    if (grid) {
      await page.mouse.move(from.x, from.y);
      await quiet(page, 500);
    }
    if (env.CSS) { await page.addStyleTag({ content: env.CSS }); await page.waitForTimeout(500); }

    const metrics = async () => Object.fromEntries((await cdp.send("Performance.getMetrics")).metrics.map((m) => [m.name, m.value]));
    const m0 = await metrics();
    const stopTrace = env.TRACE ? await startTrace(cdp) : null;
    const counting = env.COUNT === "1";
    if (counting) await startCounting(cdp);
    const sampling = env.PROFILE !== "0";
    if (sampling) {
      await cdp.send("Profiler.enable");
      await cdp.send("Profiler.start");
    }
    const markMs = stopTrace ? await alignMark(page) : 0;
    const started = Date.now();
    const result = await measure(page, cdp, (step) => gestures[kind](page, from, steps, step));
    const wall = Date.now() - started;
    const counts = counting ? await takeCounts(cdp) : null;
    const profile = sampling ? (await cdp.send("Profiler.stop")).profile : null;
    const events = stopTrace ? await stopTrace() : null;
    const m1 = await metrics();

    console.log("moved", JSON.stringify(before), "->", JSON.stringify(await posOf()));
    const ms = (k) => ((m1[k] - m0[k]) * 1000).toFixed(0);
    console.log(`engine: script ${ms("ScriptDuration")} ms, style ${ms("RecalcStyleDuration")} ms (${m1.RecalcStyleCount - m0.RecalcStyleCount} passes), ` +
      `layout ${ms("LayoutDuration")} ms (${m1.LayoutCount - m0.LayoutCount} passes), all tasks ${ms("TaskDuration")} ms; ${m1.Nodes} DOM nodes`);
    console.log(`${steps} steps in ${wall} ms; frames mean ${result.meanMs} p95 ${result.p95Ms} max ${result.maxMs}` +
      (kind === "drag" ? `; press ${result.pressMs} release ${result.releaseMs}` : `; first ${result.firstMs} worst after first ${result.worstAfterFirstMs}`) +
      `${counting ? " (counting calls: not a measurement)" : ""}`);
    if (events) {
      const frames = result._frames;
      const namer = phaseNamer(frames, result._inputs);
      console.log("stages:");
      printStages(traceStages(events, { markMs, from: frames[0], to: frames[frames.length - 1], frames, namer: namer.name }));
    }
    if (counts) printCounts(counts, result.frames);
    if (profile) printSampled(profile, Boolean(env.ALL));
    if (monitor) await stopSamples(page);
  } finally {
    await context.close();
    await browser.close();
  }
}

/** Runs in the page before React loads: counts commits and the components
 *  each one rendered, through the hook React reports its commits to. */
export function commitCounter() {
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
  c.stop = (most = 40) => { c.on = false; return { commits: c.commits, rendered: [...c.rendered.entries()].sort((a, b) => b[1] - a[1]).slice(0, most) }; };
}
