// Ask AI docked to the right is a column of the window: the top bar, the
// strip above the diagram, the inspector, a dock tab on either side, the
// drawer and the full screens are laid out in what it leaves, and nothing
// of them is under it. In a window too narrow for that it floats, and the
// button that docks it says why it is off. Folding a side panel in the
// narrow layout such a column brings leaves no empty column behind. On
// paper there is the diagram alone. The last day of a trial is said in the
// top bar with the least room it has.
// Stubbed backend. Invented names only.
//
//     npm run dev            # in another terminal
//     node e2e/askdocked.mjs
import { chromium, settle, webkit } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const SHOTS = process.env.SHOTS ?? null;
const NOW = 1756000000000;

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const device = (id, label, x, y, address) => ({
  id, type: "device", position: { x, y }, width: 76, height: 76,
  data: { label, deviceType: "access-switch", tags: [], addresses: [{ id: `${id}-a`, label: "Discovered", address, isPrimary: true }], locked: false, maintenance: false, showDetails: true },
});
const project = {
  meta: { id: "docked", name: "Harbour distribution centre", customer: "Example Customer", site: "Example site", ticket: "CHG-0001", engineer: "", description: "", createdAt: NOW, updatedAt: NOW, archived: false },
  documentVersion: 1,
  document: {
    nodes: [device("n1", "CORE-SW1", 0, 0, "192.0.2.10"), device("n2", "ACCESS-SW7", 0, 300, "192.0.2.11")],
    edges: [{ id: "e1", source: "n1", target: "n2", type: "live", data: { enabled: true } }],
    probes: [], canvas: {},
  },
};

// ENGINE=webkit: the engine the application's window is on a Mac and on Linux.
const browser = await (process.env.ENGINE === "webkit" ? webkit : chromium).launch();
const page = await browser.newPage({ viewport: { width: 1600, height: 1000 } });
const setUp = ({ p, lastDay }) => {
  let next = 1;
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__TAURI_INTERNALS__ = {
    transformCallback() { return next++; },
    invoke(cmd) {
      if (cmd === "plugin:event|listen") return Promise.resolve(next++);
      const meta = { id: p.meta.id, name: p.meta.name, customer: p.meta.customer, site: p.meta.site, ticket: p.meta.ticket, engineer: "", description: "", created_at: p.meta.createdAt, updated_at: p.meta.updatedAt, archived: false };
      if (cmd === "list_projects") return Promise.resolve([meta]);
      if (cmd === "load_project") return Promise.resolve({ meta, document_version: p.documentVersion, document: p.document });
      if (cmd === "save_project") return Promise.resolve(null);
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1" });
      if (cmd === "vault_status") return Promise.resolve({ exists: true, unlocked: true, credentials: 0, minimumPassphrase: 12 });
      // The bar as a new install has it: the trial's days and the workspace's sign.
      if (cmd === "licence_status") return Promise.resolve({ state: "trial", daysLeft: lastDay ? 1 : 14, endsMs: Date.now() + 14 * 86400000, viewOnly: false });
      if (cmd === "list_workspaces") return Promise.resolve({ workspaces: [{ id: "general", name: "General", projects: 1, settings: { aiLocalOnly: false, mcpBridge: false } }], projects: {}, last: "general" });
      if (cmd === "get_workspace_settings") return Promise.resolve({ aiLocalOnly: false, mcpBridge: false });
      if (cmd === "ai_chat_history") return Promise.resolve({ rows: [], session: { inputTokens: 0, outputTokens: 0 }, running: false, notes: [], streaming: "", waiting: null });
      return Promise.resolve([]);
    },
  };
};
await page.addInitScript(setUp, { p: project });
page.on("pageerror", (e) => { failures++; console.log("PAGE EXCEPTION:", String(e).slice(0, 300)); });
await page.goto(URL, { waitUntil: "networkidle" });
await settle(page);
await page.locator(".cv-project-open").first().click();
await settle(page);
const st = (fn, arg) => page.evaluate(fn, arg);

/** Whether each piece of the window ends where the chat begins, and every
 *  control of the furniture answers a click at its middle. */
const survey = () => page.evaluate(() => {
  const chat = document.querySelector(".cv-ai-chat");
  const c = chat?.getBoundingClientRect();
  const name = (el) => `${el.className?.toString().trim().split(/\s+/)[0]} "${(el.getAttribute("aria-label") ?? el.getAttribute("title") ?? el.textContent ?? "").trim().replace(/\s+/g, " ").slice(0, 24)}"`;
  const under = [];
  for (const sel of [".cv-topbar", ".cv-canvas-tools", ".cv-inspector", ".cv-panel", ".cv-canvas", ".cv-screen", ".cv-drawer", ".cv-foot"]) {
    for (const el of document.querySelectorAll(sel)) {
      const r = el.getBoundingClientRect();
      if (r.width && r.height && c && r.right > c.left + 0.75) under.push(`${sel} to ${Math.round(r.right)}`);
    }
  }
  const covered = [];
  let seen = 0;
  for (const el of document.querySelectorAll(".cv-topbar button, .cv-topbar summary, .cv-canvas-tools > * button, .cv-canvas-tools summary, .cv-panel-tools button, .cv-rail, .cv-inspector-actions button")) {
    const r = el.getBoundingClientRect();
    if (!r.width || !r.height || !el.checkVisibility({ visibilityProperty: true })) continue;
    if (el.closest("details:not([open])") && el.tagName !== "SUMMARY") continue;
    seen++;
    const x = r.left + r.width / 2, y = r.top + r.height / 2;
    const top = document.elementFromPoint(x, y);
    if (!top || !(top === el || el.contains(top) || top.contains(el))) covered.push(`${name(el)} under ${top ? name(top) : "the window's edge"}`);
  }
  const canvas = document.querySelector(".cv-canvas")?.getBoundingClientRect();
  const left = document.querySelector(".cv-topbar-left").getBoundingClientRect().right;
  const save = document.querySelector(".cv-topbar .cv-save-text");
  const whole = document.createRange();
  whole.selectNodeContents(save);
  const bar = { short: Math.round((whole.getBoundingClientRect().width - save.getBoundingClientRect().width) * 1000) / 1000, verbs: document.querySelector(".cv-topbar .cv-doc-verbs").getBoundingClientRect().right <= left + 0.5, save: save.textContent, cut: save.scrollWidth > save.clientWidth + 1 || save.getBoundingClientRect().width < 20, fit: document.querySelector(".cv-topbar").dataset.fit ?? "whole" };
  return { bar, docked: chat?.classList.contains("is-docked") ?? false, chat: c ? { x: Math.round(c.left), r: Math.round(c.right), y: Math.round(c.top), b: Math.round(c.bottom), w: Math.round(c.width) } : null,
    under, covered, seen, canvas: canvas ? { w: Math.round(canvas.width), h: Math.round(canvas.height) } : null, scroll: document.documentElement.scrollWidth - innerWidth };
});

await st(() => window.__cvStore.getState().setAiChatOpen(true));
await settle(page);
const chat = page.locator('[data-region="ai-chat"]');
await chat.locator('[data-region="ai-chat-dock"]').click();
await settle(page);

for (const [w, h] of [[1600, 1000], [1440, 900], [1280, 800]]) {
  await page.setViewportSize({ width: w, height: h });
  for (const [what, set] of [
    ["the diagram alone", () => { const s = window.__cvStore.getState(); s.setPanelOpen(false); s.select(null, null); }],
    ["a device selected", () => { const s = window.__cvStore.getState(); s.setPanelOpen(false); s.select("n1", null); }],
    ["a dock tab below", () => { const s = window.__cvStore.getState(); s.select(null, null); s.requestPanelTab("objects"); }],
    ["a dock tab on the right", () => { const s = window.__cvStore.getState(); s.setDockPlacement("crawl", "right"); s.requestPanelTab("crawl"); }],
    ["the address register", () => { window.__cvStore.getState().setRegisterOpen(true); }],
  ]) {
    await st(set);
    await settle(page);
    const at = `${w}x${h}, ${what}`;
    const b = await survey();
    check(`${at}: the chat is a column at the window's right edge, as tall as the window`, b.docked && b.chat.r === w && b.chat.y === 0 && b.chat.b === h && b.chat.w >= 320, JSON.stringify(b.chat));
    check(`${at}: nothing of the window reaches under it`, b.under.length === 0 && b.scroll <= 0, b.under.join(", "));
    check(`${at}: every control of the window's frame answers where it is drawn`, b.seen > 10 && b.covered.length === 0, `${b.seen} looked at; ${b.covered.slice(0, 5).join(", ")}`);
    check(`${at}: the save state is read in full, with Save, Undo and Redo beside it`, b.bar.verbs && !b.bar.cut && b.bar.short <= 0.01 && /^(Saved|Unsaved)/.test(b.bar.save), JSON.stringify(b.bar));
    if (!/register/.test(what)) check(`${at}: the diagram keeps a width it can be used at`, b.canvas.w >= 300, JSON.stringify(b.canvas));
    if (SHOTS) await page.screenshot({ path: `${SHOTS}/docked-${w}-${what.replace(/\W+/g, "-")}.png` });
    await st(() => { const s = window.__cvStore.getState(); s.setRegisterOpen(false); s.setPanelOpen(false); });
  }
}

// On paper there is the diagram and nothing beside it: no chat, no rail,
// and no column where they were.
await page.setViewportSize({ width: 1600, height: 1000 });
await page.emulateMedia({ media: "print" });
await settle(page);
{
  const got = await st(() => {
    const canvas = document.querySelector(".cv-canvas").getBoundingClientRect();
    const drawn = [".cv-ai-chat", ".cv-ask-ai", ".cv-nav", ".cv-topbar", ".cv-canvas-tools", ".cv-page-tabs", ".cv-inspector", ".cv-palette", ".cv-panel", ".cv-rail", ".cv-foot"]
      .filter((sel) => [...document.querySelectorAll(sel)].some((el) => el.getClientRects().length));
    return { drawn, left: Math.round(canvas.left), right: Math.round(canvas.right), wide: innerWidth };
  });
  check("printed with the chat docked, the sheet has the diagram alone, over all of its width", got.drawn.length === 0 && got.left <= 1 && got.right >= got.wide - 1, JSON.stringify(got));
}
await page.emulateMedia({ media: "screen" });
await settle(page);

// The drawer opens against the chat's edge and not the window's.
await page.setViewportSize({ width: 1600, height: 1000 });
await st(() => { const s = window.__cvStore.getState(); s.select("n1", null); });
await settle(page);
await page.locator(".cv-open-drawer").click();
await settle(page);
{
  const b = await survey();
  check("the drawer stands beside the chat too", (await page.locator(".cv-drawer").count()) === 1 && b.under.length === 0, b.under.join(", "));
  await page.keyboard.press("Escape");
  await settle(page);
}

// Wider by its edge, down to what the rest of the window keeps.
{
  const box = await chat.boundingBox();
  await page.mouse.move(box.x + 3, 500);
  await page.mouse.down();
  await page.mouse.move(200, 500, { steps: 6 });
  await page.mouse.up();
  await settle(page);
  const b = await survey();
  check("dragged as wide as it goes, the rest of the window keeps its room", b.docked && b.chat.w > box.width && 1600 - b.chat.w >= 840 && b.under.length === 0 && b.covered.length === 0, JSON.stringify({ ...b, covered: b.covered.slice(0, 4) }));
}

// Too narrow for a column beside the work: it floats, and says so.
await page.setViewportSize({ width: 1024, height: 700 });
await settle(page);
{
  const b = await survey();
  const button = chat.locator('[data-region="ai-chat-dock"]');
  check("in a window with no room for it, it floats", !b.docked && b.chat.r < 1024 && b.chat.y > 0, JSON.stringify(b.chat));
  check("and the button that docks it is off and says why", (await button.isDisabled()) && /wider window/.test((await button.getAttribute("title")) ?? ""), await button.getAttribute("title"));
  check("the workspace takes the whole window again", (await page.evaluate(() => Math.round(document.querySelector(".cv-topbar").getBoundingClientRect().right))) === 1024);
}
await page.setViewportSize({ width: 1600, height: 1000 });
await settle(page);
check("in a wider one it is docked again without being asked", (await survey()).docked);

// Floating by choice, and closed, the window is whole.
await chat.locator('[data-region="ai-chat-dock"]').click();
await settle(page);
check("Float lets it go, and the window is whole", !(await survey()).docked && (await page.evaluate(() => Math.round(document.querySelector(".cv-topbar").getBoundingClientRect().right))) === 1600);
await chat.locator('[data-region="ai-chat-dock"]').click();
await settle(page);
await st(() => window.__cvStore.getState().setPresenting(true));
await settle(page);
check("presenting, the diagram is the whole window", await page.evaluate(() => { const r = document.querySelector(".cv-canvas").getBoundingClientRect(); return Math.round(r.width) === innerWidth && Math.round(r.height) === innerHeight; }));
await st(() => window.__cvStore.getState().setPresenting(false));
await settle(page);
await chat.locator('[data-region="ai-chat-collapse"]').click();
await settle(page);
check("closed, the window is whole", (await page.evaluate(() => Math.round(document.querySelector(".cv-topbar").getBoundingClientRect().right))) === 1600);

// The narrow layout, one side panel at a time: a panel folded by hand is
// gone and leaves no column behind.
await page.setViewportSize({ width: 1024, height: 700 });
const columns = () => page.evaluate(() => {
  const main = document.querySelector(".cv-main").getBoundingClientRect();
  const col = document.querySelector(".cv-canvas-col").getBoundingClientRect();
  const shown = (s) => { const r = document.querySelector(s).getBoundingClientRect(); return r.width > 0; };
  return { gap: Math.round(main.right - col.right), left: Math.round(col.left - main.left), palette: shown(".cv-palette"), inspector: shown(".cv-inspector") };
});
await st(() => { const s = window.__cvStore.getState(); s.select(null, null); s.setPaletteOpen(false); });
await settle(page);
{
  const c = await columns();
  check("narrow, with the shapes folded, the diagram has the whole width", !c.palette && !c.inspector && c.gap <= 1 && c.left <= 1, JSON.stringify(c));
}
await st(() => { const s = window.__cvStore.getState(); s.setPaletteOpen(true); s.select("n1", null); s.setInspectorOpen(false); });
await settle(page);
{
  const c = await columns();
  check("narrow, with a device selected and the details folded, the details are away and the diagram has their room", !c.inspector && c.gap <= 1, JSON.stringify(c));
}

// The last day of a trial is said however little room the bar has.
{
  const last = await browser.newPage({ viewport: { width: 1280, height: 800 } });
  await last.addInitScript(setUp, { p: project, lastDay: true });
  await last.goto(URL, { waitUntil: "networkidle" });
  await settle(last);
  await last.locator(".cv-project-open").first().click();
  await settle(last);
  await last.evaluate(() => { const s = window.__cvStore.getState(); s.setAiChatOpen(true); });
  await settle(last);
  await last.locator('[data-region="ai-chat"] [data-region="ai-chat-dock"]').click();
  for (const [what, running] of [["", false], [", checks running", true]]) {
    await last.evaluate((on) => window.__cvStore.setState({ session: on ? { id: "s", state: "running", startedAt: Date.now() } : { id: null, state: "stopped", startedAt: null } }), running);
    await settle(last);
    const got = await last.evaluate(() => {
      const bar = document.querySelector(".cv-topbar");
      const n = bar.querySelector(".cv-licence-notice");
      const r = n?.getBoundingClientRect();
      const at = r?.width ? document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2) : null;
      const left = bar.querySelector(".cv-topbar-left").getBoundingClientRect().right;
      return { docked: Boolean(document.querySelector(".cv-ai-chat.is-docked")), fit: bar.dataset.fit, says: at && n.contains(at) ? n.textContent : null, verbs: bar.querySelector(".cv-doc-verbs").getBoundingClientRect().right <= left + 0.5, save: ((el) => { const whole = document.createRange(); whole.selectNodeContents(el); return whole.getBoundingClientRect().width - el.getBoundingClientRect().width <= 0.5; })(bar.querySelector(".cv-save-text")) };
    });
    check(`1280x800 with the chat docked${what}: a trial's last day is said in the top bar, with the save state in full, Save, Undo and Redo`, got.docked && got.says === "Trial: 1 day" && got.verbs && got.save, JSON.stringify(got));
    if (SHOTS) await last.screenshot({ path: `${SHOTS}/last-day${running ? "-running" : ""}.png`, clip: { x: 0, y: 0, width: 1280, height: 60 } });
  }
  await last.close();
}

console.log(failures === 0 ? "\nall ok" : `\n${failures} failed`);
await browser.close();
process.exit(failures ? 1 : 0);
