// React Flow's credit on the canvas: shown in the top-left corner, clear of
// the canvas strip, the rulers, the legend, the overview and the page tabs;
// readable on either ground; its link opened outside, never in this window;
// and kept off paper.
//
//     npm run dev            # in another terminal
//     node e2e/attribution.mjs [screenshot.png]
import { chromium, settle as idle } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const SHOT = process.argv[2] ?? null;
const NOW = Date.now();

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const canvas = { gridEnabled: true, minimap: true, nodeStyle: "glyph" };
const node = (id, x, y, kind) => ({ id, type: "device", position: { x, y }, data: { label: id.toUpperCase(), kind, address: "192.0.2.1" } });
const project = {
  meta: { id: "credit", name: "Credit", customer: "", site: "", createdAt: NOW, updatedAt: NOW },
  document: {
    activePageId: "p1",
    probes: [],
    pages: [{ id: "p1", name: "Core", canvas, nodes: [node("sw1", 0, 0, "switch"), node("r1", 300, 0, "router")], edges: [] }],
  },
};

const browser = await chromium.launch();
const context = await browser.newContext({ viewport: { width: 1500, height: 900 } });
// Nothing leaves the machine from a harness: React Flow's site is never fetched.
await context.route(/reactflow\.dev/, (r) => r.abort());
const page = await context.newPage();
// Any page after this one is a window the credit opened.
const popups = [];
context.on("page", (p) => popups.push(p));
await page.addInitScript(({ p }) => {
  const callbacks = {};
  let next = 1;
  window.__opened = [];
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__TAURI_INTERNALS__ = {
    transformCallback(cb) { const id = next++; callbacks[id] = cb; return id; },
    invoke(cmd, args = {}) {
      // The window's own full screen, which a presentation is shown on.
      if (cmd === "window_full_screen") return Promise.resolve(window.__full === true);
      if (cmd === "plugin:window|set_fullscreen") { window.__full = args.value; return Promise.resolve(null); }
      if (cmd === "plugin:event|listen") return Promise.resolve(next++);
      if (cmd === "open_external_url") { window.__opened.push(args.url); return Promise.resolve(null); }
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
page.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));
await page.goto(URL, { waitUntil: "networkidle" });
await idle(page);
await page.locator(".cv-project-open").first().click();
await page.waitForSelector(".react-flow__node");
await idle(page);

const st = (fn, arg) => page.evaluate(fn, arg);
const settle = () => idle(page);
/** Boxes of what matters, null where the element is absent or not displayed. */
const boxes = () => st(() => {
  const box = (sel) => {
    const el = document.querySelector(sel);
    if (!el || getComputedStyle(el).display === "none") return null;
    const r = el.getBoundingClientRect();
    return r.width && r.height ? { x: r.left, y: r.top, w: r.width, h: r.height } : null;
  };
  return {
    credit: box(".react-flow__attribution"),
    canvas: box(".cv-canvas"),
    tools: box(".cv-canvas-tools"),
    brand: box(".cv-brand"),
    rulerTop: box(".cv-ruler.is-top"),
    rulerLeft: box(".cv-ruler.is-left"),
    corner: box(".cv-ruler-corner"),
    legend: box(".cv-legend"),
    crumbs: box(".cv-canvas-crumbs"),
    minimap: box(".cv-minimap"),
    tabs: box(".cv-page-tabs"),
  };
});
const overlap = (a, b) => Boolean(a && b) && a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h;
const clearOfAll = (b, names) => names.filter((n) => overlap(b.credit, b[n]));
/** The element actually painted at the credit's centre is the credit. */
const onTop = () => st(() => {
  const el = document.querySelector(".react-flow__attribution");
  if (!el) return false;
  const r = el.getBoundingClientRect();
  return Boolean(document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2)?.closest(".react-flow__attribution"));
});

// --- where it sits --------------------------------------------------------------
let b = await boxes();
check("the credit is shown", Boolean(b.credit), JSON.stringify(b.credit));
check("it reads React Flow and links to its site", await st(() => {
  const a = document.querySelector(".react-flow__attribution a");
  return a?.textContent === "React Flow" && a.getAttribute("href")?.startsWith("https://reactflow.dev");
}));
check("it sits in the canvas's top-left corner",
  b.credit && b.canvas && b.credit.x - b.canvas.x <= 24 && b.credit.y - b.canvas.y <= 24 && b.credit.x >= b.canvas.x && b.credit.y >= b.canvas.y,
  JSON.stringify({ credit: b.credit, canvas: b.canvas }));
check("it is on the logo's side of the window", b.credit && b.brand && b.credit.x < b.canvas.x + b.canvas.w / 2, JSON.stringify(b.brand));
check("it is small", b.credit && b.credit.h <= 24 && b.credit.w <= 120, JSON.stringify(b.credit));
check("it is below the canvas strip, not over it", b.credit && b.tools && b.credit.y >= b.tools.y + b.tools.h && !overlap(b.credit, b.tools), JSON.stringify(b.tools));
check("nothing else in the canvas covers it, and it covers nothing", (await onTop()) && clearOfAll(b, ["minimap", "tabs", "legend", "crumbs"]).length === 0, JSON.stringify(clearOfAll(b, ["minimap", "tabs", "legend", "crumbs"])));
if (SHOT) await page.screenshot({ path: SHOT });

// --- with the rulers and the legend -----------------------------------------------
await st(() => window.__cvStore.getState().setCanvas({ rulers: true, colourBy: "role" }));
await settle();
b = await boxes();
check("the rulers and the legend are up", Boolean(b.rulerTop && b.rulerLeft && b.legend), JSON.stringify({ r: b.rulerTop, l: b.legend }));
check("with the rulers it moves inside them", clearOfAll(b, ["rulerTop", "rulerLeft", "corner"]).length === 0, JSON.stringify({ credit: b.credit, corner: b.corner }));
check("the legend starts below it", b.credit && b.legend && !overlap(b.credit, b.legend) && b.legend.y >= b.credit.y + b.credit.h, JSON.stringify({ credit: b.credit, legend: b.legend }));
check("and it is still painted on top where it is", await onTop());
await st(() => window.__cvStore.getState().setCanvas({ rulers: false, colourBy: "health" }));
await settle();

// --- on the white ground ------------------------------------------------------------
const colours = () => st(() => {
  const el = document.querySelector(".react-flow__attribution");
  const a = el.querySelector("a");
  const lum = (c) => {
    const m = c.match(/[\d.]+/g)?.map(Number) ?? [0, 0, 0];
    const f = (v) => { v /= 255; return v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4; };
    return 0.2126 * f(m[0]) + 0.7152 * f(m[1]) + 0.0722 * f(m[2]);
  };
  const bg = getComputedStyle(el).backgroundColor;
  const fg = getComputedStyle(a).color;
  const [hi, lo] = [lum(fg), lum(bg)].sort((x, y) => y - x);
  return { bg, fg, ratio: (hi + 0.05) / (lo + 0.05), alpha: Number(bg.match(/[\d.]+/g)?.[3] ?? 1) };
});
const dark = await colours();
check("on the dark desk its text is readable on its own ground", dark.ratio >= 4.5 && dark.alpha >= 0.85, JSON.stringify(dark));
await st(() => window.__cvStore.getState().setSettings({ ground: "light" }));
await settle();
const light = await colours();
check("on the white page it keeps the chrome's colours and stays readable", light.bg === dark.bg && light.fg === dark.fg && light.ratio >= 4.5, JSON.stringify(light));
check("and it is still shown", Boolean((await boxes()).credit) && (await onTop()));
await st(() => window.__cvStore.getState().setSettings({ ground: "dark" }));
await settle();

// --- its link -----------------------------------------------------------------------
const before = page.url();
await page.locator(".react-flow__attribution a").click();
await settle();
check("a click does not move this window", page.url() === before, page.url());
check("a click opens React Flow's site outside", JSON.stringify(await st(() => window.__opened)) === JSON.stringify(["https://reactflow.dev"]), JSON.stringify(await st(() => window.__opened)));
await page.locator(".react-flow__attribution a").click({ button: "middle" });
await settle();
check("a middle click opens it outside too, and not here", page.url() === before && (await st(() => window.__opened.length)) === 2, JSON.stringify(await st(() => window.__opened)));
await page.locator(".react-flow__attribution a").click({ button: "right" });
await page.keyboard.press("Escape");
await settle();
check("a right click opens nothing", (await st(() => window.__opened.length)) === 2);
check("no window of the app's own was opened for it", popups.length === 0, String(popups.length));
await page.locator(".react-flow__attribution a").focus();
await page.keyboard.press("Enter");
await settle();
check("Enter on it opens it outside as well", page.url() === before && (await st(() => window.__opened.length)) === 3);
check("the diagram is still here", (await page.locator(".react-flow__node").count()) === 2);

// --- presenting -----------------------------------------------------------------------
await st(() => window.__cvStore.getState().setPresenting(true));
// The window is asked for full screen, which answers in its own time;
// leaving presentation before it has been entered leaves the window full screen.
await page.waitForFunction(() => window.__full === true);
await settle();
b = await boxes();
check("presenting keeps it, in the corner, alone", Boolean(b.credit) && !b.tools && b.credit.x - b.canvas.x <= 24 && b.credit.y - b.canvas.y <= 24 && (await onTop()), JSON.stringify(b));
// Nothing is edited while presenting, and following a link edits nothing.
await page.locator(".react-flow__attribution a").click();
await settle();
check("while presenting, a click on it still opens React Flow's site outside", page.url() === before && (await st(() => window.__opened.length)) === 4 && (await st(() => window.__opened.at(-1))) === "https://reactflow.dev", JSON.stringify(await st(() => window.__opened)));
check("…and the presentation goes on", await st(() => window.__cvStore.getState().presenting));
await st(() => window.__cvStore.getState().setPresenting(false));
await settle();

// --- paper ----------------------------------------------------------------------------
await page.emulateMedia({ media: "print" });
check("a printed page does not carry it", (await boxes()).credit === null);
await page.emulateMedia({ media: "screen" });
check("and the screen has it back", Boolean((await boxes()).credit));

await browser.close();
console.log(failures ? `${failures} failed` : "all passed");
process.exit(failures ? 1 : 0);
