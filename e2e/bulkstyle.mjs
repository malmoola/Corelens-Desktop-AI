// Size, text and style for a whole selection: twenty-three devices and a
// note selected together, resized, given a face and a size, styled from one
// of them with Copy style and Paste style, and every change taken back by one
// Undo. Stubbed backend.
import { chromium } from "playwright";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const device = (id, label, x, y, extra = {}) => ({
  id, type: "device", position: { x, y }, width: 176, height: 96,
  data: { label, deviceType: "access-switch", tags: [], addresses: [], locked: false, maintenance: false, showDetails: false, ...extra },
});

const nodes = [];
for (let i = 0; i < 23; i++) nodes.push(device(`d${i}`, `SW-${String(i + 1).padStart(2, "0")}`, (i % 6) * 240, Math.floor(i / 6) * 180, i === 22 ? { locked: true } : {}));
nodes.push({ id: "memo", type: "note", position: { x: 0, y: 800 }, width: 260, height: 160, data: { title: "Window", body: "Saturday", variant: "plain", fontSize: 13, locked: false } });

const project = {
  meta: { id: "bulkstyle", name: "Bulk style", customer: "", site: "", ticket: "", engineer: "", description: "", createdAt: NOW, updatedAt: NOW, archived: false },
  documentVersion: 1,
  document: {
    nodes,
    edges: [{ id: "e1", source: "d0", target: "d1", type: "live", data: { enabled: true } }],
    probes: [],
    canvas: { nodeStyle: "card" },
  },
};

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1500, height: 950 } });
await page.addInitScript(({ p }) => {
  localStorage.setItem("corelens.projects.v1", JSON.stringify({ [p.meta.id]: p }));
  localStorage.setItem("corelens.view.panelOpen", "1");
  let next = 1;
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__TAURI_INTERNALS__ = {
    transformCallback() { return next++; },
    invoke(cmd) {
      if (cmd === "plugin:event|listen") return Promise.resolve(next++);
      const meta = { id: p.meta.id, name: p.meta.name, customer: "", site: "", ticket: "", engineer: "", description: "", created_at: p.meta.createdAt, updated_at: p.meta.updatedAt, archived: false };
      if (cmd === "list_projects") return Promise.resolve([meta]);
      if (cmd === "load_project") return Promise.resolve({ meta, document_version: p.documentVersion, document: p.document });
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1" });
      return Promise.resolve([]);
    },
  };
}, { p: project });
page.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));
await page.goto(URL, { waitUntil: "networkidle" });
await page.locator(".cv-project-open").first().click();
await page.waitForTimeout(800);

const st = (fn, arg) => page.evaluate(fn, arg);
const insp = page.locator(".cv-inspector");
const nodesNow = () => st(() => window.__cvStore.getState().doc.pages[0].nodes.map((n) => ({ id: n.id, x: n.position.x, y: n.position.y, w: n.width, h: n.height, data: n.data })));
const statusLine = () => st(() => window.__cvStore.getState().statusMessage ?? "");
const steps = () => st(() => window.__cvStore.getState().past.length);
const selectAll = async () => {
  // A click on a device puts the keys on the diagram; Ctrl+A takes the rest.
  await page.locator('.react-flow__node[data-id="d2"]').click();
  await page.keyboard.press("Control+a");
  await page.waitForTimeout(300);
};

await selectAll();
check("the inspector shows the selection of 24", /24 selected/.test(await insp.locator(".cv-inspector-title").first().innerText()), await insp.locator(".cv-inspector-title").first().innerText());
const bulk = insp.locator('[data-region="bulk-style"]');
check("with a Size, Text and Style section", (await bulk.count()) === 1 && /Size[\s\S]*Text[\s\S]*Style/.test(await bulk.innerText()));
{
  // Before anything is done, the hint says what a lock will do, not that
  // something was already left alone, and that text and style still apply.
  const hint = await bulk.locator('[data-region="bulk-size-hint"]').innerText();
  check("the size hint says the locked shape keeps its size and place, ahead of any change", /1 locked shape keeps its size and place/.test(hint) && !/was left as it is/.test(hint), hint);
}

// ------------------------------------------------------------- size
const width = bulk.getByLabel("Width of every selected shape");
const height = bulk.getByLabel("Height of every selected shape");
check("a width the selection disagrees on reads as mixed", (await width.inputValue()) === "" && (await width.getAttribute("placeholder")) === "Mixed");
const before = await nodesNow();
const centre = (n) => [n.x + n.w / 2, n.y + n.h / 2];
const stepsBefore = await steps();
await width.fill("240");
await width.press("Enter");
await height.fill("120");
await height.press("Enter");
await page.waitForTimeout(300);
let after = await nodesNow();
const devs = after.filter((n) => n.id.startsWith("d") && n.id !== "d22");
check("every unlocked device is 240 by 120", devs.every((n) => n.w === 240 && n.h === 120), JSON.stringify(devs.slice(0, 2)));
check("the note too", after.find((n) => n.id === "memo").w === 240 && after.find((n) => n.id === "memo").h === 120);
check("each kept its centre", devs.every((n) => {
  const was = before.find((b) => b.id === n.id);
  const [a, b] = centre(n);
  const [c, d] = centre(was);
  return Math.abs(a - c) < 0.01 && Math.abs(b - d) < 0.01;
}));
check("the locked device kept its size", (() => { const l = after.find((n) => n.id === "d22"); const was = before.find((n) => n.id === "d22"); return l.w === was.w && l.h === was.h && l.x === was.x; })(), JSON.stringify([before.find((n) => n.id === "d22"), after.find((n) => n.id === "d22")].map((n) => [n.x, n.y, n.w, n.h])));
check("the status line says one locked shape was left alone", /1 locked shape was left as it is/.test(await statusLine()), await statusLine());
check("the canvas draws the new size", (await page.locator('.react-flow__node[data-id="d0"]').evaluate((el) => `${el.style.width} ${el.style.height}`)) === "240px 120px", await page.locator('.react-flow__node[data-id="d0"]').evaluate((el) => `${el.style.width} ${el.style.height}`));
check("width and height were two steps", (await steps()) - stepsBefore === 2, `${(await steps()) - stepsBefore}`);

await bulk.getByRole("button", { name: "Larger" }).click();
await page.waitForTimeout(200);
after = await nodesNow();
check("Larger makes every unlocked shape a step larger", after.filter((n) => n.id.startsWith("d") && n.id !== "d22").every((n) => n.w === 300 && n.h === 150), JSON.stringify(after[0]));

// ------------------------------------------------------------- text
const font = bulk.getByLabel("Font of every selected shape");
await font.selectOption("serif");
await page.waitForTimeout(200);
const size = bulk.getByLabel("Text size of every selected shape");
await size.fill("20");
await size.press("Enter");
await page.waitForTimeout(200);
after = await nodesNow();
check("every device's name is set in serif at 20", after.filter((n) => n.id.startsWith("d")).every((n) => n.data.labelStyle?.font === "serif" && n.data.labelStyle?.size === 20));
check("and the note's text", (() => { const m = after.find((n) => n.id === "memo").data; return m.font === "serif" && m.fontSize === 20; })());
const labelFont = await page.locator(".react-flow__node", { hasText: "SW-01" }).first().locator(".cv-node-label, .cv-glyph-label").first().evaluate((el) => getComputedStyle(el));
check("the canvas draws the name in the face and size chosen", /Times New Roman|Liberation Serif|serif/.test(labelFont.fontFamily) && labelFont.fontSize === "20px", `${labelFont.fontFamily} ${labelFont.fontSize}`);
check("the font now reads as one value", (await font.inputValue()) === "serif");
await bulk.getByLabel("Bold, every selected name").click();
await page.waitForTimeout(200);
after = await nodesNow();
check("Bold sets every device's name bold", after.filter((n) => n.id.startsWith("d")).every((n) => n.data.labelStyle?.bold === true));

// ------------------------------------------------------------- one undo each
await selectAll();
await page.keyboard.press("Control+z");
await page.waitForTimeout(200);
after = await nodesNow();
check("one undo takes bold off every name, and only that", after.filter((n) => n.id.startsWith("d")).every((n) => !n.data.labelStyle?.bold && n.data.labelStyle?.size === 20));
await page.keyboard.press("Control+z");
await page.keyboard.press("Control+z");
await page.waitForTimeout(200);
after = await nodesNow();
check("two more take back the size and the face", after.every((n) => !n.data.labelStyle && !n.data.font) && after.find((n) => n.id === "memo").data.fontSize === 13);
await page.keyboard.press("Control+z");
await page.waitForTimeout(200);
after = await nodesNow();
check("one more takes back Larger on all of them at once", after.filter((n) => n.id.startsWith("d") && n.id !== "d22").every((n) => n.w === 240 && n.h === 120));

// ------------------------------------------------------------- copy and paste style
await st(() => {
  const s = window.__cvStore.getState();
  s.selectNone();
});
await page.locator(".react-flow__node", { hasText: "SW-01" }).first().click();
await page.waitForTimeout(200);
await st(() => window.__cvStore.getState().styleNodesText(["d0"], { font: "mono", italic: true, color: "#aa0000" }));
await page.locator(".react-flow__node", { hasText: "SW-01" }).first().click({ button: "right" });
await page.locator(".cv-menu button", { hasText: /^Copy style$/ }).click();
check("Copy style says it was copied", /Style copied/.test(await statusLine()), await statusLine());
await selectAll();
const pasteSteps = await steps();
await page.locator(".react-flow__node", { hasText: "SW-05" }).first().click({ button: "right" });
await page.locator(".cv-menu button", { hasText: /^Paste style$/ }).click();
await page.waitForTimeout(200);
after = await nodesNow();
check("Paste style puts the name style on every selected device", after.filter((n) => n.id.startsWith("d")).every((n) => n.data.labelStyle?.font === "mono" && n.data.labelStyle?.italic && n.data.labelStyle?.color === "#aa0000"));
check("and the face and colour on the note", (() => { const m = after.find((n) => n.id === "memo").data; return m.font === "mono" && m.textColor === "#aa0000"; })());
check("as one step", (await steps()) - pasteSteps === 1, `${(await steps()) - pasteSteps}`);
await page.keyboard.press("Control+z");
await page.waitForTimeout(200);
after = await nodesNow();
check("one undo takes it off all of them", after.filter((n) => n.id !== "d0" && n.id.startsWith("d")).every((n) => !n.data.labelStyle));

// The inspector's own Paste style, size included.
await bulk.getByLabel("Size too").check();
await st(() => window.__cvStore.getState().resizeNodes(["d0"], { kind: "set", width: 200, height: 100 }));
await st(() => window.__cvStore.getState().copyStyle("d0"));
await bulk.getByRole("button", { name: "Paste style" }).click();
await page.waitForTimeout(200);
after = await nodesNow();
check("Paste style with Size too sizes every unlocked shape like the one copied", after.filter((n) => n.id.startsWith("d") && n.id !== "d22").every((n) => n.w === 200 && n.h === 100));
check("and says the locked one kept its size", /1 locked shape was left as it is/.test(await statusLine()), await statusLine());

// ------------------------------------------------------------- saved and read back
const saved = await st(() => JSON.stringify(window.__cvStore.getState().doc.pages[0].nodes.find((n) => n.id === "d3")));
check("what is saved carries the size and the style", /"width":200/.test(saved) && /"font":"mono"/.test(saved), saved.slice(0, 200));

await browser.close();
console.log(failures === 0 ? "\nall bulk style checks passed" : `\n${failures} bulk style check(s) failed`);
process.exit(failures === 0 ? 0 : 1);
