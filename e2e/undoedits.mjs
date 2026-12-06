// Undo takes back one thing: what was typed into a field, a name changed
// on the canvas, something done from a menu, a check added. Each used to
// take no step of its own, and one Ctrl+Z took them all back together with
// whatever came before.
//
//     npm run dev            # in another terminal
//     node e2e/undoedits.mjs
import { chromium, settle as idle } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const canvas = { gridEnabled: false, snapEnabled: false, minimap: false, nodeStyle: "glyph" };
const dev = (id, label, x, y, address) => ({ id, type: "device", position: { x, y }, width: 76, height: 76,
  data: { label, deviceType: "access-switch", tags: [], addresses: [{ id: `${id}-a`, label: "Management", address, isPrimary: true }], locked: false, maintenance: false, showDetails: true } });
const project = {
  meta: { id: "undo", name: "Undo", customer: "", site: "", createdAt: NOW, updatedAt: NOW },
  document: { activePageId: "p1", probes: [], pages: [{ id: "p1", name: "Core", canvas,
    nodes: [dev("a", "SW-A", 0, 0, "192.0.2.1"), dev("b", "SW-B", 300, 0, "192.0.2.2"), dev("c", "SW-C", 150, 260, "192.0.2.3")],
    edges: [{ id: "e1", source: "a", target: "b", sourceHandle: "r", targetHandle: "l", type: "live",
      data: { sourcePortLabel: "", targetPortLabel: "", label: "", direction: "none", enabled: true, maintenance: false, pathType: "straight", healthRule: { type: "manual" } } }] }] },
};

const browser = await chromium.launch();
const page = await (await browser.newContext({ viewport: { width: 1500, height: 950 } })).newPage();
await page.addInitScript(({ p }) => {
  let next = 1;
  window.__saves = 0;
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__TAURI_INTERNALS__ = {
    transformCallback() { return next++; },
    invoke(cmd) {
      if (cmd === "plugin:event|listen") return Promise.resolve(next++);
      const meta = { id: p.meta.id, name: p.meta.name, customer: "", site: "", ticket: "", engineer: "", description: "", created_at: p.meta.createdAt, updated_at: p.meta.updatedAt, archived: false };
      if (cmd === "list_projects") return Promise.resolve([meta]);
      if (cmd === "load_project") return Promise.resolve({ meta, document_version: 1, document: p.document });
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1", welcomeSeen: "1" });
      if (cmd === "vault_status") return Promise.resolve({ exists: true, unlocked: true, credentials: 0, minimumPassphrase: 12 });
      if (cmd === "save_project") { window.__saves += 1; return Promise.resolve(null); }
      if (cmd === "describe_subnet") return Promise.resolve(null);
      return Promise.resolve([]);
    },
  };
}, { p: project });
page.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));
await page.goto(URL, { waitUntil: "networkidle" });
await idle(page);
await page.locator(".cv-project-open").first().click();
await idle(page);

const st = (fn, arg) => page.evaluate(fn, arg);
const settle = () => idle(page);
const devices = () => st(() => window.__cvStore.getState().doc.pages[0].nodes.map((n) => n.id).sort().join(","));
const where = (id) => st((id) => { const n = window.__cvStore.getState().doc.pages[0].nodes.find((x) => x.id === id); return n ? `${Math.round(n.position.x)},${Math.round(n.position.y)}` : "gone"; }, id);
const selected = () => st(() => window.__cvStore.getState().doc.pages[0].nodes.filter((n) => n.selected).map((n) => n.id).sort().join(","));
const named = (label) => page.locator(".react-flow__node", { hasText: label }).first();
const rail = (label) => page.locator(".cv-nav-item", { hasText: new RegExp(`^${label}$`) });
// The keyboard on nothing in particular: where it is after a click on a
// part of the screen that is not a control.
const offEverything = () => st(() => { if (document.activeElement instanceof HTMLElement) document.activeElement.blur(); });


const insp = page.locator(".cv-inspector");
const tab = (name) => insp.locator('.cv-inspector-tabs button[role="tab"]', { hasText: new RegExp(`^${name}$`) });
const fieldOf = (label, kind = "input") => insp.locator(".cv-field", { hasText: new RegExp(`^${label}`) }).locator(kind).first();
const dataOf = (id) => st((id) => { const n = window.__cvStore.getState().doc.pages[0].nodes.find((x) => x.id === id); return n ? { label: n.data.label, vendor: n.data.vendor ?? "", notes: n.data.notes ?? "", locked: Boolean(n.data.locked) } : null; }, id);
const steps = () => st(() => window.__cvStore.getState().past.length);
const probes = () => st(() => window.__cvStore.getState().doc.probes.map((p) => p.name).join(","));
// Off the fields, so the key is the diagram's and not the field's own undo.
const undo = async () => { await offEverything(); await page.mouse.click(700, 500).catch(() => {}); await offEverything(); await page.keyboard.press("Control+z"); await settle(); };

// A device moved: something with a step of its own, to be left alone by
// every undo that follows.
const from = await where("c");
{
  const b = await page.locator('.react-flow__node[data-id="c"]').boundingBox();
  await page.mouse.move(b.x + b.width / 2, b.y + b.height / 2);
  await page.mouse.down();
  await page.mouse.move(b.x + b.width / 2 + 90, b.y + b.height / 2 + 40, { steps: 8 });
  await page.mouse.up();
  await settle();
}
const moved = await where("c");
check("(the fixture: a device dragged, one step taken)", moved !== from && (await steps()) === 1, `${from} -> ${moved}, ${await steps()} step(s)`);

// ------------------------------------------------ typed into the inspector
await named("SW-A").click();
await settle();
await tab("Identity").click();
await settle();
await fieldOf("Vendor").click();
await page.keyboard.type("Fabrikam", { delay: 30 });
await settle();
check("a field typed into is one step, not one a key", (await dataOf("a")).vendor === "Fabrikam" && (await steps()) === 2, `${JSON.stringify(await dataOf("a"))}, ${await steps()} step(s)`);
await tab("Notes").click();
await settle();
await fieldOf("Notes", "textarea").click();
await page.keyboard.type("spare PSU in the cupboard", { delay: 15 });
await settle();
check("and another field is another step", (await dataOf("a")).notes === "spare PSU in the cupboard" && (await steps()) === 3, `${await steps()} step(s)`);
await undo();
{
  const d = await dataOf("a");
  check("one undo takes back the last thing typed", d.notes === "", JSON.stringify(d));
  check("and nothing typed before it", d.vendor === "Fabrikam", JSON.stringify(d));
  check("nor the move before that", (await where("c")) === moved, `${moved} -> ${await where("c")}`);
}
await undo();
check("the next undo takes back the field before", (await dataOf("a")).vendor === "" && (await where("c")) === moved, JSON.stringify(await dataOf("a")));
await page.keyboard.press("Control+y");
await page.keyboard.press("Control+y");
await settle();
check("and redo brings both back", (await dataOf("a")).vendor === "Fabrikam" && (await dataOf("a")).notes === "spare PSU in the cupboard", JSON.stringify(await dataOf("a")));

// --------------------------------------------------- renamed on the canvas
{
  const label = page.locator('.react-flow__node[data-id="b"] .cv-glyph-label, .react-flow__node[data-id="b"] .cv-node-label').first();
  await label.dblclick();
  await settle();
  await page.keyboard.press("Control+a");
  await page.keyboard.type("DIST-B");
  await page.keyboard.press("Enter");
  await settle();
  const before = await steps();
  check("(a device renamed on the canvas)", (await dataOf("b")).label === "DIST-B", JSON.stringify(await dataOf("b")));
  await undo();
  check("one undo takes back the name, and only the name", (await dataOf("b")).label === "SW-B" && (await dataOf("a")).notes === "spare PSU in the cupboard" && (await steps()) === before - 1, `${JSON.stringify(await dataOf("b"))} ${await steps()}/${before}`);
}

// ------------------------------------------------------- done from a menu
{
  await named("SW-A").click({ button: "right" });
  await settle();
  await page.locator(".cv-menu button", { hasText: /^Lock$/ }).click();
  await settle();
  check("(a device locked from its menu)", (await dataOf("a")).locked === true);
  await undo();
  const d = await dataOf("a");
  check("one undo takes back the lock, and only the lock", d.locked === false && d.vendor === "Fabrikam" && d.notes === "spare PSU in the cupboard", JSON.stringify(d));
}

// ------------------------------------------------------------ a check added
{
  await named("SW-A").click();
  await settle();
  await tab("Checks").click();
  await settle();
  const had = await probes();
  await insp.locator("button", { hasText: /^Add probe$/ }).click();
  await settle();
  const withNew = await probes();
  await undo();
  check("one undo takes back a check that was added, and only that", withNew !== had && (await probes()) === had && (await dataOf("a")).vendor === "Fabrikam", `${had} -> ${withNew} -> ${await probes()}`);
}

await browser.close();
console.log(failures ? `\n${failures} check(s) failed` : "\nall checks passed");
process.exit(failures ? 1 : 0);
