// What every harness drives the app with: Playwright's Chromium, with a page
// that can say when it has finished what an action set off.
//
// A harness used to act, sleep a few hundred milliseconds and then look.
// That passes only while the machine is quick enough: under load, or with
// other harness runs beside it, the app had not finished and the check read
// the state from before. `settle(page)` waits for the thing itself instead:
// the page has no timer pending that it set for less than LONG_MS, no fetch,
// IndexedDB transaction or worker reply outstanding, no finite animation
// running, no request in flight, and its DOM stayed unchanged across a full
// round of tasks and two frames. The deadline is only there so a page that
// never comes to rest fails with what it is still busy with, rather than
// hanging the run.
//
// Timers of LONG_MS or more are a schedule (a lock refresh, a recovery
// write, an expiry), not the reply to an action, and are not waited for.
// Repeating timers (setInterval) are not waited for either: they never end.
import { mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { chromium as playwrightChromium, webkit as playwrightWebkit } from "playwright";

const LONG_MS = 10_000;
/** How long an action or a wait may take before the harness calls it hung. */
export const HANG_MS = 120_000;

// Runs in every frame before the app's own scripts.
function tracker(longMs) {
  if (window.__cvIdle) return;
  const timers = new Map();
  let io = 0;
  const ioDone = () => { io = Math.max(0, io - 1); };
  const at = () => (new Error().stack ?? "").split("\n").slice(3, 5).map((l) => l.trim()).join(" < ");

  const setT = window.setTimeout.bind(window);
  const clearT = window.clearTimeout.bind(window);
  const clearI = window.clearInterval.bind(window);
  window.setTimeout = function (fn, ms, ...args) {
    const delay = Number(ms) || 0;
    if (typeof fn !== "function" || delay >= longMs) return setT(fn, ms, ...args);
    let id;
    const run = function (...a) { timers.delete(id); return fn.apply(this, a); };
    id = setT(run, ms, ...args);
    timers.set(id, { delay, since: performance.now(), at: at() });
    return id;
  };
  window.clearTimeout = function (id) { timers.delete(id); return clearT(id); };
  // The two share one set of ids.
  window.clearInterval = function (id) { timers.delete(id); return clearI(id); };

  const fetch0 = window.fetch?.bind(window);
  if (fetch0) {
    window.fetch = function (...a) {
      io++;
      let p;
      try { p = fetch0(...a); } catch (e) { ioDone(); throw e; }
      return p.finally(ioDone);
    };
  }
  const send0 = XMLHttpRequest.prototype.send;
  XMLHttpRequest.prototype.send = function (...a) {
    io++;
    this.addEventListener("loadend", ioDone, { once: true });
    try { return send0.apply(this, a); } catch (e) { ioDone(); throw e; }
  };
  if (window.IDBDatabase) {
    const tx0 = IDBDatabase.prototype.transaction;
    IDBDatabase.prototype.transaction = function (...a) {
      const tx = tx0.apply(this, a);
      io++;
      let done = false;
      const end = () => { if (!done) { done = true; ioDone(); } };
      tx.addEventListener("complete", end);
      tx.addEventListener("abort", end);
      tx.addEventListener("error", end);
      return tx;
    };
    const open0 = IDBFactory.prototype.open;
    IDBFactory.prototype.open = function (...a) {
      const req = open0.apply(this, a);
      io++;
      let done = false;
      const end = () => { if (!done) { done = true; ioDone(); } };
      req.addEventListener("success", end);
      req.addEventListener("error", end);
      req.addEventListener("blocked", end);
      return req;
    };
    const del0 = IDBFactory.prototype.deleteDatabase;
    IDBFactory.prototype.deleteDatabase = function (...a) {
      const req = del0.apply(this, a);
      io++;
      let done = false;
      const end = () => { if (!done) { done = true; ioDone(); } };
      req.addEventListener("success", end);
      req.addEventListener("error", end);
      req.addEventListener("blocked", end);
      return req;
    };
  }
  // A module loaded by import(): the harness runs' dev server hands the page
  // its code with each import() passed through here (see
  // scripts/harness-imports.mjs). The browser fetches the module and what it
  // imports by itself, with nothing of the page's own outstanding, so without
  // this the page looked idle between one module arriving and the next one
  // being asked for. The promise handed back is the import's own.
  window.__cvImport = (loading) => {
    io++;
    let done = false;
    const end = () => { if (!done) { done = true; ioDone(); } };
    loading.then(end, end);
    return loading;
  };
  // A worker answers each request it is sent (the layout worker does).
  if (window.Worker) {
    const W = window.Worker;
    window.Worker = class extends W {
      constructor(...a) {
        super(...a);
        this.__asked = 0;
        this.addEventListener("message", () => { if (this.__asked > 0) { this.__asked--; ioDone(); } });
        this.addEventListener("error", () => { while (this.__asked > 0) { this.__asked--; ioDone(); } });
      }
      postMessage(...a) { this.__asked++; io++; return super.postMessage(...a); }
      terminate() { while (this.__asked > 0) { this.__asked--; ioDone(); } return super.terminate(); }
    };
  }

  let mutations = 0;
  const watch = () => new MutationObserver(() => { mutations++; })
    .observe(document, { subtree: true, childList: true, attributes: true, characterData: true });
  if (document.documentElement) watch(); else document.addEventListener("readystatechange", watch, { once: true });

  // One task after everything already queued, and one frame. A page whose
  // frames are not being drawn (a window behind another) still moves on.
  const task = () => new Promise((r) => { const c = new MessageChannel(); c.port1.onmessage = () => r(); c.port2.postMessage(0); });
  const frame = () => new Promise((r) => {
    let done = false;
    const go = () => { if (!done) { done = true; r(); } };
    requestAnimationFrame(go);
    setT(go, 100);
  });
  const busy = () => {
    const out = [];
    for (const t of timers.values()) out.push(`timer ${t.delay} ms set ${Math.round(performance.now() - t.since)} ms ago at ${t.at}`);
    if (io) out.push(`${io} fetch/IndexedDB/worker/import() request(s) outstanding`);
    for (const a of document.getAnimations?.() ?? []) {
      if (a.playState !== "running") continue;
      const iters = a.effect?.getTiming?.().iterations;
      if (iters === Infinity) continue;
      out.push(`animation ${a.animationName ?? a.transitionProperty ?? a.id ?? ""}`.trim());
    }
    return out;
  };
  window.__cvIdle = {
    importsTracked: () => document.querySelector('meta[name="cv-imports-tracked"]') !== null,
    async quiet() {
      const before = mutations;
      const pending0 = busy();
      await task(); await frame(); await task(); await frame();
      const pending = busy();
      return { busy: pending.length ? pending : pending0, changed: mutations !== before };
    },
  };
}

const inflight = new WeakMap();
const watchRequests = (page) => {
  if (inflight.has(page)) return;
  const live = new Set();
  inflight.set(page, live);
  page.on("request", (r) => live.add(r));
  page.on("requestfinished", (r) => live.delete(r));
  page.on("requestfailed", (r) => live.delete(r));
};

// The harnesses drive the application as somebody who keeps the dock along the
// bottom open has it: opened once, which this machine remembers. A page asked
// for with `newInstall: true` starts as the first start does, with nothing
// remembered.
const dockKeptOpen = () => {
  try {
    if (localStorage.getItem("corelens.view.panelOpen") === null) localStorage.setItem("corelens.view.panelOpen", "1");
  } catch { /* a frame with no storage of its own */ }
};

const prepare = async (context, { newInstall = false } = {}) => {
  await context.addInitScript(tracker, LONG_MS);
  if (!newInstall) await context.addInitScript(dockKeptOpen);
  context.setDefaultTimeout(HANG_MS);
  context.setDefaultNavigationTimeout(HANG_MS);
  for (const p of context.pages()) watchRequests(p);
  context.on("page", watchRequests);
  return context;
};

const wrapBrowser = (browser) => {
  const newContext = browser.newContext.bind(browser);
  browser.newContext = async ({ newInstall, ...options } = {}) => prepare(await newContext(options), { newInstall });
  // A page opened straight from the browser has a context of its own.
  browser.newPage = async (...a) => {
    const context = await browser.newContext(...a);
    const page = await context.newPage();
    // Closing the page closes the context it came with, as Playwright does.
    page.once("close", () => { context.close().catch(() => {}); });
    return page;
  };
  return browser;
};

/** What a check drives the app with: Chromium, or with BROWSER=webkit the
 *  engine the application's window is on a Mac and on Linux. Any check runs
 *  in either:
 *
 *      BROWSER=webkit ONLY='^selection$' bash scripts/run-harnesses.sh
 *
 *  (`npx playwright install webkit` first.) */
const engine = process.env.BROWSER === "webkit" ? playwrightWebkit : playwrightChromium;
export const chromium = {
  async launch(...a) { return wrapBrowser(await engine.launch(...a)); },
  async launchPersistentContext(...a) { return prepare(await engine.launchPersistentContext(...a)); },
};

/** Playwright's WebKit, with the same page: for a check of something WebKit
 *  does and Chromium does not. The application's window is WebKit on a Mac
 *  and on Linux. */
export const webkit = {
  async launch(...a) { return wrapBrowser(await playwrightWebkit.launch(...a)); },
};

/** Waits until the page has finished what has been set off in it: see the
 *  top of this file. Fails, saying what is still going on, if it has not
 *  come to rest within `timeout`. */
let untrackedSaid = false;
export async function settle(page, { timeout = HANG_MS } = {}) {
  const deadline = Date.now() + timeout;
  let last = null;
  if (!untrackedSaid && await page.evaluate(() => window.__cvIdle?.importsTracked() === false)) {
    untrackedSaid = true;
    console.error("settle: this page's server does not count its import() calls (start it as scripts/run-harnesses.sh does, with scripts/harness-imports.mjs), so settle may return while a module is still loading");
  }
  for (;;) {
    const state = await page.evaluate(() => window.__cvIdle ? window.__cvIdle.quiet() : null);
    if (state === null) throw new Error("settle: this page was not opened through e2e/harness.mjs, so it cannot tell when it is idle");
    const requests = [...(inflight.get(page) ?? [])].map((r) => `request ${r.method()} ${r.url()}`);
    if (!state.busy.length && !state.changed && !requests.length) return;
    last = { ...state, requests };
    if (Date.now() > deadline) {
      throw new Error(`settle: the page was still busy after ${timeout} ms: ${JSON.stringify(last)}`);
    }
  }
}

/** Reads `read` until `ok` holds of what it returns, and returns that; after
 *  `timeout` returns the last reading, so the check that follows fails with
 *  it in its message. For a state reached by something the page does not
 *  itself schedule (another process, a file, a server). */
export async function until(read, ok, { timeout = HANG_MS, every = 50 } = {}) {
  const deadline = Date.now() + timeout;
  for (;;) {
    const value = await read();
    if (ok(value) || Date.now() > deadline) return value;
    await new Promise((r) => setTimeout(r, every));
  }
}

/** Waits until the page has drawn `n` more frames: for a page that is
 *  meant to stay busy (a drag held at the edge scrolls the diagram on every
 *  frame), where what is wanted is that a frame has been drawn since the
 *  last input. */
export async function frames(page, n = 2) {
  await page.evaluate((count) => new Promise((resolve) => {
    let left = count;
    const next = () => (--left <= 0 ? resolve() : requestAnimationFrame(next));
    requestAnimationFrame(next);
  }), n);
}

/** A directory of this run's own for files a harness writes when it is not
 *  told where: a fixed name in /tmp is shared by every run on the machine. */
export const scratchDir = (name) => mkdtempSync(join(tmpdir(), `corelens-${name}-`));

/** Starts recording each text the element shows, for a state that is
 *  meant to pass ("Copied" on a button for a moment): a check then asks
 *  whether it was shown, rather than racing the timer that takes it away.
 *  Returns a function that reads what has been shown so far. */
export async function recordTexts(locator) {
  await locator.evaluate((el) => {
    const seen = [el.innerText];
    new MutationObserver(() => {
      const text = el.innerText;
      if (seen[seen.length - 1] !== text) seen.push(text);
    }).observe(el, { subtree: true, childList: true, characterData: true, attributes: true });
    el.__cvTexts = seen;
  });
  return () => locator.evaluate((el) => el.__cvTexts);
}

/** Starts recording each value `pick(state)` takes in the app's store, for
 *  a state that does not last (the unsaved flag, cleared by the autosave a
 *  moment later): a check then asks whether it was ever reached. Returns a
 *  function that reads the values so far, the one at the start first. */
export async function recordStore(page, pick) {
  const key = await page.evaluate((src) => {
    const read = new Function(`return (${src});`)();
    const store = window.__cvStore;
    const seen = [read(store.getState())];
    store.subscribe((state) => {
      const value = read(state);
      if (seen[seen.length - 1] !== value) seen.push(value);
    });
    window.__cvRecorded = window.__cvRecorded ?? [];
    return window.__cvRecorded.push(seen) - 1;
  }, pick.toString());
  return () => page.evaluate((k) => window.__cvRecorded[k], key);
}

/** Shows one section of the Settings open on the page (`ai`, `licence`,
 *  `sftp`…): Settings shows one section at a time, picked in its list. */
export async function openSettingsSection(page, id) {
  await page.locator(`.cv-settings-nav-item[data-section="${id}"]`).click();
  await settle(page);
}

/** Answers the window's own question (lib/ask.ts) once it is on screen:
 *  `yes` presses the button that goes ahead, otherwise the one that keeps.
 *  Gives the question's text, or null when no question came. */
export async function answerAsk(page, yes) {
  const ask = page.locator('[data-region="ask"]');
  if (!(await ask.waitFor({ timeout: 5000 }).then(() => true, () => false))) return null;
  const text = await ask.innerText();
  await ask.locator(`[data-action="ask-${yes ? "yes" : "no"}"]`).click();
  await settle(page);
  return text;
}
