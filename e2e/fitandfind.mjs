// Fit page to content draws the page closely round what is on it and shows
// it; Find a device can always be closed.
//
//     npm run dev            # in another terminal
//     node e2e/fitandfind.mjs
import { chromium, settle } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const dev = (id, x, y, layers) => ({ id, type: "device", position: { x, y }, width: 76, height: 76,
  data: { label: id, deviceType: "access-switch", tags: [], addresses: [], locked: false, maintenance: false, showDetails: false, ...(layers ? { layers } : {}) } });
const look = { gridEnabled: true, snapEnabled: false, minimap: false, nodeStyle: "glyph" };
const pages = [
  // A few devices in one corner of the standard sheet.
  { id: "small", name: "Small", canvas: look, nodes: [dev("SW-A", 200, 200), dev("SW-B", 420, 200), dev("SW-C", 310, 360)], edges: [] },
  // A sheet that once held far more than is on it, set to a paper size.
  { id: "paper", name: "Paper", canvas: { ...look, pageSize: { id: "a4", orientation: "landscape" }, growPage: false, sheetRect: { x: 0, y: 0, w: 4000, h: 3000 } }, nodes: [dev("SW-D", 200, 200), dev("SW-E", 420, 200)], edges: [] },
  // One device far off on a view that is hidden.
  { id: "views", name: "Views", canvas: { ...look, layers: [{ id: "away", name: "Away", visible: false }] },
    nodes: [dev("SW-F", 200, 200), dev("SW-G", 420, 200), dev("SW-H", 6000, 4000, ["away"])], edges: [] },
];
const project = { meta: { id: "fit", name: "Fit", customer: "", site: "", createdAt: NOW, updatedAt: NOW }, document: { activePageId: "small", probes: [], pages } };

const browser = await chromium.launch();
const page = await (await browser.newContext({ viewport: { width: 1500, height: 900 } })).newPage();
await page.addInitScript(({ p }) => {
  let next = 1;
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__TAURI_INTERNALS__ = {
    transformCallback() { return next++; },
    invoke(cmd) {
      if (cmd === "plugin:event|listen") return Promise.resolve(next++);
      const meta = { id: p.meta.id, name: p.meta.name, customer: "", site: "", ticket: "", engineer: "", description: "", created_at: p.meta.createdAt, updated_at: p.meta.updatedAt, archived: false };
      if (cmd === "list_projects") return Promise.resolve([meta]);
      if (cmd === "load_project") return Promise.resolve({ meta, document_version: 1, document: p.document });
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1" });
      if (cmd === "list_workspaces") return Promise.resolve({ workspaces: [], placement: {} });
      if (cmd === "get_workspace_settings") return Promise.resolve({});
      if (cmd === "ai_settings") return Promise.resolve(null);
      if (cmd === "licence_status") return Promise.resolve({ readOnly: false, daysLeft: 14, trialEnds: "2026-12-31", state: "trial", customer: null, licenceId: null, expiry: null, seats: null, features: [], problem: null, problemKind: null, problemExpiry: null, requestCode: "EXAMPLE-REQUEST", machineProblem: null, clockBack: false });
      if (cmd === "vault_status") return Promise.resolve({ exists: true, unlocked: true, credentials: 0, minimumPassphrase: 12 });
      if (cmd === "save_project") return Promise.resolve(null);
      return Promise.resolve([]);
    },
  };
}, { p: project });
page.on("pageerror", (e) => { failures++; console.log("PAGE EXCEPTION:", String(e).slice(0, 300)); });
await page.goto(URL, { waitUntil: "networkidle" });
await settle(page);
await page.locator(".cv-project-open").first().click();
await settle(page);

const sheet = () => page.evaluate(() => {
  const el = document.querySelector(".cv-page");
  const s = el.getBoundingClientRect(); const c = document.querySelector(".react-flow").getBoundingClientRect();
  return { w: parseFloat(el.style.width), h: parseFloat(el.style.height), x: parseFloat(el.style.left), y: parseFloat(el.style.top),
    seen: s.left >= c.left - 1 && s.top >= c.top - 1 && s.right <= c.right + 1 && s.bottom <= c.bottom + 1,
    fills: Math.max(s.width / c.width, s.height / c.height) };
});
const fromGridMenu = async () => {
  await page.locator('[data-region="grid-menu"]').click();
  await page.getByRole("menuitem", { name: "Fit page to content" }).click();
  await settle(page); await page.waitForTimeout(700);
};
const fromCanvas = async () => {
  const c = await page.locator(".react-flow__pane").boundingBox();
  await page.mouse.click(c.x + c.width - 60, c.y + 60, { button: "right" });
  await page.locator(".cv-menu button", { hasText: "Fit page to content" }).click();
  await settle(page); await page.waitForTimeout(700);
};
const open = async (name) => { await page.locator(".cv-page-tab", { hasText: name }).click(); await settle(page); };
const said = (r) => JSON.stringify(r);

// ------------------------------------------------ fit page to content
const was = await sheet();
await fromGridMenu();
let r = await sheet();
check("a small drawing gets a page its own size, not the standard sheet", r.w < was.w / 2 && r.h < was.h, `${said(was)} -> ${said(r)}`);
check("with a margin all round it", r.x <= 200 - 100 && r.y <= 200 - 100 && r.x + r.w >= 496 + 100 && r.y + r.h >= 436 + 100, said(r));
check("and the page is shown whole, filling the view", r.seen && r.fills > 0.6, said(r));

await open("Paper");
await fromCanvas();
r = await sheet();
check("from the diagram's own menu: a sheet of a set size is fitted too", r.w < 1000 && r.h < 800, said(r));
check("and shown whole", r.seen && r.fills > 0.6, said(r));
check("and it is no longer called A4", !/A4/.test(await page.locator(".cv-canvas-tools").innerText()) && (await page.locator('.cv-canvas-tools [title*="A4 "]').count()) === 0);

await open("Views");
await fromGridMenu();
r = await sheet();
check("a device on a hidden view does not hold the page open", r.w < 1000 && r.h < 800, said(r));
check("nor the view", r.seen && r.fills > 0.6, said(r));

// ------------------------------------------------------ find a device
const box = page.locator(".cv-find");
const isOpen = async () => (await box.count()) === 1;
const pane = await page.locator(".react-flow__pane").boundingBox();
const find = async () => { await page.mouse.click(pane.x + 30, pane.y + pane.height - 60); await page.keyboard.press("Control+f"); await settle(page); };

await find();
check("Find a device opens", await isOpen());
await page.mouse.click(pane.x + 30, pane.y + pane.height - 60);
await settle(page);
check("a click on the diagram closes it", !(await isOpen()));

await find();
if (await isOpen()) {
  await page.evaluate(() => document.activeElement?.blur());
  await page.keyboard.press("Escape");
  await settle(page);
}
check("Esc closes it when the cursor is no longer in it", !(await isOpen()));

await find();
const close = box.getByRole("button", { name: "Close" });
check("it has a close button", (await close.count()) === 1);
if (await close.count()) { await close.click(); await settle(page); check("which closes it", !(await isOpen())); }

await find();
await page.locator(".cv-find-input").fill("SW-");
await settle(page);
check("a click inside it does not close it", await page.locator(".cv-find-input").click().then(isOpen));
await page.locator(".cv-find-results button").first().click();
await settle(page);
check("choosing a device closes it", !(await isOpen()));

if (process.env.SHOT) { await page.keyboard.press("Control+f"); await settle(page); await page.screenshot({ path: process.env.SHOT }); }
await browser.close();
console.log(failures === 0 ? "\nall passed" : `\n${failures} failed`);
process.exit(failures === 0 ? 0 : 1);
