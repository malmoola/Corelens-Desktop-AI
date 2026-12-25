// The interface at every size from 50 to 200 %, in windows from 900 x 600.
// The top bar: the save state in full, and Save, Undo, Redo, More, Help and
// the rest each in sight, pressable, or in the menu at the bar's end when
// that is; nothing in the bar over anything else, nothing outside the
// window. The strip's menus open inside the window. A button's glyph is as
// large in its button at every size, and the drawing is the same at all of
// them. The register's search keeps the width to read what is typed.
// Stubbed backend. Invented names and documentation addresses only.
//
//     npm run dev            # in another terminal
//     node e2e/interfacesize.mjs
import { chromium, settle as rest, webkit } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const SHOTS = process.env.SHOTS ?? null;
const NOW = 1756000000000;

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const device = (id, label, deviceType, x, y, address, more = {}) => ({
  id, type: "device", position: { x, y }, width: 76, height: 76,
  data: { label, deviceType, tags: [], addresses: [{ id: `${id}-a`, label: "Discovered", address, isPrimary: true }], locked: false, maintenance: false, showDetails: true, ...more },
});
const link = (id, source, target, a, b, more = {}) => ({ id, source, target, type: "live", data: { sourcePortLabel: a, targetPortLabel: b, enabled: true, ...more } });
const project = {
  meta: { id: "size", name: "Harbour distribution centre campus refresh", customer: "Example Customer", site: "Example site", ticket: "CHG-0001", engineer: "", description: "", createdAt: NOW, updatedAt: NOW, archived: false },
  documentVersion: 1,
  document: {
    activePageId: "p1", probes: [],
    ipam: { entries: [], subnets: [{ id: "s1", cidr: "192.0.2.0/24", name: "Management" }, { id: "s2", cidr: "198.51.100.0/24", name: "Users" }] },
    pages: [{ id: "p1", name: "Page 1", canvas: { gridEnabled: true, nodeStyle: "glyph" },
      nodes: [device("w1", "203.0.113.1", "cloud", 0, 0, "203.0.113.1"), device("w2", "203.0.113.5", "cloud", 220, 0, "203.0.113.5"),
        device("c1", "CORE-1", "core-switch", 0, 220, "192.0.2.1", { locked: true, serviceUrl: "https://wiki.example/core" }), device("c2", "CORE-2", "core-switch", 220, 220, "192.0.2.2"),
        device("d1", "DIST-1", "distribution-switch", 0, 440, "192.0.2.11"), device("a1", "ACC-1", "access-switch", 220, 440, "192.0.2.21")],
      edges: [link("l1", "c1", "w1", "Twe1/0/24", "", { cableType: "wan", label: "WAN" }), link("l2", "c2", "w2", "Twe1/0/24", "", { cableType: "wan" }),
        link("l3", "c1", "c2", "Hu1/0/25", "Hu1/0/25", { label: "ring" }), link("l4", "c1", "d1", "Twe1/0/1", "Twe1/1/1"), link("l5", "c2", "a1", "Twe1/0/2", "Te1/1/1", { cableType: "fiber-sm" })] }],
  },
};

// ENGINE=webkit: the engine the application's window is on a Mac and on Linux.
const browser = await (process.env.ENGINE === "webkit" ? webkit : chromium).launch();
const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
await page.addInitScript(({ p }) => {
  let next = 1;
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  const meta = { id: p.meta.id, name: p.meta.name, customer: p.meta.customer, site: p.meta.site, ticket: p.meta.ticket, engineer: "", description: "", created_at: p.meta.createdAt, updated_at: p.meta.updatedAt, archived: false };
  window.__TAURI_INTERNALS__ = {
    transformCallback() { return next++; },
    invoke(cmd) {
      if (cmd === "plugin:event|listen") return Promise.resolve(next++);
      if (cmd === "list_projects") return Promise.resolve([meta]);
      if (cmd === "load_project") return Promise.resolve({ meta, document_version: 1, document: p.document });
      if (cmd === "save_project") return Promise.resolve(null);
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1", minimap: "true" });
      if (cmd === "licence_status") return Promise.resolve({ state: "trial", daysLeft: 14, endsMs: Date.now() + 14 * 86400000, viewOnly: false });
      if (cmd === "list_workspaces") return Promise.resolve({ workspaces: [{ id: "general", name: "General", projects: 1, settings: { aiLocalOnly: false, mcpBridge: false } }], projects: {}, last: "general" });
      if (cmd === "get_workspace_settings") return Promise.resolve({ aiLocalOnly: false, mcpBridge: false });
      if (cmd === "vault_status") return Promise.resolve({ exists: true, unlocked: true, credentials: 0, minimumPassphrase: 12 });
      return Promise.resolve([]);
    },
  };
}, { p: project });
page.on("pageerror", (e) => { failures++; console.log("PAGE EXCEPTION:", String(e).slice(0, 300)); });
await page.goto(URL, { waitUntil: "networkidle" });
await rest(page);
await page.locator(".cv-project-open").first().click();
await rest(page);

const st = (fn, arg) => page.evaluate(fn, arg);
const settle = () => rest(page);
const size = async (w, h, scale) => {
  await page.setViewportSize({ width: w, height: h });
  await st((s) => window.__cvStore.getState().setSettings({ uiScale: s }), scale);
  await settle();
};

// -------------------------------------------------------------- the top bar
/** What of the bar is in sight and presses itself, what is over what, and
 *  how the save state reads. */
const bar = () => st(() => {
  const root = document.querySelector(".cv-topbar");
  const shell = document.querySelector(".cv-shell").getBoundingClientRect();
  const shown = (el) => { const r = el?.getBoundingClientRect(); return r && r.width > 2 && r.height > 2 && getComputedStyle(el).visibility !== "hidden" ? r : null; };
  const pressed = (el) => {
    const r = shown(el);
    if (!r) return null;
    const at = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2);
    return r.right <= shell.right + 0.5 && r.left >= shell.left - 0.5 && !!at && (el.contains(at) || at.contains(el));
  };
  const named = {
    save: '[data-region="save"]', undo: '[data-region="undo"]', redo: '[data-region="redo"]', more: ".cv-more > summary", help: '[data-region="help"]',
    search: '[data-region="search"]', diagnose: '[data-action="diagnose-open"]', import: '[data-region="import"]', export: ".cv-export > summary", start: ".cv-btn-start:not(.cv-btn-update), .cv-run-stop",
  };
  const controls = Object.fromEntries(Object.entries(named).map(([k, sel]) => [k, pressed(root.querySelector(sel))]));
  const parts = [...root.querySelectorAll(".cv-project-name, .cv-ticket, .cv-save-state, .cv-count, .cv-run-pill, .cv-licence-notice, .cv-clock, .cv-topbar button, .cv-topbar summary")]
    .filter((el) => !el.closest(".cv-dropdown-menu") && shown(el));
  const over = [];
  for (const [i, a] of parts.entries()) for (const b of parts.slice(i + 1)) {
    if (a.contains(b) || b.contains(a)) continue;
    const p = a.getBoundingClientRect(), q = b.getBoundingClientRect();
    if (Math.min(p.right, q.right) - Math.max(p.left, q.left) > 1 && Math.min(p.bottom, q.bottom) - Math.max(p.top, q.top) > 1) over.push(`${a.textContent.trim().slice(0, 20)} / ${b.textContent.trim().slice(0, 20)}`);
  }
  const text = root.querySelector(".cv-save-text");
  const range = document.createRange();
  range.selectNodeContents(text);
  const box = text.getBoundingClientRect();
  const group = root.querySelector(".cv-topbar-left").getBoundingClientRect();
  return { fit: root.dataset.fit ?? "whole", controls, over, out: parts.filter((el) => el.getBoundingClientRect().right > shell.right + 0.5).length,
    says: text.textContent, whole: box.width > 0 && range.getBoundingClientRect().width <= box.width + 0.5 && box.right <= group.right + 0.5 };
});
const menuHolds = async () => {
  await page.locator(".cv-more > summary").click();
  await settle();
  const got = await st(() => {
    const menu = document.querySelector(".cv-more .cv-dropdown-menu");
    const r = menu.getBoundingClientRect();
    return { names: [...menu.querySelectorAll("button")].map((b) => b.dataset.more ?? b.textContent.trim()), inside: r.left >= 0 && r.right <= innerWidth + 0.5 && r.bottom <= innerHeight + 0.5 };
  });
  await page.keyboard.press("Escape");
  await settle();
  return got;
};
// The steps of the interface's size are of ten; STEP=10 walks them all.
const STEP = Number(process.env.STEP ?? 15);
let edits = 0;
for (const [w, h] of [[900, 600], [1024, 700], [1280, 800], [1440, 900], [1920, 1080]]) {
  const bad = [];
  let folded = 0;
  for (let percent = 50; percent <= 200; percent += STEP) {
    await size(w, h, percent / 100);
    for (const running of [false, true]) {
      await st(({ running, n }) => {
        window.__cvStore.setState({ session: running ? { id: "s", state: "running", startedAt: Date.now() } : { id: null, state: "stopped", startedAt: null } });
        window.__cvStore.getState().updateMeta({ description: `Edit ${n}` });
      }, { running, n: ++edits });
      await page.waitForTimeout(60);
      const unsaved = await bar();
      await settle();
      const saved = await bar();
      const at = `${percent} %${running ? " running" : ""}`;
      for (const got of [unsaved, saved]) {
        if (!got.whole) bad.push(`${at}: "${got.says}" is cut (${got.fit})`);
        if (got.over.length) bad.push(`${at}: ${got.over.join("; ")} (${got.fit})`);
        if (got.out) bad.push(`${at}: ${got.out} outside the window (${got.fit})`);
        const unseen = Object.entries(got.controls).filter(([, x]) => x === false).map(([k]) => k);
        if (unseen.length) bad.push(`${at}: ${unseen.join(", ")} covered or outside (${got.fit})`);
      }
      const away = Object.entries(saved.controls).filter(([, x]) => x === null).map(([k]) => k);
      if (away.length === 0) continue;
      folded += 1;
      if (away.includes("more") || away.includes("save") || away.includes("start")) bad.push(`${at}: ${away.join(", ")} nowhere (${saved.fit})`);
      else {
        const menu = await menuHolds();
        const lost = away.filter((k) => !menu.names.includes(k));
        if (lost.length || !menu.inside) bad.push(`${at}: ${lost.join(", ")} not in More, inside ${menu.inside} (${saved.fit})`);
      }
    }
    if (SHOTS && percent % 50 === 0) await page.screenshot({ path: `${SHOTS}/bar-${w}-${percent}.png` });
  }
  check(`${w}x${h}: from 50 to 200 % every control of the top bar is in sight or in More, and the save state is whole`, bad.length === 0, bad.slice(0, 8).join(" | "));
  if (w === 900) check("…where some did go into More", folded > 0, String(folded));
}

// What went into More does there what it did on the bar.
await st(() => window.__cvStore.setState({ session: { id: null, state: "stopped", startedAt: null } }));
await size(900, 600, 2);
{
  const fromMore = async (what) => { await page.locator(".cv-more > summary").click(); await settle(); await page.locator(`.cv-more [data-more="${what}"]`).click(); await settle(); };
  await st(() => window.__cvStore.getState().addPage());
  await settle();
  const pages = () => st(() => window.__cvStore.getState().doc.pages.length);
  const two = await pages();
  await fromMore("undo");
  const undone = await pages();
  await fromMore("redo");
  check("Undo and Redo work from More", two === 2 && undone === 1 && (await pages()) === 2, `${two} ${undone} ${await pages()}`);
  await fromMore("undo");
  await fromMore("export");
  const menu = await st(() => { const m = document.querySelector(".cv-export[open] > .cv-dropdown-menu")?.getBoundingClientRect(); return m ? { left: m.left, right: m.right, bottom: m.bottom, w: innerWidth, h: innerHeight } : null; });
  check("Export opens its menu, inside the window", menu !== null && menu.left >= 0 && menu.right <= menu.w && menu.bottom <= menu.h, JSON.stringify(menu));
  await page.keyboard.press("Escape");
  await settle();
  check("…and Escape gives the keyboard back to More", await st(() => document.activeElement?.closest(".cv-more") !== null));
  await fromMore("help");
  check("Help opens", (await page.locator(".cv-help-screen, [data-region=\"help-screen\"]").count()) > 0 || (await st(() => window.__cvStore.getState().helpOpen)));
  await st(() => window.__cvStore.getState().setHelpOpen(false));
  await settle();
}

// ------------------------------------------------------ the strip's menus
for (const [w, h, scale] of [[1024, 700, 1.4], [900, 600, 1.3], [1280, 800, 2], [1024, 700, 1]]) {
  await size(w, h, scale);
  const out = [];
  const count = await page.locator(".cv-canvas-tools details > summary").count();
  for (let i = 0; i < count; i++) {
    const summary = page.locator(".cv-canvas-tools details > summary").nth(i);
    if (!(await summary.isVisible())) continue;
    await summary.click();
    await settle();
    const got = await st(() => {
      const m = document.querySelector(".cv-canvas-tools details[open] > .cv-dropdown-menu");
      const r = m?.getBoundingClientRect();
      return r ? { name: m.previousElementSibling.getAttribute("aria-label") ?? m.previousElementSibling.textContent.trim(), left: Math.round(r.left), right: Math.round(r.right), bottom: Math.round(r.bottom), wide: m.scrollWidth > m.clientWidth + 1 } : null;
    });
    if (got && (got.left < 0 || got.right > w || got.bottom > h)) out.push(JSON.stringify(got));
    await page.keyboard.press("Escape");
    await settle();
  }
  check(`${w}x${h}, size ${scale}: every menu of the strip opens inside the window`, count > 4 && out.length === 0, out.join(" "));
}

// ----------------------------------------------- glyphs and the drawing
const glyphs = {};
const drawing = {};
for (const scale of [0.5, 1, 2]) {
  await size(1600, 1000, scale);
  glyphs[scale] = await st(() => Object.fromEntries([['save', '[data-region="save"]'], ['fit', '[data-region="fit-view"]'], ['ask', '.cv-ask-ai'], ['dock', '.cv-panel-tools .cv-icon-btn, .cv-panel .cv-icon-btn']]
    .map(([k, sel]) => { const b = [...document.querySelectorAll(sel)].find((x) => x.getBoundingClientRect().width > 0); const g = b?.querySelector("svg"); const rem = parseFloat(getComputedStyle(document.documentElement).fontSize); return [k, g ? Math.round((g.getBoundingClientRect().width / rem) * 100) / 100 : null]; })));
  // At one zoom: what is drawn depends on that, and is meant to.
  await page.locator(".cv-zoom-menu > summary").click();
  await page.locator('.cv-zoom-menu button', { hasText: /^100/ }).first().click();
  await settle();
  drawing[scale] = await st(() => [...document.querySelectorAll(".react-flow__viewport *")]
    .filter((el) => el instanceof HTMLElement && !el.closest(".react-flow__handle") && (el.childElementCount === 0 || el.matches(".cv-edge-label")) && el.offsetWidth > 0)
    .map((el) => `${String(el.className).split(" ")[0]}:${el.textContent.slice(0, 12)} ${el.offsetWidth}x${el.offsetHeight}`));
  const icons = await st(() => [...document.querySelectorAll(".react-flow__viewport .cv-chrome-icon")].map((g) => Math.round(g.getBoundingClientRect().width)));
  drawing[scale].push(`icons ${icons.join(",")}`);
}
check("a button's glyph takes the same share of it at 50, 100 and 200 %", JSON.stringify(glyphs[0.5]) === JSON.stringify(glyphs[1]) && JSON.stringify(glyphs[1]) === JSON.stringify(glyphs[2]) && Object.values(glyphs[1]).every((x) => x > 0.9), JSON.stringify(glyphs));
for (const scale of [0.5, 2]) {
  const differs = drawing[scale].filter((x, i) => x !== drawing[1][i]);
  check(`the drawing is the same at ${scale * 100} % as at 100 %`, drawing[1].length > 10 && drawing[scale].length === drawing[1].length && differs.length === 0, `${drawing[1].length} ${drawing[scale].length} ${differs.slice(0, 6).join(" | ")} not ${drawing[1].filter((x, i) => x !== drawing[scale][i]).slice(0, 6).join(" | ")}`);
}

// ------------------------------------------------- the register's search
for (const [w, h, scale] of [[1024, 700, 1.2], [1024, 700, 1.4], [900, 600, 1.3], [1280, 800, 1]]) {
  await size(w, h, scale);
  await page.locator(".cv-nav-item", { hasText: /^Addresses$/ }).click();
  await settle();
  const got = await st(() => {
    const rem = parseFloat(getComputedStyle(document.documentElement).fontSize);
    const bar = document.querySelector(".cv-ipam-bar").getBoundingClientRect();
    const field = document.querySelector(".cv-ipam-filter").getBoundingClientRect();
    return { rem, field: Math.round((field.width / rem) * 10) / 10, out: [...document.querySelectorAll(".cv-ipam-bar > *")].filter((x) => x.getBoundingClientRect().right > Math.min(bar.right, innerWidth) + 0.5).map((x) => x.className) };
  });
  check(`${w}x${h}, size ${scale}: the register's search can be read as it is typed, and nothing runs out beside it`, got.field >= 15 && got.out.length === 0, JSON.stringify(got));
  await page.locator(".cv-nav-item", { hasText: /^Diagram$/ }).click();
  await settle();
}

await browser.close();
if (failures) { console.log(`\n${failures} failed`); process.exit(1); }
console.log("\nall passed");
