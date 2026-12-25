// The floating Ask AI button never lies over a control. Its place is the
// window's bottom right corner, and whatever reaches that corner keeps the
// button's room: the strip along the dock's bottom, the folded dock, the
// strip under a full screen. Walked here: every rail screen, every dock tab
// with the dock below and down the right, the dock folded, a device
// selected, a job running in the strip, at three window sizes and every
// interface size. For each button, link and field in sight, the point at
// its middle is asked for, and it must be that control.
// Stubbed backend. Invented names only.
//
//     npm run dev            # in another terminal
//     node e2e/askaibutton.mjs
import { chromium, settle } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const device = (id, label, x, y, address) => ({
  id, type: "device", position: { x, y }, width: 76, height: 76,
  data: { label, deviceType: "access-switch", vendor: "Contoso", model: "CS-9000", osVersion: "4.1", serial: `FAKE000000${id.slice(1)}`, tags: [],
    addresses: [{ id: `${id}-a`, label: "Discovered", address, isPrimary: true }], locked: false, maintenance: false, showDetails: true },
});
const project = {
  meta: { id: "corner", name: "Corner", customer: "Example Customer", site: "Example site", ticket: "CHG-0001", engineer: "", description: "", createdAt: NOW, updatedAt: NOW, archived: false },
  documentVersion: 1,
  document: {
    nodes: [device("n1", "CORE-SW1", 0, 0, "192.0.2.10"), device("n2", "ACCESS-SW7", 0, 300, "192.0.2.11"), device("n3", "ACCESS-SW8", 300, 300, "192.0.2.12")],
    edges: [{ id: "e1", source: "n1", target: "n2", type: "live", data: { sourcePortLabel: "Gi1/0/48", targetPortLabel: "Gi1/0/1", enabled: true } }],
    probes: [],
    canvas: {},
  },
};

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1600, height: 1000 } });
await page.addInitScript(({ p }) => {
  localStorage.setItem("corelens.projects.v1", JSON.stringify({ [p.meta.id]: p }));
  let next = 1;
  window.__listeners = {};
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__TAURI_INTERNALS__ = {
    transformCallback(cb) { const id = next++; window[`_${id}`] = cb; return id; },
    invoke(cmd, args = {}) {
      if (cmd === "plugin:event|listen") { const eid = next++; (window.__listeners[args.event] ??= []).push({ eid, handler: args.handler }); return Promise.resolve(eid); }
      if (cmd === "plugin:event|unlisten") return Promise.resolve();
      const meta = { id: p.meta.id, name: p.meta.name, customer: p.meta.customer, site: p.meta.site, ticket: p.meta.ticket, engineer: "", description: "", created_at: p.meta.createdAt, updated_at: p.meta.updatedAt, archived: false };
      if (cmd === "list_projects") return Promise.resolve([meta]);
      if (cmd === "load_project") return Promise.resolve({ meta, document_version: p.documentVersion, document: p.document });
      if (cmd === "save_project") return Promise.resolve(null);
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1" });
      if (cmd === "vault_status") return Promise.resolve({ exists: true, unlocked: true, credentials: 0, minimumPassphrase: 12 });
      return Promise.resolve([]);
    },
  };
  window.__emit = (event, payload) => {
    for (const { handler } of window.__listeners[event] ?? []) if (window[`_${handler}`]) window[`_${handler}`]({ event, id: handler, payload });
  };
}, { p: project });
const pageErrors = [];
page.on("pageerror", (e) => { pageErrors.push(String(e).slice(0, 300)); console.log("PAGE EXCEPTION:", String(e).slice(0, 300)); });
await page.goto(URL, { waitUntil: "networkidle" });
await settle(page);
await page.locator(".cv-project-open").first().click();
await settle(page);

const st = (fn, arg) => page.evaluate(fn, arg);

/**
 * Every control in sight, and what is on top at its middle. In sight: drawn,
 * its middle inside the window and inside every box that clips it (what is
 * scrolled out of a list is not in sight). What is drawn on the canvas is
 * the diagram and not the window's furniture, and is left out.
 */
const survey = () => page.evaluate(() => {
  const ask = document.querySelector(".cv-ask-ai");
  const name = (el) => `${el.tagName.toLowerCase()}${el.className && typeof el.className === "string" ? `.${el.className.trim().split(/\s+/).slice(0, 2).join(".")}` : ""} "${(el.getAttribute("aria-label") ?? el.getAttribute("title") ?? el.textContent ?? "").trim().replace(/\s+/g, " ").slice(0, 28)}"`;
  const out = { button: null, seen: 0, underAsk: [], underOther: [] };
  if (ask) {
    const r = ask.getBoundingClientRect();
    out.button = { x: Math.round(r.left), y: Math.round(r.top), w: Math.round(r.width), h: Math.round(r.height), inside: r.left >= 0 && r.top >= 0 && r.right <= innerWidth && r.bottom <= innerHeight };
  }
  for (const el of document.querySelectorAll('button, a[href], summary, select, input, textarea, [role="button"], [role="tab"]')) {
    if (ask && (el === ask || ask.contains(el))) continue;
    if (el.closest(".react-flow")) continue;
    const r = el.getBoundingClientRect();
    if (r.width < 1 || r.height < 1) continue;
    // What a closed menu holds has a box and is not drawn.
    if (!el.checkVisibility({ visibilityProperty: true, contentVisibilityAuto: true })) continue;
    const cs = getComputedStyle(el);
    if (cs.pointerEvents === "none") continue;
    const x = r.left + r.width / 2;
    const y = r.top + r.height / 2;
    if (x < 0 || y < 0 || x >= innerWidth || y >= innerHeight) continue;
    let clipped = false;
    // Cut by the edge of a box it scrolls in: part of it is out of sight.
    let cut = false;
    for (let p = el.parentElement; p && !clipped; p = p.parentElement) {
      const ps = getComputedStyle(p);
      if (ps.overflowX === "visible" && ps.overflowY === "visible") continue;
      const b = p.getBoundingClientRect();
      // Boxes end inside a pixel, which is painted with one of the two that
      // share it: a middle in the edge's own pixel is past the edge.
      clipped = x < b.left + 1 || x > b.right - 1 || y < b.top + 1 || y > b.bottom - 1;
      cut ||= r.left < b.left - 0.5 || r.right > b.right + 0.5 || r.top < b.top - 0.5 || r.bottom > b.bottom + 0.5;
    }
    if (clipped) continue;
    out.seen += 1;
    const top = document.elementFromPoint(x, y);
    if (top && (top === el || el.contains(top))) continue;
    // A tick box or a file field drawn by its label is reached through it.
    if (top && [...(el.labels ?? [])].some((l) => l === top || l.contains(top))) continue;
    if (top && ask && (top === ask || ask.contains(top))) out.underAsk.push(name(el));
    else {
      // What lies over it. A bar that stays in place while a list scrolls
      // under it covers what was scrolled there, and that is not in sight.
      let sticky = false;
      for (let p = top; p && !sticky; p = p.parentElement) sticky = getComputedStyle(p).position === "sticky";
      // The grip a panel is resized by lies along the panel's edge, a few
      // pixels over what is beside it: a row of a list cut by that edge has
      // its middle there, and is brought whole into sight by scrolling.
      const grip = cut && top !== null && /-resize$/.test(getComputedStyle(top).cursor);
      if (!sticky && !grip) out.underOther.push(`${name(el)} under ${top ? name(top) : "nothing"}`);
    }
  }
  return out;
});

const job = { id: 7, kind: "collection", state: "running", phase: "Collecting 192.0.2.10, 4 at once", done: 3, total: 7, startedMs: NOW };
const RAIL = ["Diagram", "Discover", "Monitor", "Paths", "Backups", "Terminal", "Addresses", "Racks", "Inventory", "Settings"];
const TABS = ["objects", "events", "compare", "crawl", "discover", "trace", "path", "tracert", "whereis", "backup", "ssh", "console"];

/** Whether a job is running in the strip while the window is walked. */
let running = true;
/** Back to the diagram with the dock as it starts: open, below, on its first tab. */
const home = () => st(({ tabs, job }) => {
  const s = window.__cvStore.getState();
  s.setRegisterOpen(false);
  s.setToolsOpen(false);
  s.setHelpOpen(false);
  s.closeDrawer();
  s.select(null, null);
  s.setPaletteOpen(true);
  s.setInspectorOpen(true);
  for (const t of tabs) s.setDockPlacement(t, t === "crawl" || t === "discover" || t === "ssh" || t === "console" ? "right" : "bottom");
  s.setDockMax(false);
  s.setPanelOpen(true);
  s.setDockTab("objects");
  s.setJobs(job ? [job] : []);
}, { tabs: TABS, job: running ? job : null });

/** One walk of everything, at the window and interface size it is called at. */
async function walk() {
  const bad = [];
  const other = [];
  let seen = 0;
  let places = 0;
  let missing = 0;
  const look = async (where) => {
    await settle(page);
    const got = await survey();
    places += 1;
    seen += got.seen;
    if (!got.button || !got.button.inside) missing += 1;
    for (const it of got.underAsk) bad.push(`${where}: ${it}`);
    for (const it of got.underOther) other.push(`${where}: ${it}`);
  };

  await home();
  // The rail, pressed as a person presses it.
  for (const item of RAIL) {
    await page.locator(".cv-nav-item", { hasText: new RegExp(`^${item}$`) }).click();
    await look(`rail ${item}`);
  }
  // Each of a project's settings.
  for (const id of await page.locator(".cv-settings-nav-item").evaluateAll((els) => els.map((el) => el.dataset.section))) {
    await page.locator(`.cv-settings-nav-item[data-section="${id}"]`).click();
    await look(`settings ${id}`);
  }
  // The guide.
  await st(() => window.__cvStore.getState().setHelpOpen(true));
  await look("guide");

  // Every dock tab, below and down the right, with nothing and with a
  // device selected; then folded.
  for (const side of ["bottom", "right"]) {
    for (const tab of TABS) {
      await home();
      await st(({ tab, side }) => {
        const s = window.__cvStore.getState();
        s.setDockPlacement(tab, side);
        s.setDockTab(tab);
      }, { tab, side });
      await look(`${tab} ${side}`);
      await st(() => window.__cvStore.getState().select("n1", null));
      await look(`${tab} ${side}, device selected`);
    }
  }
  for (const tab of ["objects", "crawl"]) {
    await home();
    await st((tab) => { const s = window.__cvStore.getState(); s.setDockTab(tab); s.setPanelOpen(false); }, tab);
    await look(`${tab} folded`);
    await st(() => window.__cvStore.getState().select("n1", null));
    await look(`${tab} folded, device selected`);
  }
  // The dock with the canvas's room.
  await home();
  await st(() => { const s = window.__cvStore.getState(); s.setDockTab("backup"); s.setDockMax(true); });
  await look("backup maximised");
  // A device's drawer, over the inspector's side of the window.
  await home();
  await st(() => window.__cvStore.getState().openDrawer({ kind: "device", nodeId: "n1" }));
  await look("drawer");
  await home();
  await settle(page);
  return { bad, other, seen, places, missing };
}

const SIZES = [[1600, 1000], [1440, 900], [1280, 800]];
const SCALES = ["auto", 0.85, 1, 1.15, 1.3, 1.4];
const elsewhere = new Set();
for (const [w, h] of SIZES) {
  await page.setViewportSize({ width: w, height: h });
  for (const scale of SCALES) {
    await st((scale) => window.__cvStore.getState().setSettings({ uiScale: scale }), scale);
    await settle(page);
    const got = await walk();
    const at = `${w}x${h}, interface ${scale === "auto" ? "auto" : `${Math.round(scale * 100)} %`}`;
    check(`${at}: the button is in the window on all ${got.places} screens and tabs`, got.missing === 0 && got.places > 60, `${got.missing} of ${got.places}`);
    check(`${at}: no control of ${got.seen} in sight is under the Ask AI button`, got.seen > 2000 && got.bad.length === 0, `${got.bad.length}: ${got.bad.slice(0, 12).join(" | ")}`);
    for (const it of got.other) elsewhere.add(`${at}: ${it}`);
  }
}
await st(() => window.__cvStore.getState().setSettings({ uiScale: "auto" }));

// With nothing running the strip is at its shortest, and what a panel has
// along its own bottom (Discover's Discover button, in a dock down the
// right) is nearest the corner.
running = false;
for (const [w, h] of SIZES) {
  await page.setViewportSize({ width: w, height: h });
  await settle(page);
  const got = await walk();
  check(`${w}x${h}, nothing running: no control of ${got.seen} in sight is under the Ask AI button`, got.seen > 2000 && got.bad.length === 0, `${got.bad.length}: ${got.bad.slice(0, 12).join(" | ")}`);
  for (const it of got.other) elsewhere.add(`${w}x${h}, nothing running: ${it}`);
}
running = true;

// The button says how an answer stands while the chat is closed, which
// makes it wider: its room follows it.
{
  await page.setViewportSize({ width: 1280, height: 800 });
  await st(() => window.__emit("corelens://ai-chat", { projectId: "corner", kind: "started" }));
  await st(() => window.__emit("corelens://ai-chat", { projectId: "corner", kind: "waiting", message: "Waiting for your decision in the approval window.", discard: false, forYou: true }));
  await settle(page);
  const marked = await page.locator(".cv-ask-ai").innerText().catch(() => "");
  check("(the button says an answer waits)", /Waiting for you/.test(marked), marked);
  const got = await walk();
  check("a wider button, saying an answer waits, is over no control either", got.seen > 2000 && got.bad.length === 0, `${got.bad.length}: ${got.bad.slice(0, 12).join(" | ")}`);
  await st(() => window.__emit("corelens://ai-chat", { projectId: "corner", kind: "stopped" }));
  await settle(page);
}

// Dragged somewhere else it is where the person put it, and the strips give
// its room back; dropped at the corner again, the corner keeps its room.
{
  await page.setViewportSize({ width: 1440, height: 900 });
  await home();
  // With nothing running: a job's line makes the strip taller by itself.
  await st(() => window.__cvStore.getState().setJobs([]));
  await settle(page);
  const strip = () => page.locator(".cv-panel .cv-dock-strip").first().boundingBox();
  const button = page.locator(".cv-ask-ai");
  const drag = async (to) => {
    const b = await button.boundingBox();
    await page.mouse.move(b.x + b.width / 2, b.y + b.height / 2);
    await page.mouse.down();
    await page.mouse.move(to.x, to.y, { steps: 6 });
    await page.mouse.up();
    await settle(page);
  };
  const kept = await strip();
  const corner = await button.boundingBox();
  check("in its corner the button sits inside the dock's strip", corner.y >= kept.y - 0.5 && corner.y + corner.height <= kept.y + kept.height + 0.5, JSON.stringify({ corner, kept }));
  await drag({ x: 500, y: 300 });
  const moved = await button.boundingBox();
  check("dragged, the button is where it was dropped", Math.abs(moved.x + moved.width / 2 - 500) < 3 && Math.abs(moved.y + moved.height / 2 - 300) < 3, JSON.stringify(moved));
  const given = await strip();
  check("and the strip takes its room back", given.height < kept.height - 4, JSON.stringify({ kept: kept.height, given: given.height }));
  await drag({ x: 1430, y: 895 });
  const back = await button.boundingBox();
  check("dropped at the corner, it is the corner's again", Math.abs(back.x - corner.x) < 1 && Math.abs(back.y - corner.y) < 1, JSON.stringify({ back, corner }));
  check("and forgets the place it was dragged to", (await st(() => localStorage.getItem("corelens.ai.buttonAt"))) === null);
  const again = await survey();
  check("with its room kept again", again.underAsk.length === 0 && Math.abs((await strip()).height - kept.height) < 1, JSON.stringify(again.underAsk));
}

// What else was found on top of a control, whatever it was: nothing may be.
check("no control in sight is under anything else either", elsewhere.size === 0, `${elsewhere.size}: ${[...elsewhere].slice(0, 14).join(" | ")}`);
check("nothing was thrown on the way", pageErrors.length === 0, pageErrors.join(" | ").slice(0, 300));

await browser.close();
if (failures) {
  console.log(`\n${failures} check(s) failed`);
  process.exit(1);
}
console.log("\nall checks passed");
