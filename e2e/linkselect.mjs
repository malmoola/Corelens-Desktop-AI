// Several links selected at once: a selection box or a lasso catches the
// links it is drawn across, with no device in it; Ctrl+click adds one or
// takes it away; Delete, or the right-click menu, removes them together and
// one undo brings them back. And a cable written into the page several
// times, drawn as one line: the line is drawn selected when any link it
// stands for is chosen, from a list or as part of the selection.
//
//     npm run dev            # in another terminal
//     node e2e/linkselect.mjs
import { chromium, settle as idle } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = Date.now();

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const canvas = { gridEnabled: false, snapEnabled: false, minimap: false, nodeStyle: "glyph" };
const node = (id, x, y) => ({ id, type: "device", position: { x, y }, data: { label: id.toUpperCase(), deviceType: "access-switch", tags: [], addresses: [] } });
const link = (id, source, target) => ({ id, source, target, sourceHandle: "b", targetHandle: "t", type: "live",
  data: { sourcePortLabel: "", targetPortLabel: "", label: "", direction: "none", enabled: true, maintenance: false, pathType: "straight", healthRule: { type: "manual" } } });
const project = {
  meta: { id: "ls", name: "Links", customer: "", site: "", createdAt: NOW, updatedAt: NOW },
  document: { activePageId: "p1", probes: [], pages: [{ id: "p1", name: "Core", canvas,
    // Two columns: the links e1 and e2 run down them, far from any device
    // in the middle; e3 runs down a third, further right.
    nodes: [node("a", 0, 0), node("b", 260, 0), node("c", 0, 520), node("d", 260, 520), node("e", 620, 0), node("f", 620, 520)],
    edges: [link("e1", "a", "c"), link("e2", "b", "d"), link("e3", "e", "f")] }] },
};

const browser = await chromium.launch();
const page = await (await browser.newContext({ viewport: { width: 1500, height: 950 } })).newPage();
await page.addInitScript(({ p }) => {
  const callbacks = {};
  let next = 1;
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__TAURI_INTERNALS__ = {
    transformCallback(cb) { const id = next++; callbacks[id] = cb; return id; },
    invoke(cmd) {
      if (cmd === "plugin:event|listen") return Promise.resolve(next++);
      const meta = { id: p.meta.id, name: p.meta.name, customer: "", site: "", ticket: "", engineer: "", description: "", created_at: p.meta.createdAt, updated_at: p.meta.updatedAt, archived: false };
      if (cmd === "list_projects") return Promise.resolve([meta]);
      if (cmd === "load_project") return Promise.resolve({ meta, document_version: 1, document: p.document });
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1", welcomeSeen: "1" });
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
await idle(page);

const st = (fn, arg) => page.evaluate(fn, arg);
const settle = () => idle(page);
const chosen = () => st(() => {
  const pg = window.__cvStore.getState().doc.pages[0];
  return { links: pg.edges.filter((e) => e.selected).map((e) => e.id).sort().join(","), devices: pg.nodes.filter((n) => n.selected).map((n) => n.id).sort().join(",") };
});
const links = () => st(() => window.__cvStore.getState().doc.pages[0].edges.map((e) => e.id).sort().join(","));
const message = () => st(() => window.__cvStore.getState().statusMessage ?? "");
// A point of a link's line that is in the open, on screen.
const onLink = (id, at = 0.5) => st(({ id, at }) => {
  const path = document.querySelector(`.react-flow__edge[data-id="${id}"] path.react-flow__edge-path`);
  const p = path.getPointAtLength(path.getTotalLength() * at).matrixTransform(path.getScreenCTM());
  return { x: p.x, y: p.y };
}, { id, at });
const clear = async () => { await st(() => { const s = window.__cvStore.getState(); const pg = s.doc.pages[0]; s.onEdgesChange(pg.edges.filter((e) => e.selected).map((e) => ({ id: e.id, type: "select", selected: false }))); s.onNodesChange(pg.nodes.filter((n) => n.selected).map((n) => ({ id: n.id, type: "select", selected: false }))); s.select(null, null); }); await settle(); };

// ----------------------------------------------------- the selection box
const one = await onLink("e1"), two = await onLink("e2"), three = await onLink("e3");
check("(the fixture: the two links run side by side, a third further off)", two.x - one.x > 100 && three.x - two.x > 150, JSON.stringify([one, two, three]));
await page.mouse.move(one.x - 60, one.y - 40);
await page.mouse.down();
await page.mouse.move(one.x + 20, one.y, { steps: 4 });
await page.mouse.move(two.x + 60, two.y + 40, { steps: 6 });
await settle();
check("while the box is drawn, the links it crosses are marked", (await page.locator(".react-flow__edge.is-caught").count()) === 2, String(await page.locator(".react-flow__edge.is-caught").count()));
// Marked by the line's colour and a faint band round it, not by a filter:
// a shadow by filter on every link a box crosses was the box's slow frames.
const caughtLook = await page.evaluate(() => [...document.querySelectorAll(".react-flow__edge.is-caught path.react-flow__edge-path")].map((p) => {
  const cs = getComputedStyle(p);
  const band = getComputedStyle(p.parentElement.querySelector("path.react-flow__edge-interaction"));
  const plain = getComputedStyle(document.querySelector(".react-flow__edge:not(.is-caught) path.react-flow__edge-path"));
  return { filter: cs.filter, lit: cs.stroke !== plain.stroke, band: Number(band.strokeOpacity) > 0 && band.stroke === cs.stroke };
}));
check("each in the selection's colour with a faint band round it, and none by a filter", caughtLook.length === 2 && caughtLook.every((c) => c.filter === "none" && c.lit && c.band), JSON.stringify(caughtLook));
await page.mouse.up();
await settle();
const boxed = await chosen();
check("a box drawn across two links, with no device in it, selects the two", boxed.links === "e1,e2" && boxed.devices === "", JSON.stringify(boxed));
check("and the mark it drew with is gone", (await page.locator(".react-flow__edge.is-caught").count()) === 0);
check("the status line says how many, and how to remove them", /2 links selected/.test(await message()), await message());
await page.waitForTimeout(300);
check("and goes on saying it while they are selected", /2 links selected/.test(await message()), await message());
check("the details panel says so too", /2 links selected/.test(await page.locator(".cv-inspector").innerText()), (await page.locator(".cv-inspector").innerText()).slice(0, 80));
check("no link shows its edit handles while several are selected", (await page.locator(".cv-edge-endpoint").count()) === 0, String(await page.locator(".cv-edge-endpoint").count()));

await page.keyboard.press("Delete");
await settle();
check("Delete removes them together and leaves the rest", (await links()) === "e3", await links());
await page.keyboard.press("Control+z");
await settle();
check("and one undo brings them all back", (await links()) === "e1,e2,e3", await links());
await clear();
// With devices in the box as well, Delete takes those too, and both are said.
{
  const at = await page.locator('.react-flow__node[data-id="a"]').boundingBox(), to = await page.locator('.react-flow__node[data-id="b"]').boundingBox();
  const pane = await page.locator(".react-flow__pane").boundingBox();
  await page.mouse.move(at.x - 30, two.y);
  await page.mouse.down();
  await page.mouse.move(at.x, two.y - 30, { steps: 4 });
  await page.mouse.move(to.x + to.width + 40, Math.max(pane.y + 3, at.y - 12), { steps: 8 });
  await page.mouse.up();
  await settle();
  const both = await chosen();
  check("a box round two devices takes the links it crosses with them", both.links === "e1,e2" && both.devices === "a,b", JSON.stringify(both));
  check("and what is said names the devices and the links", /^2 devices and 2 links selected\./.test(await message()), await message());
  await clear();
}

// A device chosen after links were: the line is not about it.
await st(() => { const s = window.__cvStore.getState(); s.onEdgesChange(["e1", "e2"].map((id) => ({ type: "select", id, selected: true }))); s.sayOfDiagram("2 links selected. Delete removes them; one undo brings them back.", "selection"); });
await settle();
await page.locator('.react-flow__node[data-id="a"]').click();
await settle();
check("a device selected instead, the line no longer says the links are", !/links selected/.test(await message()), await message());
await clear();

// ------------------------------------------------------------ Ctrl+click
{
  const a = await onLink("e1"), b = await onLink("e2");
  await page.mouse.click(a.x, a.y);
  await settle();
  check("a click selects one link, and it shows its handles", (await chosen()).links === "e1" && (await page.locator(".cv-edge-endpoint").count()) >= 2, JSON.stringify(await chosen()));
  await page.keyboard.down("Control");
  await page.mouse.click(b.x, b.y);
  await page.keyboard.up("Control");
  await settle();
  check("Ctrl+click adds another", (await chosen()).links === "e1,e2", JSON.stringify(await chosen()));
  await page.keyboard.down("Control");
  await page.mouse.click(b.x, b.y);
  await page.keyboard.up("Control");
  await settle();
  check("and Ctrl+click on it again takes it away", (await chosen()).links === "e1", JSON.stringify(await chosen()));
  await page.keyboard.down("Control");
  await page.mouse.click(b.x, b.y);
  await page.keyboard.up("Control");
  await settle();

  // ------------------------------------------------- the right-click menu
  await page.mouse.click(b.x, b.y, { button: "right" });
  await settle();
  const item = page.locator(".cv-menu button", { hasText: "Delete 2 selected links" });
  check("a right-click on one of several offers to delete them all", (await item.count()) === 1, (await page.locator(".cv-menu").innerText().catch(() => "")).slice(0, 120));
  check("and they are still selected", (await chosen()).links === "e1,e2", JSON.stringify(await chosen()));
  await item.click().catch(() => {});
  await settle();
  check("which removes them", (await links()) === "e3", await links());
  await page.keyboard.press("Control+z");
  await settle();
  await clear();
}

// ------------------------------------------------------------- the lasso
{
  const m = await onLink("e3");
  const loop = [{ x: m.x - 50, y: m.y - 40 }, { x: m.x + 50, y: m.y - 40 }, { x: m.x + 50, y: m.y + 40 }, { x: m.x - 50, y: m.y + 40 }, { x: m.x - 50, y: m.y - 30 }];
  await page.keyboard.down("Alt");
  await page.mouse.move(loop[0].x, loop[0].y);
  await page.mouse.down();
  for (const p of loop.slice(1)) await page.mouse.move(p.x, p.y, { steps: 6 });
  await page.mouse.up();
  await page.keyboard.up("Alt");
  await settle();
  check("a lasso drawn across a link catches it", (await chosen()).links === "e3" && (await chosen()).devices === "", JSON.stringify(await chosen()));
}

// ------------------------------------------- the label's font and size for all
{
  await clear();
  await st(() => {
    const s = window.__cvStore.getState();
    s.updateEdgeData("e1", { label: "uplink", labelStyle: { bold: true } });
    s.updateEdgeData("e2", { label: "uplink", labelStyle: { font: "serif" } });
    s.onEdgesChange(["e1", "e2"].map((id) => ({ id, type: "select", selected: true })));
  });
  await settle();
  const style = (id) => st((id) => window.__cvStore.getState().doc.pages[0].edges.find((e) => e.id === id).data.labelStyle ?? null, id);
  const fontBox = page.getByLabel("Label font of every selected link");
  const sizeBox = page.getByLabel("Label text size of every selected link");
  check("several links selected offer the label's font and text size", (await fontBox.count()) === 1 && (await sizeBox.count()) === 1);
  check("a font the links disagree on reads as mixed", (await fontBox.inputValue()) === "__mixed", await fontBox.inputValue());
  const before = await st(() => window.__cvStore.getState().past.length);
  await fontBox.selectOption("mono");
  await settle();
  await sizeBox.fill("16");
  await sizeBox.press("Enter");
  await settle();
  const e1 = await style("e1"), e2 = await style("e2"), e3 = await style("e3");
  check("both take the font and the size, each keeping the rest of its own style, and the third is left alone",
    JSON.stringify(e1) === JSON.stringify({ bold: true, font: "mono", size: 16 }) && JSON.stringify(e2) === JSON.stringify({ font: "mono", size: 16 }) && e3 === null,
    JSON.stringify({ e1, e2, e3 }));
  check("and the fields now show the shared values", (await fontBox.inputValue()) === "mono" && (await sizeBox.inputValue()) === "16");
  check("each change is one step to undo for all of them", (await st(() => window.__cvStore.getState().past.length)) === before + 2);
  await st(() => window.__cvStore.getState().undo());
  await settle();
  check("one undo takes the size back from both", (await style("e1")).size === undefined && (await style("e2")).size === undefined && (await style("e2")).font === "mono");
  await st(() => window.__cvStore.getState().undo());
  await settle();
  check("and the next the font", JSON.stringify(await style("e1")) === JSON.stringify({ bold: true }) && JSON.stringify(await style("e2")) === JSON.stringify({ font: "serif" }));
}

// ------------------------------------- a cable written three times over
// Two more devices and the same two ports of them linked three times: one
// line is drawn, and the other two links are only in the lists of links.
{
  await clear();
  await st(({ nodes, edges }) => {
    const s = window.__cvStore.getState();
    s.onNodesChange(nodes.map((item) => ({ type: "add", item })));
    s.onEdgesChange(edges.map((item) => ({ type: "add", item })));
    s.requestFit();
  }, {
    nodes: [node("g", 980, 0), node("h", 980, 520)],
    edges: ["r1", "r2", "r3"].map((id) => { const l = link(id, "g", "h"); return { ...l, data: { ...l.data, sourcePortLabel: "Port 1", targetPortLabel: "Port 24" } }; }),
  });
  await settle();
  const line = () => st(() => {
    const paths = [...document.querySelectorAll('.react-flow__edge[data-id^="r"] path.react-flow__edge-path')];
    return { lines: paths.length, of: paths[0]?.closest(".react-flow__edge")?.getAttribute("data-id") ?? "", glow: document.querySelectorAll('.react-flow__edge[data-id^="r"] .cv-edge-glow').length > 0, width: parseFloat(paths[0]?.style.strokeWidth ?? "0") };
  });
  const plain = await line();
  check("the cable written three times is one line, not drawn selected", plain.lines === 1 && plain.of === "r1" && !plain.glow, JSON.stringify(plain));
  check("which says how many links it stands for", ((await page.locator(".cv-link-fold.is-same").innerText().catch(() => "")).trim()) === "3 links");
  // Chosen as a list of links chooses one: by its name alone.
  await st(() => window.__cvStore.getState().select(null, "r3"));
  await settle();
  const named = await line();
  check("a link of it chosen from a list, the line is drawn selected", named.lines === 1 && named.glow && named.width > plain.width, JSON.stringify(named));
  check("without the handles of the link it is drawn as, which is not the one chosen", (await page.locator(".cv-edge-endpoint").count()) === 0, String(await page.locator(".cv-edge-endpoint").count()));
  await clear();
  check("with nothing chosen it is plain again", !(await line()).glow, JSON.stringify(await line()));
  // And as part of the selection.
  await st(() => window.__cvStore.getState().onEdgesChange([{ id: "r2", type: "select", selected: true }]));
  await settle();
  check("a link of it in the selection, the line is drawn selected", (await line()).glow && (await chosen()).links === "r2", JSON.stringify([await line(), await chosen()]));
  await page.locator(".react-flow__pane").focus().catch(() => {});
  await st(() => window.__cvStore.getState().deleteSelected());
  await settle();
  const fewer = await line();
  check("deleted, that link goes and the line stays, plain, for the two left",
    (await links()) === "e1,e2,e3,r1,r3" && fewer.lines === 1 && !fewer.glow && ((await page.locator(".cv-link-fold.is-same").innerText().catch(() => "")).trim()) === "2 links",
    JSON.stringify([await links(), fewer]));
  // The line itself, clicked, is the link it is drawn as, with its handles.
  const on = await onLink("r1", 0.3);
  await page.mouse.click(on.x, on.y);
  await settle();
  check("the line clicked selects the link it is drawn as, with its handles", (await chosen()).links === "r1" && (await line()).glow && (await page.locator(".cv-edge-endpoint").count()) >= 2, JSON.stringify(await chosen()));
  // Another link chosen: the line of the cable is not drawn selected for it.
  await clear();
  await st(() => window.__cvStore.getState().select(null, "e3"));
  await settle();
  check("another link chosen from a list leaves the cable's line plain", !(await line()).glow, JSON.stringify(await line()));
}

// What says a link is selected: a band in the selection colour. A link
// nobody checks is grey, and one lit in its own colour looked unselected.
{
  await clear();
  const mark = (id) => st((id) => {
    const g = document.querySelector(`.react-flow__edge[data-id="${id}"]`);
    const band = g?.querySelector(".cv-edge-glow");
    const line = g?.querySelector("path.react-flow__edge-path");
    const probe = document.createElement("i");
    probe.style.color = "var(--canvas-accent)";
    g?.closest(".react-flow").append(probe);
    const accent = getComputedStyle(probe).color;
    probe.remove();
    const b = band && getComputedStyle(band);
    return { band: b?.stroke ?? null, wide: b ? parseFloat(b.strokeWidth) : 0, seen: b ? parseFloat(b.strokeOpacity) : 0, line: line ? getComputedStyle(line).stroke : null, accent };
  }, id);
  const before = await mark("e1");
  check("a link not selected has no band", before.band === null, JSON.stringify(before));
  await st(() => window.__cvStore.getState().onEdgesChange([{ id: "e1", type: "select", selected: true }]));
  await settle();
  const one = await mark("e1");
  check("one selected link has a band in the selection colour, not its own", one.band === one.accent && one.band !== one.line, JSON.stringify(one));
  check("wide and strong enough to see", one.wide >= 8 && one.seen >= 0.4, JSON.stringify(one));
  await clear();
}

await browser.close();
console.log(failures ? `\n${failures} check(s) failed` : "\nall checks passed");
process.exit(failures ? 1 : 0);
