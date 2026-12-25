// The copy of unsaved work kept against an ending nobody is asked about: a
// crash, or the system ending the application without the page being asked,
// as macOS does for Quit from the Dock and for logging out. On a page of a
// thousand devices, each with the tables a discovery reads: a change is in
// the copy about two seconds after it; while changes go on the copy is
// written every two seconds and no oftener; no write holds the page long
// enough to be seen; and a project that is view only is never written.
// Invented names and documentation addresses only.
//
//     npm run dev            # in another terminal
//     node e2e/recoverycopy.mjs
//
// BROWSER=webkit runs it in the engine the application's window is on a Mac
// and on Linux.
import { chromium, settle, until, webkit } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;
const ID = "rc";
const DEVICES = Number(process.env.DEVICES ?? 1000);

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const ports = (n) => Array.from({ length: 28 }, (_, p) => ({
  port: `Gi1/0/${p + 1}`, description: p % 4 === 0 ? `uplink ${n}-${p}` : undefined, status: p % 3 ? "connected" : "notconnect", speed: "1000", duplex: "full", mode: "access", vlan: 10 + (p % 5),
}));
const nodes = Array.from({ length: DEVICES }, (_, n) => ({
  id: `d${n}`, type: "device", position: { x: (n % 40) * 160, y: Math.floor(n / 40) * 160 }, width: 76, height: 76,
  data: {
    label: `EXAMPLE-SW-${n}`, deviceType: "access-switch", tags: [], addresses: [{ id: `a${n}`, label: "mgmt", address: `198.18.${Math.floor(n / 250)}.${(n % 250) + 1}` }],
    locked: false, maintenance: false, showDetails: false, vendor: "Cisco", model: "C9200L-24T-4G", serial: `FIX${100000 + n}`, softwareVersion: "17.9.4",
    inventory: { collectedAt: NOW, uptimeSeconds: 86400 + n, ports: ports(n), vlans: [10, 11, 12, 13, 14].map((id) => ({ id, name: `VLAN-${id}` })), routes: [], spanningTree: [] },
  },
}));
const edges = nodes.slice(1).map((n, i) => ({
  id: `l${i}`, source: `d${Math.floor(i / 24)}`, target: n.id, type: "live",
  data: { sourcePortLabel: "Gi1/0/1", targetPortLabel: "Gi1/0/24", label: "", pathType: "straight", direction: "none", width: 2, color: "#2fbf6b", enabled: true, maintenance: false, healthRule: { type: "manual", manualStatus: "unknown" } },
}));
const project = {
  meta: { id: ID, name: "Kept", customer: "", site: "", ticket: "", engineer: "", description: "", created_at: NOW, updated_at: NOW, archived: false },
  document_version: 1,
  document: { activePageId: "p1", probes: [], pages: [{ id: "p1", name: "Page 1", nodes, edges, canvas: { gridEnabled: true, snapEnabled: true } }] },
};

const browser = await (process.env.BROWSER === "webkit" ? webkit : chromium).launch();
const page = await browser.newPage({ viewport: { width: 1500, height: 950 } });
const INIT = ({ p, slot }) => {
  // The copy is not written under automation, whose page reloads would have
  // it offered in the middle of other checks. Here it is what is checked.
  Object.defineProperty(Navigator.prototype, "webdriver", { get: () => false });
  window.__writes = [];
  window.__refused = 0;
  const set = Storage.prototype.setItem;
  Storage.prototype.setItem = function (k, v) {
    if (k !== slot) return set.call(this, k, v);
    window.__inWrite = { at: Date.now(), size: v.length };
    const from = performance.now();
    try { return set.call(this, k, v); } catch (e) { window.__refused += 1; throw e; } finally { window.__inWrite.store = performance.now() - from; }
  };
  // The time of the whole task the write is made in: the drawing put into
  // words and stored, all of it on the thread the page is drawn on.
  const later = window.setTimeout.bind(window);
  window.setTimeout = (fn, ms, ...a) => typeof fn !== "function" ? later(fn, ms, ...a) : later((...b) => {
    window.__inWrite = null;
    const from = performance.now();
    try { return fn(...b); } finally {
      if (window.__inWrite) window.__writes.push({ ...window.__inWrite, ms: performance.now() - from });
    }
  }, ms, ...a);
  let next = 1;
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__TAURI_INTERNALS__ = {
    transformCallback() { return next++; },
    invoke(cmd) {
      if (cmd === "plugin:event|listen") return Promise.resolve(next++);
      if (cmd === "get_open_project") return Promise.resolve({ project: null });
      if (cmd === "list_projects") return Promise.resolve([p.meta]);
      if (cmd === "load_project") return Promise.resolve(p);
      // Never taken: what is drawn stays unsaved for as long as this runs.
      if (cmd === "save_project") return Promise.reject("The disk is full.");
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1" });
      if (cmd === "session_status") return Promise.resolve({ session_id: null, project_id: null, state: "stopped", probe_count: 0 });
      return Promise.resolve([]);
    },
  };
};
await page.addInitScript(INIT, { p: project, slot: `corelens.recovery.${ID}` });
page.on("pageerror", (e) => { failures++; console.log("PAGE EXCEPTION:", String(e).slice(0, 300)); });

await page.goto(URL, { waitUntil: "networkidle" });
await until(() => page.evaluate(() => document.querySelector(".cv-project-open") !== null), Boolean);
await page.locator(".cv-project-open").first().click();
await until(() => page.evaluate(() => window.__cvStore?.getState().meta?.id ?? null), (id) => id === ID);
await settle(page);

const writes = () => page.evaluate(() => window.__writes);
const sleep = (ms) => page.waitForTimeout(ms);
/** Where the copy has the first device: it holds what is not in the saved
 *  project, so only what was moved. */
const slotX = () => page.evaluate((id) => {
  const raw = localStorage.getItem(`corelens.recovery.${id}`);
  return raw ? JSON.parse(raw).change?.pages[0].nodes?.put.find((n) => n.id === "d0")?.set.position.x ?? null : null;
}, ID);
/** One device moved, as a drag leaves the store. */
const move = (x) => page.evaluate((to) => window.__cvStore.setState((s) => ({
  dirty: true,
  doc: { ...s.doc, pages: s.doc.pages.map((q, i) => (i === 0 ? { ...q, nodes: q.nodes.map((n, j) => (j === 0 ? { ...n, position: { ...n.position, x: to } } : n)) } : q)) },
})), x);

check("nothing is written while nothing is unsaved", (await writes()).length === 0, JSON.stringify(await writes()));
await move(-500);
await sleep(3000);
check("a change is in the copy within three seconds of it", (await slotX()) === -500, `${await slotX()}, refused ${await page.evaluate(() => window.__refused)}`);

await page.evaluate(() => { window.__writes = []; });
for (let i = 1; i <= 80; i++) { await move(-500 - i); await sleep(100); }
const during = await writes();
const gaps = during.slice(1).map((w, i) => w.at - during[i].at);
check("while changes go on it is written every two seconds or so, and no oftener", during.length >= 3 && Math.min(...gaps) >= 1990 && Math.max(...gaps) <= 3500, JSON.stringify(gaps));
await sleep(3500);
check("and holds the last of them", (await slotX()) === -580, String(await slotX()));
const all = await writes();
const ms = all.map((w) => w.ms).sort((a, b) => a - b);
console.log(`     ${DEVICES} devices, ${Math.round((all[0]?.size ?? 0) / 1024)} KB: ${all.length} writes, median ${ms[Math.floor(ms.length / 2)]?.toFixed(1)} ms, worst ${ms.at(-1)?.toFixed(1)} ms (storing ${all.map((w) => w.store.toFixed(1)).join(", ")})`);
check("no write holds the page for long enough to be seen", ms.length > 0 && ms[Math.floor(ms.length / 2)] < 16, JSON.stringify(ms.map((x) => Math.round(x))));

// Every device at once, as an arrangement of the page moves them.
await page.evaluate(() => { window.__writes = []; });
await page.evaluate(() => window.__cvStore.setState((s) => ({ dirty: true, doc: { ...s.doc, pages: s.doc.pages.map((q, i) => (i === 0 ? { ...q, nodes: q.nodes.map((n) => ({ ...n, position: { x: n.position.x + 5, y: n.position.y } })) } : q)) } })));
await sleep(5000);
const every = (await writes())[0];
console.log(`     every device moved: ${Math.round((every?.size ?? 0) / 1024)} KB in ${every?.ms.toFixed(1)} ms`);
check("nor does one after every device was moved, whose tables it leaves out", every !== undefined && every.size < 400_000 && every.ms < 50, JSON.stringify(every));

// The page ends with none of it saved, as the system ends it, and the
// project is opened again: what was drawn is offered, and is what it was.
const drawn = await page.evaluate(() => window.__cvStore.getState().doc.pages[0].nodes.map((n) => [n.id, n.position.x, n.position.y, n.data.inventory?.ports.length ?? 0]));
const context = page.context();
const again = await context.newPage();
again.on("pageerror", (e) => { failures++; console.log("PAGE EXCEPTION:", String(e).slice(0, 300)); });
await again.addInitScript(INIT, { p: project, slot: `corelens.recovery.${ID}` });
await again.goto(URL, { waitUntil: "networkidle" });
await until(() => again.evaluate(() => document.querySelector(".cv-project-open") !== null), Boolean);
await again.locator(".cv-project-open").first().click();
const offer = await until(() => again.evaluate(() => window.__cvStore?.getState().recovery ?? null), Boolean);
check("opened again, the unsaved work is offered", !!offer);
await again.evaluate(() => window.__cvStore.getState().restoreRecovery());
const back = await again.evaluate(() => window.__cvStore.getState().doc.pages[0].nodes.map((n) => [n.id, n.position.x, n.position.y, n.data.inventory?.ports.length ?? 0]));
check("and is what was drawn, every device where it was with its tables", JSON.stringify(back) === JSON.stringify(drawn), `${back.length} devices`);
await again.close();

await page.evaluate((id) => { window.__writes = []; localStorage.removeItem(`corelens.recovery.${id}`); window.__cvStore.setState({ viewOnly: true }); }, ID);
await move(-900);
await sleep(3000);
check("a project that is view only is not written at all", (await writes()).length === 0 && (await slotX()) === null, JSON.stringify(await writes()));

await browser.close();
console.log(failures === 0 ? "\nall ok" : `\n${failures} failure(s)`);
process.exit(failures === 0 ? 0 : 1);
