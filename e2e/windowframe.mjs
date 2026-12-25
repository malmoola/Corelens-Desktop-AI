// The window around the work, at the sizes a laptop has and in the looks a
// person can choose. A project opens with the whole diagram in sight and no
// device under the overview. The save state is read in full in high
// contrast, with checks running and one interface step up, and says itself
// when pointed at. The rail's words, the summary's tiles, the inspector's
// tables, its buttons and its address labels fit where they are. The
// keyboard list, the search box, the Export menu's tick and the address
// register's rows keep inside their frames. Every control of the frame
// shows where the keyboard is. A message about the diagram goes when the
// diagram moves on. Stubbed backend. Invented names and documentation
// addresses only.
//
//     npm run dev            # in another terminal
//     node e2e/windowframe.mjs
import { chromium, settle as rest, webkit } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const SHOTS = process.env.SHOTS ?? null;
const NOW = 1756000000000;

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const LONG = "HARBOUR-DISTRIBUTION-CENTRE-NORTH-WING-CORE-SWITCH-01.campus.example.net";
const device = (id, label, x, y, address, more = {}) => ({
  id, type: "device", position: { x, y }, width: 76, height: 76,
  data: { label, hostname: label, deviceType: "core-switch", tags: [], addresses: [{ id: `${id}-a`, label: "Discovered", address, isPrimary: true }], locked: false, maintenance: false, showDetails: true, ...more },
});
const interfaces = ["TwentyFiveGigE1/0/1", "TwentyFiveGigE1/0/2", "TwentyFiveGigE1/1/1", "HundredGigE1/0/25"];
const nodes = [
  device("c1", "CORE-1", 130, 0, "192.0.2.1", { addresses: [{ id: "c1-a", label: "Discovered", address: "192.0.2.1", isPrimary: true }, ...interfaces.map((label, i) => ({ id: `c1-${i}`, label, address: `198.51.100.${i + 1}`, isPrimary: false }))],
    inventory: { ports: [], vlans: [], spanningTree: [{ instance: "VLAN0010", isRoot: false, rootBridge: "24586 0200.5e10.0001", rootPort: "TwentyFiveGigE1/0/1", blocked: ["TwentyFiveGigE1/0/2", "TwentyFiveGigE1/1/1"] }], routes: [{ prefix: "198.51.100.128/25", protocol: "ospf", nextHops: ["198.51.100.129", "198.51.100.130"], interface: "TwentyFiveGigE1/0/1" }] } }),
  device("c2", LONG, 330, 0, "192.0.2.2", { hostname: "CORE-2" }),
  device("d1", "DIST-1", 130, 260, "192.0.2.11"), device("d2", "DIST-2", 330, 260, "192.0.2.12"),
  device("a1", "ACC-1", 30, 520, "192.0.2.21"), device("a2", "ACC-2", 230, 520, "192.0.2.22"), device("a3", "ACC-3", 430, 520, "192.0.2.23"),
];
const link = (id, source, target, a, b) => ({ id, source, target, type: "live", data: { sourcePortLabel: a, targetPortLabel: b, enabled: true } });
const edges = [
  link("l1", "c1", "c2", "HundredGigE1/0/25", "HundredGigE1/0/25"), link("l2", "c1", "c2", "HundredGigE1/0/26", "HundredGigE1/0/26"),
  link("l3", "c1", "d1", "TwentyFiveGigE1/0/1", "TwentyFiveGigE1/1/1"), link("l4", "c1", "d2", "TwentyFiveGigE1/0/2", "TwentyFiveGigE1/1/1"),
  link("l5", "d1", "a1", "Po11", "Po1"), link("l6", "d1", "a2", "Po12", "Po1"), link("l7", "d2", "a3", "Po13", "Po1"),
];
const seven = {
  meta: { id: "frame", name: "Harbour distribution centre", customer: "", site: "", ticket: "", engineer: "", description: "", createdAt: NOW, updatedAt: NOW, archived: false },
  documentVersion: 1,
  document: { activePageId: "p1", probes: [{ id: "pr1", projectId: "frame", objectKind: "node", objectId: "c1", kind: "icmp", target: "192.0.2.1", intervalSeconds: 5, timeoutMs: 1000, failureThreshold: 3, enabled: true }], pages: [{ id: "p1", name: "Page 1", canvas: { gridEnabled: true, nodeStyle: "glyph" }, nodes, edges }] },
};
const one = {
  meta: { ...seven.meta, id: "one", name: "One device" },
  documentVersion: 1,
  document: { activePageId: "p1", probes: [], pages: [{ id: "p1", name: "Page 1", canvas: {}, nodes: [nodes[2]], edges: [] }] },
};

// ENGINE=webkit: the engine the application's window is on a Mac and on Linux.
const browser = await (process.env.ENGINE === "webkit" ? webkit : chromium).launch();
const open = async (viewport, id, folded = false) => {
  const page = await browser.newPage({ viewport });
  await page.addInitScript(({ all, id, folded }) => {
    if (folded) localStorage.setItem("corelens.view.panelOpen", "false");
    let next = 1;
    window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
    const metaOf = (p) => ({ id: p.meta.id, name: p.meta.name, customer: "", site: "", ticket: "", engineer: "", description: "", created_at: p.meta.createdAt, updated_at: p.meta.updatedAt, archived: false });
    window.__TAURI_INTERNALS__ = {
      transformCallback() { return next++; },
      invoke(cmd) {
        if (cmd === "plugin:event|listen") return Promise.resolve(next++);
        const p = all.find((x) => x.meta.id === id);
        if (cmd === "list_projects") return Promise.resolve([metaOf(p)]);
        if (cmd === "load_project") return Promise.resolve({ meta: metaOf(p), document_version: p.documentVersion, document: p.document });
        if (cmd === "save_project") return Promise.resolve(null);
        if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1", minimap: "true" });
        if (cmd === "licence_status") return Promise.resolve({ state: "trial", daysLeft: 14, endsMs: Date.now() + 14 * 86400000, viewOnly: false });
        if (cmd === "list_workspaces") return Promise.resolve({ workspaces: [{ id: "general", name: "General", projects: 1, settings: { aiLocalOnly: false, mcpBridge: false } }], projects: {}, last: "general" });
        if (cmd === "get_workspace_settings") return Promise.resolve({ aiLocalOnly: false, mcpBridge: false });
        if (cmd === "vault_status") return Promise.resolve({ exists: true, unlocked: true, credentials: 0, minimumPassphrase: 12 });
        return Promise.resolve([]);
      },
    };
  }, { all: [seven, one], id, folded });
  page.on("pageerror", (e) => { failures++; console.log("PAGE EXCEPTION:", String(e).slice(0, 300)); });
  await page.goto(URL, { waitUntil: "networkidle" });
  await rest(page);
  await page.locator(".cv-project-open").first().click();
  await rest(page);
  return page;
};

// ------------------------------------------------------ opening a project
for (const folded of [true, false]) for (const [w, h] of [[1280, 800], [1440, 900], [1600, 1000], [1024, 700]]) {
  const p = await open({ width: w, height: h }, "frame", folded);
  const at = `${w}x${h}${folded ? ", the dock folded" : ""}`;
  const got = await p.evaluate(() => {
    const pane = document.querySelector(".cv-canvas .react-flow").getBoundingClientRect();
    const map = document.querySelector(".react-flow__minimap").getBoundingClientRect();
    const out = { zoom: Math.round(new DOMMatrixReadOnly(getComputedStyle(document.querySelector(".react-flow__viewport")).transform).a * 100), low: 0, tabs: Math.round(pane.bottom), outside: [], under: [], missed: [] };
    for (const node of document.querySelectorAll(".react-flow__node")) {
      let r = null;
      for (const el of [node, ...node.querySelectorAll("*")]) {
        const b = el.getBoundingClientRect();
        if (!b.width || !b.height || getComputedStyle(el).visibility === "hidden" || getComputedStyle(el).opacity === "0" || el.classList.contains("react-flow__handle") || el.closest(".react-flow__resize-control")) continue;
        r = r ? { left: Math.min(r.left, b.left), right: Math.max(r.right, b.right), top: Math.min(r.top, b.top), bottom: Math.max(r.bottom, b.bottom) } : { left: b.left, right: b.right, top: b.top, bottom: b.bottom };
      }
      const id = node.dataset.id;
      out.low = Math.max(out.low, Math.round(r.bottom));
      if (r.left < pane.left - 1 || r.right > pane.right + 1 || r.top < pane.top - 1 || r.bottom > pane.bottom + 1) out.outside.push(`${id} ${Math.round(r.left)},${Math.round(r.top)}-${Math.round(r.right)},${Math.round(r.bottom)}`);
      if (r.right > map.left && r.bottom > map.top) out.under.push(id);
      const b = node.getBoundingClientRect();
      const top = document.elementFromPoint(b.left + b.width / 2, b.top + b.height / 2);
      if (!top || top.closest(".react-flow__minimap")) out.missed.push(id);
    }
    return out;
  });
  check(`${at}: a project opens with every device and the lines under it above the page tabs`, got.outside.length === 0, JSON.stringify(got));
  check(`${at}: with no device under the overview, each answering a press`, got.under.length === 0 && got.missed.length === 0, JSON.stringify(got));
  check(`${at}: and at a size it can be read at`, got.zoom >= (h < 750 ? 30 : 45), `${got.zoom} %`);
  if (SHOTS) await p.screenshot({ path: `${SHOTS}/opened-${w}${folded ? "-folded" : ""}.png` });
  await p.close();
}

const page = await open({ width: 1440, height: 900 }, "frame");
const settle = () => rest(page);
const st = (fn, arg) => page.evaluate(fn, arg);

// ------------------------------------------------------------ the top bar
{
  const bar = () => st(() => {
    const q = (sel) => document.querySelector(`.cv-topbar ${sel}`);
    const cut = (el) => el.scrollWidth > el.clientWidth + 1;
    const edge = q(".cv-topbar-left").getBoundingClientRect().right;
    const name = q(".cv-project-name");
    return { fit: q("")?.dataset?.fit ?? document.querySelector(".cv-topbar").dataset.fit ?? "whole", save: q(".cv-save-text").textContent, cut: (() => { const r = document.createRange(); r.selectNodeContents(q(".cv-save-text")); return r.getBoundingClientRect().width - q(".cv-save-text").getBoundingClientRect().width > 0.01; })() || cut(q(".cv-save-text")) || cut(q(".cv-save-state")) || q(".cv-save-state").getBoundingClientRect().right > edge + 0.5,
      says: q(".cv-save-state").getAttribute("title"), pill: q(".cv-run-pill")?.textContent ?? "", name: Math.round(name.getBoundingClientRect().width),
      verbs: q(".cv-doc-verbs").getBoundingClientRect().right <= edge + 0.5, right: Math.round(document.querySelector(".cv-topbar-actions").getBoundingClientRect().right) };
  });
  let n = 0;
  for (const [what, w, h, look] of [
    ["high contrast at 1440", 1440, 900, { highContrast: true, uiScale: "auto" }],
    ["high contrast at 1280", 1280, 800, { highContrast: true, uiScale: "auto" }],
    ["1280 one step up", 1280, 800, { highContrast: false, uiScale: 1 }],
    ["1280", 1280, 800, { highContrast: false, uiScale: "auto" }],
  ]) {
    for (const running of [false, true]) {
      await page.setViewportSize({ width: w, height: h });
      await st(({ look, running, n }) => {
        const s = window.__cvStore.getState();
        s.setSettings(look);
        window.__cvStore.setState({ session: running ? { id: "s", state: "running", startedAt: Date.now() } : { id: null, state: "stopped", startedAt: null } });
        s.updateMeta({ description: `Edit ${n}` });
      }, { look, running, n: ++n });
      await page.waitForTimeout(150);
      const unsaved = await bar();
      await settle();
      const saved = await bar();
      const at = `${what}${running ? ", checks running" : ""}`;
      check(`${at}: Unsaved changes is read in full`, unsaved.save === "Unsaved changes" && !unsaved.cut && unsaved.verbs, JSON.stringify(unsaved));
      check(`${at}: and Saved with its time`, /^Saved \S/.test(saved.save) && !saved.cut && saved.verbs && saved.right <= w, JSON.stringify(saved));
      check(`${at}: pointed at, it says all of itself`, saved.says === saved.save && unsaved.says === unsaved.save, `${unsaved.says} / ${saved.says}`);
      if (running) check(`${at}: the run says what it checks`, /^Checking \d+/.test(saved.pill), saved.pill);
      if (SHOTS && running) await page.screenshot({ path: `${SHOTS}/bar-${n}.png`, clip: { x: 0, y: 0, width: w, height: 60 } });
    }
  }
  await page.setViewportSize({ width: 1440, height: 900 });
  await st(() => { window.__cvStore.setState({ session: { id: null, state: "stopped", startedAt: null } }); window.__cvStore.getState().setSettings({ highContrast: false, uiScale: "auto" }); });
  await settle();
}

// ------------------------------------------ the rail and the summary's tiles
for (const [w, h, scale] of [[1600, 1000, "auto"], [1600, 1000, 0.8], [1280, 800, "auto"], [1280, 800, 0.8], [1440, 900, 1.3], [1280, 800, 1.4], [1024, 700, 2]]) {
  await page.setViewportSize({ width: w, height: h });
  await st((scale) => { const s = window.__cvStore.getState(); s.setSettings({ uiScale: scale }); s.select(null, null); }, scale);
  await settle();
  const got = await st(() => {
    const text = (el) => { const r = document.createRange(); r.selectNodeContents(el); return r.getBoundingClientRect(); };
    const rail = [];
    for (const span of document.querySelectorAll(".cv-nav-item > span")) {
      const t = text(span);
      const item = span.parentElement.getBoundingClientRect();
      const s = getComputedStyle(span.parentElement);
      const room = item.width - parseFloat(s.paddingLeft) - parseFloat(s.paddingRight) - 2;
      // Two pixels to spare: an engine that sets small type to whole pixels
      // makes a word of nine letters that much wider.
      if (t.width > room - 2 || t.bottom > item.bottom + 0.5 || span.getBoundingClientRect().bottom > item.bottom + 0.5) rail.push(`${span.textContent}: ${t.width.toFixed(1)} in ${room.toFixed(1)}, ends ${(item.bottom - t.bottom).toFixed(1)} above its edge`);
    }
    const tiles = [];
    const cells = [...document.querySelectorAll(".cv-diagram-cell")];
    for (const cell of cells) {
      const c = cell.getBoundingClientRect();
      const label = cell.lastElementChild;
      const t = text(label);
      if (label.scrollWidth > label.clientWidth + 1 || t.right > c.right + 0.5 || t.bottom > c.bottom + 0.5) tiles.push(`${label.textContent}: ${t.width.toFixed(1)} in ${c.width.toFixed(1)}`);
    }
    const inspector = document.querySelector(".cv-inspector");
    return { rail, tiles, cells: inspector.getBoundingClientRect().width ? cells.length : 0, rows: new Set(cells.map((c) => Math.round(c.getBoundingClientRect().top))).size, wide: inspector.scrollWidth > inspector.clientWidth + 1 };
  });
  check(`${w}x${h}, size ${scale}: every word on the rail is whole`, got.rail.length === 0, got.rail.join("; "));
  if (got.cells) check(`${w}x${h}, size ${scale}: so is every word in the summary's tiles, in one row or two`, got.tiles.length === 0 && got.rows <= 2 && !got.wide, `${got.rows} rows; ${got.tiles.join("; ")}`);
}

// ---------------- the details panel inside the window at every interface size
for (const w of [1081, 1100, 1160, 1280, 1440, 1500]) for (const scale of [1.3, 1.5, 2]) for (const picked of [null, "c1"]) {
  await page.setViewportSize({ width: w, height: 900 });
  await st(({ scale, picked }) => { const s = window.__cvStore.getState(); s.setPanelOpen(false); s.setSettings({ uiScale: scale }); s.select(picked, null); }, { scale, picked });
  await settle();
  const at = `${w}, size ${scale}, ${picked ? "a device selected" : "nothing selected"}`;
  const look = () => st(() => {
    const box = (q) => { const r = document.querySelector(q)?.getBoundingClientRect(); return r && r.width ? { left: Math.round(r.left), right: Math.round(r.right), width: Math.round(r.width) } : null; };
    return { details: box(".cv-inspector"), shapes: box(".cv-palette"), canvas: box(".cv-canvas"), handle: box(".cv-rail-right"), over: document.querySelector(".cv-main").scrollWidth - document.querySelector(".cv-main").clientWidth, w: innerWidth };
  });
  const got = await look();
  check(`${at}: nothing of the diagram's row is past the window's edge`, (!got.details || got.details.right <= got.w) && got.canvas.right <= got.w && got.over <= 0 && got.canvas.width >= 200, JSON.stringify(got));
  if (picked) check(`${at}: and the details are there, their handle on their edge`, got.details !== null && Math.abs((got.handle.left + got.handle.right) / 2 - got.details.left) <= 3, JSON.stringify(got));
  if (w === 1100 && scale === 1.5 && !picked) {
    // Brought back by hand, the shape list stays, and the rest still fits.
    check(`${at}: the shape list gave way`, got.shapes === null, JSON.stringify(got));
    await page.locator(".cv-rail-left").click();
    await settle();
    const kept = await look();
    check(`${at}: brought back by hand it stays, inside the window`, kept.shapes !== null && kept.over <= 0 && (!kept.details || kept.details.right <= kept.w), JSON.stringify(kept));
    if (SHOTS) await page.screenshot({ path: `${SHOTS}/large-type.png` });
    await page.locator(".cv-rail-left").click();
    await st(() => window.__cvStore.getState().setPaletteOpen(true));
    await settle();
  }
}
await st(() => { const s = window.__cvStore.getState(); s.setSettings({ uiScale: "auto" }); s.select(null, null); });

// ---------------------------------------------------------- the inspector
for (const [w, h] of [[1600, 1000], [1440, 900], [1280, 800]]) {
  await page.setViewportSize({ width: w, height: h });
  await st(() => window.__cvStore.getState().select("c1", null));
  await settle();
  const insp = page.locator(".cv-inspector");
  const tab = async (name) => { await insp.locator('[role="tab"]', { hasText: new RegExp(`^${name}$`) }).click(); await settle(); };
  const heights = await st(() => [...document.querySelectorAll(".cv-inspector-actions .cv-btn")].map((b) => Math.round(b.getBoundingClientRect().height)));
  check(`${w}: the inspector's buttons are of one height`, new Set(heights).size === 1 && heights.length >= 7, heights.join(", "));
  await tab("Ports");
  const table = await st(() => {
    const t = document.querySelector('.cv-inspector [aria-label="Neighbours"] table');
    const frame = t.closest(".cv-table-scroll") ?? t.parentElement;
    const panel = document.querySelector(".cv-inspector").getBoundingClientRect();
    const f = frame.getBoundingClientRect();
    const long = [...t.querySelectorAll("button")].find((b) => b.textContent.startsWith("HARBOUR"));
    const cell = long.closest("td").getBoundingClientRect();
    return { frame: Math.round(f.right), panel: Math.round(panel.right), scrolls: getComputedStyle(frame).overflowX !== "visible", over: frame.scrollWidth - frame.clientWidth, name: Math.round(cell.width), inside: long.getBoundingClientRect().right <= cell.right + 0.5, last: Math.round(t.querySelector("tbody td:last-child").getBoundingClientRect().right) };
  });
  check(`${w}: the neighbours' table keeps inside the inspector, a long name broken to fit, and scrolls where it is still too wide`, table.frame <= table.panel && table.inside && table.name >= 60 && (table.over <= 1 || table.scrolls), JSON.stringify(table));
  if (w >= 1600) check(`${w}: with its last column in sight`, table.last <= table.panel, JSON.stringify(table));
  if (SHOTS) await page.screenshot({ path: `${SHOTS}/ports-${w}.png` });
  const others = await st(() => [...document.querySelectorAll(".cv-inspector table")].filter((t) => !t.closest(".cv-table-scroll")).length);
  check(`${w}: no table of the inspector is without a frame to scroll in`, others === 0, String(others));
  await tab("Checks");
  const labels = await st(() => [...document.querySelectorAll(".cv-inspector .cv-addr-label")].map((i) => ({ value: i.value, whole: i.scrollWidth <= i.clientWidth + 1, says: i.title })));
  check(`${w}: an address's label is read whole, an interface's name among them`, labels.length === 5 && labels.every((l) => l.whole && l.says === l.value), JSON.stringify(labels.filter((l) => !l.whole)));
  if (SHOTS) await page.screenshot({ path: `${SHOTS}/checks-${w}.png` });
}
{
  // A display name of its own: the heading is what the diagram calls it.
  await st(() => window.__cvStore.getState().editNodeData("d1", { label: "Distribution, north wing" }));
  await st(() => window.__cvStore.getState().select("d1", null));
  await settle();
  const heading = await page.locator(".cv-inspector .cv-device-name").innerText();
  check("renamed, a device's heading is the name the diagram shows", heading === "Distribution, north wing", heading);
  await st(() => window.__cvStore.getState().undo());
  await st(() => window.__cvStore.getState().select(null, null));
  await settle();
}

// ------------------------------- the keyboard list, the search box, a tick
await page.setViewportSize({ width: 1440, height: 900 });
await settle();
for (const [w, scale] of [[1440, "auto"], [1280, 1.3], [900, "auto"]]) {
  await page.setViewportSize({ width: w, height: 900 });
  await st((scale) => window.__cvStore.getState().setSettings({ uiScale: scale }), scale);
  await settle();
  await page.locator(".react-flow__pane").click({ position: { x: 30, y: 60 } });
  await page.keyboard.press("?");
  await settle();
  const got = await st(() => {
    const card = document.querySelector(".cv-help-card");
    if (!card) return null;
    const c = card.getBoundingClientRect();
    const out = [...card.querySelectorAll(".cv-help-row")].flatMap((row) => {
      const col = row.parentElement.getBoundingClientRect();
      const what = row.querySelector("span").getBoundingClientRect();
      const keys = row.querySelector("kbd").getBoundingClientRect();
      return what.right > col.right + 0.5 || keys.right > col.right + 0.5 || what.width < 90 ? [`${row.querySelector("kbd").textContent}: words ${Math.round(what.width)} wide to ${Math.round(what.right)} of ${Math.round(col.right)}`] : [];
    });
    return { out, sideways: card.scrollWidth - card.clientWidth, inside: c.left >= 0 && c.right <= innerWidth };
  });
  check(`${w}, size ${scale}: the keyboard list keeps every key and its words inside the dialog`, got !== null && got.out.length === 0 && got.sideways <= 0 && got.inside, JSON.stringify(got));
  await page.keyboard.press("Escape");
  if (await page.locator(".cv-help-card").count()) await page.locator(".cv-help-head button").click();
  await settle();
}
await page.setViewportSize({ width: 1440, height: 900 });
await st(() => window.__cvStore.getState().setSettings({ uiScale: "auto" }));
await settle();
{
  await page.keyboard.press("Control+k");
  await settle();
  const got = await st(() => {
    const box = document.querySelector(".cv-command-palette").getBoundingClientRect();
    const field = document.querySelector(".cv-command-input").getBoundingClientRect();
    return { left: Math.round(field.left - box.left), right: Math.round(box.right - field.right) };
  });
  check("the search field stands inside its box, as far from one side as from the other", got.right >= 4 && Math.abs(got.left - got.right) <= 1, JSON.stringify(got));
  await page.keyboard.press("Escape");
  await settle();
  await page.locator(".cv-topbar summary", { hasText: /^Export$/ }).click();
  await settle();
  const tick = await st(() => {
    const row = [...document.querySelectorAll(".cv-topbar label")].find((l) => /Print-friendly/.test(l.textContent));
    const box = row.querySelector("input").getBoundingClientRect();
    const words = document.createRange();
    words.selectNodeContents(row);
    const text = [...row.childNodes].find((n) => n.nodeType === 3 && n.textContent.trim());
    words.selectNode(text);
    const t = words.getBoundingClientRect();
    return { boxRight: Math.round(box.right), textLeft: Math.round(t.left), apart: Math.round(Math.abs((box.top + box.bottom) / 2 - (t.top + t.bottom) / 2)) };
  });
  check("in Export, the Print-friendly tick is beside its words", tick.boxRight <= tick.textLeft && tick.apart <= 12, JSON.stringify(tick));
  await page.keyboard.press("Escape");
  await settle();
}

// ------------------------------------------------- the address register
{
  await st(() => {
    const s = window.__cvStore.getState();
    for (const [i, cidr] of ["192.0.2.0/24", "198.51.100.0/29", "203.0.113.4/32"].entries()) s.addIpamSubnet(cidr, { name: `TwentyFiveGigE1/0/${i}` });
    s.setRegisterOpen(true);
  });
  await settle();
  for (const [w, h] of [[1280, 800], [1600, 1000]]) {
    await page.setViewportSize({ width: w, height: h });
    await settle();
    const got = await st(() => {
      const table = document.querySelector(".cv-ipam-table");
      if (!table) return null;
      const head = table.querySelector("thead tr").getBoundingClientRect();
      const rows = [...table.querySelectorAll("tr.cv-ipam-subnet")];
      const out = { rows: rows.length, wrapped: 0, short: 0, kept: Math.round(rows[0]?.lastElementChild.getBoundingClientRect().width ?? -1) };
      for (const row of rows) {
        const range = document.createRange();
        range.selectNodeContents(row.children[3]);
        const lines = new Set([...range.getClientRects()].filter((r) => r.width > 1 && r.height > 9).map((r) => Math.round(r.top)));
        if (lines.size > 1) out.wrapped++;
        // The line under a row is drawn by its cells: as far as the last one
        // that is a cell and can be seen.
        const drawn = [...row.children].filter((c) => getComputedStyle(c).display === "table-cell" && getComputedStyle(c).opacity !== "0" && parseFloat(getComputedStyle(c).borderBottomWidth) > 0);
        if (Math.max(...drawn.map((c) => c.getBoundingClientRect().right)) < head.right - 1) out.short++;
      }
      return out;
    });
    check(`${w}: the register's Used is on one line with its bar, and each row's line runs as far as the heading`, got !== null && got.rows > 0 && got.wrapped === 0 && got.short === 0 && got.kept <= 40, JSON.stringify(got));
    if (SHOTS) await page.screenshot({ path: `${SHOTS}/register-${w}.png` });
  }
  // A subnet's, behind the button at its row's end: nothing of the row is
  // covered while it is pointed at, nor after the pointer has left the one
  // that was pressed.
  {
    const first = page.locator("tr.cv-ipam-subnet").first();
    const read = () => first.evaluate((tr) => [...tr.children].slice(0, 7).flatMap((cell) => {
      const range = document.createRange();
      range.selectNodeContents(cell);
      return [...range.getClientRects()].filter((r) => r.width > 1).filter((r) => {
        const at = [r.left + 1, r.left + r.width / 2, r.right - 1].map((x) => document.elementFromPoint(x, r.top + r.height / 2));
        return at.some((el) => !el || !cell.contains(el));
      }).map(() => cell.textContent.trim());
    }));
    await first.hover();
    await settle();
    const pointed = await read();
    await first.locator(".cv-cidr").click();
    await first.locator(".cv-cidr").click();
    await page.mouse.move(5, 500);
    await settle();
    const left = await read();
    check("a subnet pointed at, or pressed and left, is read to the end of its row", pointed.length === 0 && left.length === 0, `${pointed.join(", ")} / ${left.join(", ")}`);
    const more = first.locator(".cv-ipam-more button");
    await more.click();
    await settle();
    const names = await page.locator(".cv-menu button").evaluateAll((all) => all.filter((b) => { const r = b.getBoundingClientRect(); return b.contains(document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2)); }).map((b) => b.textContent));
    check("and the button at its end has what can be done with it", names.join(", ") === "Edit, Add address, Add range, Remove", names.join(", "));
    await more.click();
    await settle();
    const shut = await page.locator(".cv-menu").count();
    await more.click();
    await page.keyboard.press("Escape");
    await settle();
    check("pressed again it closes, and Escape gives the keyboard back to it", shut === 0 && (await page.locator(".cv-menu").count()) === 0 && (await more.evaluate((b) => b === document.activeElement)));
  }
  // An address's own buttons, inside an opened subnet, show like its row's.
  await page.locator(".cv-cidr").first().click();
  await settle();
  const row = page.locator(".cv-ipam-addresses tbody tr").first();
  await row.hover();
  await settle();
  const seen = await row.locator(".cv-ipam-actions button").first().evaluate((b) => { let o = 1; for (let e = b; e; e = e.parentElement) o *= parseFloat(getComputedStyle(e).opacity); return o; }).catch(() => null);
  check("an address pointed at in the register shows its buttons", seen === 1, String(seen));
  await st(() => window.__cvStore.getState().setRegisterOpen(false));
  await page.setViewportSize({ width: 1440, height: 900 });
  await settle();
}

// --------------------------------------------------- where the keyboard is
{
  await st(() => { window.__cvStore.getState().setPanelOpen(true); document.activeElement?.blur(); });
  await settle();
  const without = [];
  let looked = 0;
  for (const region of [".cv-topbar", ".cv-nav", ".cv-canvas-tools", ".cv-panel"]) {
    const first = page.locator(`${region} button:visible, ${region} summary:visible, ${region} [tabindex="0"]:visible`).first();
    await first.focus();
    for (let i = 0; i < 26; i++) {
      await page.keyboard.press("Tab");
      const got = await st((region) => {
        const el = document.activeElement;
        if (!el || !el.closest(region)) return null;
        const cs = getComputedStyle(el);
        const ring = cs.outlineStyle !== "none" && parseFloat(cs.outlineWidth) >= 2;
        return { ring: ring || (cs.boxShadow !== "none" && el.matches("input, select, textarea")), name: `${el.className?.toString().split(" ")[0]} ${(el.getAttribute("aria-label") ?? el.title ?? el.textContent ?? "").trim().slice(0, 30)}` };
      }, region);
      if (!got) break;
      looked++;
      if (!got.ring) without.push(got.name);
    }
  }
  check("every control of the window's frame shows a ring while the keyboard is on it, the four counts among them", looked > 25 && without.length === 0, `${looked} looked at; ${without.join("; ")}`);
}

// ------------------------------------------- a message and what came after
{
  const line = () => st(() => window.__cvStore.getState().statusMessage);
  const press = async (sel) => { await page.locator(sel).first().click(); await settle(); };
  await press('[data-region="arrange-layers"]');
  const laid = await line();
  await page.waitForTimeout(400);
  await page.keyboard.press("Control+z");
  await settle();
  check("a layout says what it did, and an undo takes that away with it", /arranged|laid out/i.test(laid ?? "") && (await line()) === null, `${laid} / ${await line()}`);
  await press('[data-region="arrange-layers"]');
  const again = await line();
  await page.waitForTimeout(400);
  await page.locator('.cv-page-tabs button[title*="page" i], .cv-page-tabs button[aria-label*="Add" i]').last().click();
  await settle();
  const pages = await st(() => window.__cvStore.getState().doc.pages.length);
  const after = await line();
  // Anything else keeps its time, however lately it was said and whoever
  // was moving the pointer.
  const failed = "Saved on this machine, but not to the shared folder: it is offline.";
  await page.mouse.move(700, 400);
  await st((said) => window.__cvStore.setState({ statusMessage: said }), failed);
  await page.mouse.move(720, 420);
  await page.waitForTimeout(300);
  const here = await st(() => window.__cvStore.getState().doc.activePageId);
  await page.locator(".cv-page-tab").first().click();
  await settle();
  check("a save that failed is still said on another page", (await st(() => window.__cvStore.getState().doc.activePageId)) !== here && (await line()) === failed, String(await line()));
  check("and so does going on to another page", pages === 2 && again !== null && after !== again, `${pages} pages; ${again} / ${after}`);
}
await page.close();

// ----------------------------------------------------------- small counts
{
  const p = await open({ width: 1440, height: 900 }, "one");
  const facts = await p.locator(".cv-diagram-facts").innerText();
  check("one device is 1 device", /\b1 device\b/.test(facts) && /\b0 links\b/.test(facts) && !/1 devices/.test(facts), facts.replace(/\s+/g, " "));
  await p.evaluate(() => { const s = window.__cvStore.getState(); s.setPanelOpen(true); });
  await rest(p);
  const popup = p.waitForEvent("popup", { timeout: 10000 }).catch(() => null);
  await p.locator('.cv-panel-tools button', { hasText: /window/i }).first().click();
  const own = await popup;
  await rest(p);
  const title = own ? await own.title() : "no window";
  check("the dock's own window is titled with the product's name", title === "Corelens Desktop AI — One device", title);
  await p.close();
}

console.log(failures === 0 ? "\nall ok" : `\n${failures} failed`);
await browser.close();
process.exit(failures ? 1 : 0);
