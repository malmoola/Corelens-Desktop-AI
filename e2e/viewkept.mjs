// The diagram's view when the canvas changes size and when another page
// comes in front. A view nobody has moved since it was fitted is fitted
// again as a panel opens beside it or closes; one somebody has moved keeps
// the middle of what it shows. Each page keeps its own view while the
// project is open, a page not seen yet opens fitted, and one whose devices
// are all out of sight is fitted when it is turned to. On a page of a
// thousand devices no frame is painted at the wrong view on the way.
// Invented names and documentation addresses only.
//
//     npm run dev            # in another terminal
//     node e2e/viewkept.mjs
import { chromium, settle as idle } from "./harness.mjs";
import { project as large } from "./bench-project.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const canvas = { gridEnabled: true, snapEnabled: true, minimap: false, nodeStyle: "glyph", sheet: false };
const device = (id, x, y) => ({
  id, type: "device", position: { x, y }, width: 76, height: 76,
  data: { label: id.toUpperCase(), deviceType: "access-switch", tags: [], addresses: [{ id: `${id}-a`, label: "mgmt", address: "192.0.2.10" }], locked: false, maintenance: false, showDetails: true },
});
const nine = (p) => Array.from({ length: 9 }, (_, i) => device(`${p}${i + 1}`, (i % 3) * 420, Math.floor(i / 3) * 240));
const thousand = large(1000).document;
const project = {
  meta: { id: "kept", name: "Kept", customer: "", site: "", createdAt: NOW, updatedAt: NOW },
  document: {
    activePageId: "p1", probes: [], pages: [
      { id: "p1", name: "Core", canvas, nodes: nine("a"), edges: [] },
      { id: "p2", name: "Branch", canvas, nodes: nine("b").map((n) => ({ ...n, position: { x: n.position.x + 9000, y: n.position.y + 9000 } })), edges: [] },
      { id: "p3", name: "Empty", canvas, nodes: [], edges: [] },
      { id: "p4", name: "Campus", canvas: { ...thousand.canvas, minimap: false }, nodes: thousand.nodes, edges: thousand.edges },
    ],
  },
};

const browser = await chromium.launch();
const context = await browser.newContext({ viewport: { width: 1500, height: 900 } });
const page = await context.newPage();
await page.addInitScript(({ p }) => {
  const callbacks = {};
  let next = 1;
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__TAURI_INTERNALS__ = {
    transformCallback(cb) { const id = next++; callbacks[id] = cb; return id; },
    invoke(cmd, args = {}) {
      if (cmd === "window_full_screen") return Promise.resolve(window.__full === true);
      if (cmd === "plugin:window|set_fullscreen") { window.__full = args.value; return Promise.resolve(null); }
      if (cmd === "plugin:event|listen") return Promise.resolve(next++);
      const meta = { id: p.meta.id, name: p.meta.name, customer: "", site: "", ticket: "", engineer: "", description: "", created_at: p.meta.createdAt, updated_at: p.meta.updatedAt, archived: false };
      if (cmd === "list_projects") return Promise.resolve([meta]);
      if (cmd === "load_project") return Promise.resolve({ meta, document_version: 1, document: p.document });
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1" });
      if (cmd === "vault_status") return Promise.resolve({ exists: true, unlocked: true, credentials: 0, minimumPassphrase: 12 });
      if (cmd === "save_project") return Promise.resolve(null);
      return Promise.resolve([]);
    },
  };
}, { p: project });
page.on("pageerror", (e) => { failures++; console.log("PAGE EXCEPTION:", String(e).slice(0, 300)); });
await page.goto(URL, { waitUntil: "networkidle" });
await idle(page);
await page.locator(".cv-project-open").first().click();
await idle(page);

/** The view, the canvas's size, and how much of it the page's devices take,
 *  from the document and the view alone, so it reads the same far out. */
const look = () => page.evaluate(() => {
  const m = new DOMMatrix(getComputedStyle(document.querySelector(".react-flow__viewport")).transform);
  const pane = document.querySelector(".react-flow").getBoundingClientRect();
  const { doc } = window.__cvStore.getState();
  const nodes = doc.pages.find((p) => p.id === doc.activePageId).nodes;
  const xs = nodes.flatMap((n) => [n.position.x, n.position.x + 76]).map((x) => x * m.a + m.e);
  const ys = nodes.flatMap((n) => [n.position.y, n.position.y + 76]).map((y) => y * m.a + m.f);
  const box = nodes.length ? { l: Math.min(...xs), r: Math.max(...xs), t: Math.min(...ys), b: Math.max(...ys) } : null;
  return {
    zoom: m.a, w: pane.width, h: pane.height,
    middle: { x: (pane.width / 2 - m.e) / m.a, y: (pane.height / 2 - m.f) / m.a },
    whole: box !== null && box.l >= 0 && box.t >= 0 && box.r <= pane.width && box.b <= pane.height,
    fill: box ? Math.max((box.r - box.l) / pane.width, (box.b - box.t) / pane.height) : 0,
  };
});
const fitted = (v) => v.whole && v.fill > 0.6;
const say = (v) => JSON.stringify(v, (_, x) => (typeof x === "number" ? Math.round(x * 100) / 100 : x));
const same = (a, b) => Math.abs(a.zoom / b.zoom - 1) < 0.01 && Math.hypot(a.middle.x - b.middle.x, a.middle.y - b.middle.y) * a.zoom < 2;
const rail = async (name) => { await page.locator(".cv-nav button", { hasText: name }).first().click(); await idle(page); };
const turnTo = async (name) => { await page.locator('.cv-page-tab, [role="tab"]').filter({ hasText: name }).first().click(); await idle(page); };
const wheel = async (dy, times) => {
  const box = await page.locator(".react-flow").boundingBox();
  await page.mouse.move(box.x + box.width * 0.52, box.y + box.height * 0.5);
  await page.keyboard.down("Control");
  for (let i = 0; i < times; i++) await page.mouse.wheel(0, dy);
  await page.keyboard.up("Control");
  await idle(page);
};

// --- a panel opens beside the drawing and closes ------------------------------
const opened = await look();
check("the project opens with its page fitted", fitted(opened), say(opened));
await rail("Discover");
let v = await look();
check("Discover opens on the right and narrows the canvas", v.w < opened.w - 200, `${opened.w} to ${v.w}`);
check("a view nobody moved is fitted again beside it", fitted(v), say(v));
await rail("Diagram");
v = await look();
check("…and again when the canvas is wide", v.w > opened.w - 2 && fitted(v) && v.zoom >= opened.zoom, `${say(opened)} then ${say(v)}`);

await page.locator('[data-region="fit-view"]').first().click();
await idle(page);
const byFit = await look();
await page.setViewportSize({ width: 1200, height: 700 });
await idle(page);
v = await look();
check("a view the Fit button gave follows the window's size", fitted(v) && v.w < byFit.w, `${say(byFit)} then ${say(v)}`);
await page.setViewportSize({ width: 1500, height: 900 });
await idle(page);

// --- a view somebody has moved ------------------------------------------------
await wheel(-120, 6);
const moved = await look();
check("the wheel zooms in past the page", moved.zoom > opened.zoom * 1.2 && !moved.whole, say(moved));
await rail("Discover");
v = await look();
check("a view somebody moved keeps its zoom and its middle beside a panel", v.w < moved.w - 200 && same(v, moved), `${say(moved)} then ${say(v)}`);
await rail("Diagram");
v = await look();
check("…and when the panel closes", same(v, moved), `${say(moved)} then ${say(v)}`);

// --- each page has its own ----------------------------------------------------
await turnTo("Branch");
v = await look();
check("a page not seen yet opens fitted, whatever the last one was at", fitted(v), say(v));
await turnTo("Core");
v = await look();
check("the page left comes back as it was left", same(v, moved), `${say(moved)} then ${say(v)}`);
await turnTo("Empty");
v = await look();
check("a page with nothing on it opens at life size", Math.abs(v.zoom - 1) < 0.001, say(v));
await turnTo("Branch");
await rail("Discover");
await turnTo("Core");
v = await look();
check("a page turned to beside a panel keeps the middle it was left at", same(v, moved), `${say(moved)} then ${say(v)}`);
await rail("Diagram");
await turnTo("Branch");
v = await look();
check("a page left fitted beside another size of canvas is fitted for this one", fitted(v), say(v));

// Everything pushed out of sight, the page left and turned to again.
await page.keyboard.down("Shift");
const b = await page.locator(".react-flow").boundingBox();
for (let i = 0; i < 3; i++) {
  await page.mouse.move(b.x + 40, b.y + 60);
  await page.mouse.down();
  await page.mouse.move(b.x + b.width - 40, b.y + 60, { steps: 4 });
  await page.mouse.up();
}
await page.keyboard.up("Shift");
await idle(page);
v = await look();
await turnTo("Core");
await turnTo("Branch");
const back = await look();
check("a page left with all it holds out of sight is fitted when it is turned to", !v.whole && fitted(back), `${say(v)} then ${say(back)}`);

// --- presenting ---------------------------------------------------------------
await turnTo("Core");
await page.keyboard.press("F5");
await idle(page);
v = await look();
check("presenting fits the page to the screen", v.whole, say(v));
await page.keyboard.press("Escape");
await idle(page);
v = await look();
check("the view from before comes back when it ends", same(v, moved), `${say(moved)} then ${say(v)}`);

// --- a thousand devices: no frame at the wrong view -----------------------------
const frames = (go) => page.evaluate(async (act) => {
  const seen = [];
  let on = true;
  const step = () => {
    const pane = document.querySelector(".react-flow").getBoundingClientRect();
    const m = new DOMMatrix(getComputedStyle(document.querySelector(".react-flow__viewport")).transform);
    const { doc } = window.__cvStore.getState();
    const nodes = doc.pages.find((p) => p.id === doc.activePageId).nodes;
    if (pane.width > 0) {
      const r = Math.max(...nodes.map((n) => n.position.x + 76)) * m.a + m.e;
      const l = Math.min(...nodes.map((n) => n.position.x)) * m.a + m.e;
      seen.push({ page: doc.activePageId, w: Math.round(pane.width), l: Math.round(l), r: Math.round(r), elements: document.querySelectorAll(".react-flow__node").length });
    }
    if (on) requestAnimationFrame(step);
  };
  requestAnimationFrame(step);
  document.querySelector(act).click();
  await new Promise((done) => setTimeout(done, 1500));
  on = false;
  return seen;
}, go);
const tabOf = await page.evaluate(() => {
  const el = [...document.querySelectorAll('[role="tab"]')].find((x) => /Campus/.test(x.textContent ?? ""));
  el?.setAttribute("data-e2e", "campus");
  return el !== undefined;
});
check("the large page has a tab", tabOf);
let seen = (await frames('[data-e2e="campus"]')).filter((f) => f.page === "p4");
const bad = (f) => f.l < -1 || f.r > f.w + 1;
check("a page of a thousand devices is never painted at the last page's view", seen.length > 0 && !seen.some(bad), JSON.stringify(seen.slice(0, 4)));
check("…and is not first drawn as elements", !seen.some((f) => f.elements > 0), JSON.stringify(seen.slice(0, 4)));
await idle(page);
v = await look();
check("it opens fitted", fitted(v), say(v));
await page.evaluate(() => {
  const of = (name) => [...document.querySelectorAll(".cv-nav button")].find((x) => (x.textContent ?? "").includes(name));
  of("Discover").setAttribute("data-e2e", "discover");
  of("Diagram").setAttribute("data-e2e", "diagram");
});
for (const go of ["discover", "diagram"]) {
  seen = await frames(`[data-e2e="${go}"]`);
  check(`no frame leaves part of it under the edge as the canvas changes size (${go})`, seen.length > 0 && !seen.slice(1).some(bad), JSON.stringify(seen.slice(0, 5)));
  await idle(page);
  v = await look();
  check(`…and it is fitted (${go})`, fitted(v), say(v));
}

await browser.close();
if (failures) { console.log(`\n${failures} failed`); process.exit(1); }
console.log("\nall passed");
