// Arranging a diagram, driven through the real app (Phase 1.2): stacking
// order, lasso selection, grid snap and link
// connection points, the automatic layouts and links
// routed round devices, styled label text and multi-line text
// boxes.
// Invented names only.
//
//     npm run dev            # in another terminal
//     node e2e/arrange.mjs
import { chromium, settle } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const box = (id, label, x, y, type = "rectangle") => ({
  id, type: "device", position: { x, y }, width: 168, height: 92,
  data: { label, deviceType: type, tags: [], addresses: [], locked: false, maintenance: false, showDetails: false },
});
export const project = {
  meta: { id: "arrange", name: "Arrange", customer: "", site: "", ticket: "", engineer: "", description: "",
    createdAt: NOW, updatedAt: NOW, archived: false },
  documentVersion: 1,
  document: {
    nodes: [box("a", "BOX-A", 0, 0), box("b", "BOX-B", 40, 30), box("c", "BOX-C", 80, 60),
      box("d", "BOX-D", 500, 0), box("e", "BOX-E", 800, 0), box("f", "BOX-F", 500, 300)],
    edges: [{
      id: "df", source: "d", target: "f", sourceHandle: "b", targetHandle: "t", type: "live",
      data: { sourcePortLabel: "", targetPortLabel: "", label: "", pathType: "straight", direction: "none", width: 2,
        color: "#2fbf6b", enabled: true, maintenance: false, healthRule: { type: "manual", manualStatus: "unknown" } },
    }],
    probes: [], canvas: {},
  },
};

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1500, height: 950 } });
// A device's inspector is tabbed; the control a check wants is under
// its tab, and the choice holds across selections.
const inspectorTab = async (name) => {
  const tab = page.locator('.cv-inspector-tabs button[role="tab"]', { hasText: new RegExp(`^${name}$`) });
  if (await tab.count()) { await tab.click(); await settle(page); }
};
await page.addInitScript(({ p }) => {
  let next = 1;
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__TAURI_INTERNALS__ = {
    transformCallback() { return next++; },
    invoke(cmd) {
      if (cmd === "plugin:event|listen") return Promise.resolve(next++);
      const meta = { id: p.meta.id, name: p.meta.name, customer: "", site: "", ticket: "", engineer: "",
        description: "", created_at: p.meta.createdAt, updated_at: p.meta.updatedAt, archived: false };
      if (cmd === "list_projects") return Promise.resolve([meta]);
      if (cmd === "load_project") return Promise.resolve({ meta, document_version: p.documentVersion, document: p.document });
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1", welcomeSeen: "1" });
      return Promise.resolve([]);
    },
  };
}, { p: project });
page.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));

await page.goto(URL, { waitUntil: "networkidle" });
await settle(page);
await page.locator(".cv-project-open").first().click();
await settle(page);

const st = (fn, arg) => page.evaluate(fn, arg);
const order = () => st(() => window.__cvStore.getState().doc.pages[0].nodes.map((n) => n.id).filter((id) => "abc".includes(id)).join(""));
const selectOnly = (...ids) => st((ids) => {
  const s = window.__cvStore.getState();
  s.onNodesChange(s.doc.pages[0].nodes.map((n) => ({ type: "select", id: n.id, selected: ids.includes(n.id) })));
}, ids);
const zOf = (id) => page.locator(`.react-flow__node[data-id="${id}"]`).evaluate((el) => Number(getComputedStyle(el).zIndex));
const blur = () => page.evaluate(() => document.activeElement?.blur());

// ------------------------------------------------------------- stacking
check("the boxes start stacked a, b, c", (await order()) === "abc", await order());
await selectOnly("a");
await blur();
await page.keyboard.press("Control+Shift+BracketRight");
await settle(page);
check("Ctrl+Shift+] brings the selection to the front", (await order()) === "bca", await order());
check("and it is drawn over the others", (await zOf("a")) > (await zOf("c")) && (await zOf("a")) > (await zOf("b")),
  `${await zOf("a")} vs ${await zOf("b")}, ${await zOf("c")}`);
await page.keyboard.press("Control+z");
await settle(page);
check("one undo puts it back", (await order()) === "abc", await order());

await selectOnly("c");
await page.keyboard.press("Control+Shift+BracketLeft");
await settle(page);
check("Ctrl+Shift+[ sends it to the back", (await order()) === "cab", await order());
// Still selected, as it is when the order is changed: the change has to be
// seen without clicking away first.
check("and it is drawn under the others while it is still selected", (await zOf("c")) < (await zOf("a")) && (await zOf("c")) < (await zOf("b")),
  `${await zOf("c")} vs ${await zOf("a")}, ${await zOf("b")}`);
await page.keyboard.press("Control+BracketRight");
await settle(page);
check("Ctrl+] brings it one step forward", (await order()) === "acb", await order());
await page.keyboard.press("Control+BracketLeft");
await settle(page);
check("Ctrl+[ sends it one step back", (await order()) === "cab", await order());

await selectOnly("a", "b");
await page.keyboard.press("Control+Shift+BracketLeft");
await settle(page);
check("a selection moves as a block, in its own order", (await order()) === "abc", await order());

// The menu, on one object that is not selected.
await selectOnly();
const at = await page.locator('.react-flow__node[data-id="a"]').boundingBox();
await page.mouse.click(at.x + 10, at.y + 10, { button: "right" });
await settle(page);
const front = page.locator(".cv-menu button", { hasText: "Bring to front" });
check("the object menu offers Bring to front", (await front.count()) === 1);
if (await front.count()) {
  await front.click();
  await settle(page);
  check("which brings just that object to the front", (await order()) === "bca", await order());
}

// ------------------------------------------------------------- lasso
{
  await page.keyboard.press("Escape");
  await selectOnly();
  await page.keyboard.press("f");
  await settle(page);
  const centre = async (id) => {
    const r = await page.locator(`.react-flow__node[data-id="${id}"]`).boundingBox();
    return { x: r.x + r.width / 2, y: r.y + r.height / 2 };
  };
  const selected = () => st(() => window.__cvStore.getState().doc.pages[0].nodes.filter((n) => n.selected).map((n) => n.id).sort().join(""));
  /** Draws a closed outline through the given screen points with Alt held. */
  const lassoThrough = async (points, shift = false) => {
    await page.keyboard.down("Alt");
    if (shift) await page.keyboard.down("Shift");
    await page.mouse.move(points[0].x, points[0].y);
    await page.mouse.down();
    let sawBox = false;
    for (const p of [...points.slice(1), points[0]]) {
      await page.mouse.move(p.x, p.y, { steps: 8 });
      if ((await page.locator(".react-flow__selection").count()) > 0) sawBox = true;
    }
    const drawn = await page.locator(".cv-lasso polygon").count();
    await page.mouse.up();
    if (shift) await page.keyboard.up("Shift");
    await page.keyboard.up("Alt");
    await settle(page);
    return { sawBox, drawn };
  };
  const d = await centre("d");
  const f = await centre("f");
  const e = await centre("e");
  // Round d and f — a tall loop to their left side and back — missing e.
  const pad = 70;
  const loop = [
    { x: d.x - pad, y: d.y - pad }, { x: d.x + pad, y: d.y - pad }, { x: f.x + pad, y: f.y + pad }, { x: f.x - pad, y: f.y + pad },
  ];
  const first = await lassoThrough(loop);
  check("Alt+drag draws a lasso outline", first.drawn === 1);
  check("and no rectangular selection box", !first.sawBox);
  check("the lasso selects exactly what it goes round", (await selected()) === "df", await selected());
  await lassoThrough([{ x: e.x - pad, y: e.y - pad }, { x: e.x + pad, y: e.y - pad }, { x: e.x + pad, y: e.y + pad }, { x: e.x - pad, y: e.y + pad }], true);
  check("Alt+Shift adds to the selection", (await selected()) === "def", await selected());
  const pane = await page.locator(".react-flow__pane").boundingBox();
  const empty = { x: pane.x + pane.width - 150, y: pane.y + pane.height - 250 };
  await lassoThrough([empty, { x: empty.x + 40, y: empty.y }, { x: empty.x + 40, y: empty.y + 40 }]);
  check("a lasso round nothing clears the selection", (await selected()) === "", await selected());
}

// ------------------------------------------------------------- grid snap
{
  await page.keyboard.press("Escape");
  await selectOnly();
  await page.keyboard.press("f");
  await settle(page);
  // The toggle moved from the top bar to the canvas's own toolbar.
  const toggle = page.locator('.cv-canvas-tools [data-region="snap-toggle"]');
  const snapOn = async () => (await toggle.getAttribute("aria-pressed")) === "true";
  check("the toolbar always shows whether grid snap is on", (await toggle.count()) === 1 && !(await snapOn()),
    (await toggle.count()) ? await toggle.innerText() : "missing");
  await page.keyboard.press("Control+Shift+G");
  await settle(page);
  check("Ctrl+Shift+G turns it on for the project",
    (await snapOn()) && (await st(() => window.__cvStore.getState().doc.gridSnap)) === true,
    await toggle.innerText());
  const posOf = (id) => st((i) => window.__cvStore.getState().doc.pages[0].nodes.find((n) => n.id === i).position, id);
  /** Drags a box by an awkward screen offset, well clear of the others. */
  const dragBy = async (id, dx, dy, alt = false) => {
    const r = await page.locator(`.react-flow__node[data-id="${id}"]`).boundingBox();
    if (alt) await page.keyboard.down("Alt");
    await page.mouse.move(r.x + r.width / 2, r.y + r.height / 2);
    await page.mouse.down();
    await page.mouse.move(r.x + r.width / 2 + dx, r.y + r.height / 2 + dy, { steps: 12 });
    await page.mouse.up();
    if (alt) await page.keyboard.up("Alt");
    await settle(page);
    return posOf(id);
  };
  const onGrid = (p) => Math.abs(p.x % 12) < 0.001 && Math.abs(p.y % 12) < 0.001;
  const snapped = await dragBy("e", 37, 113);
  check("a dragged box lands on the grid", onGrid(snapped), JSON.stringify(snapped));
  // That guides win over the grid is the rule in src/lib/gridSnap.ts, tested
  // there: a drag precise to a unit or two is a test of the pointer, not of it.
  const altered = await dragBy("e", 29, 41, true);
  check("holding Alt drops it off the grid for that drag", !onGrid(altered), JSON.stringify(altered));
  await toggle.click();
  await settle(page);
  check("the toolbar button turns it off", !(await snapOn()));
  const free = await dragBy("e", 31, 23);
  check("with grid snap off, a box lands where it is dropped", !onGrid(free), JSON.stringify(free));
}

// ------------------------------------------------------------- connection points
{
  await page.keyboard.press("Escape");
  await selectOnly();
  await page.keyboard.press("f");
  await settle(page);
  const edgeData = () => st(() => window.__cvStore.getState().doc.pages[0].edges.find((e) => e.id === "df"));
  const boxOf = (id) => page.locator(`.react-flow__node[data-id="${id}"]`).boundingBox();
  /** Drags the link's target end to a screen point, reporting whether a snap
   *  ring showed on the way. */
  const dragTargetEnd = async (to) => {
    await st(() => window.__cvStore.getState().onEdgesChange([{ type: "select", id: "df", selected: true }]));
    await settle(page);
    const handle = page.locator(".cv-edge-endpoint").nth(1);
    const h = await handle.boundingBox();
    await page.mouse.move(h.x + h.width / 2, h.y + h.height / 2);
    await page.mouse.down();
    await page.mouse.move(to.x, to.y, { steps: 14 });
    const ring = await page.locator(".cv-connection-snap").count();
    await page.mouse.up();
    await settle(page);
    return ring;
  };
  const f = await boxOf("f");
  // Near f's bottom-middle point, a few pixels off it.
  const ring = await dragTargetEnd({ x: f.x + f.width / 2 + 4, y: f.y + f.height - 3 });
  check("dragging a link end near a connection point shows where it will snap", ring === 1, `${ring}`);
  let ed = await edgeData();
  check("and it lands exactly on that point", ed.target === "f" && ed.data.targetAnchor?.x === 0.5 && ed.data.targetAnchor?.y === 1,
    JSON.stringify({ target: ed.target, anchor: ed.data.targetAnchor }));
  // Onto the middle of another device.
  const e = await boxOf("e");
  await dragTargetEnd({ x: e.x + e.width / 2 + 3, y: e.y + e.height / 2 - 2 });
  ed = await edgeData();
  check("dropped on another device's centre point, the link moves there, at its centre",
    ed.target === "e" && ed.data.targetAnchor?.x === 0.5 && ed.data.targetAnchor?.y === 0.5,
    JSON.stringify({ target: ed.target, anchor: ed.data.targetAnchor }));
  // Somewhere on e's outline between points: no snap, it slides as before. Close
  // in, where the points are well apart on screen — zoomed out, ten pixels of
  // tolerance covers a whole side, which is as it should be.
  await selectOnly("e");
  await page.mouse.move(5, 5);
  await page.keyboard.press("Shift+F");
  await settle(page);
  await selectOnly();
  const e2 = await boxOf("e");
  const ring2 = await dragTargetEnd({ x: e2.x + e2.width * 0.62, y: e2.y + 1 });
  ed = await edgeData();
  check("away from every point there is no snap, and the end slides round the outline",
    ring2 === 0 && ed.target === "e" && ed.data.targetAnchor?.y === 0 && Math.abs(ed.data.targetAnchor.x - 0.62) < 0.05,
    JSON.stringify({ ring2, anchor: ed.data.targetAnchor }));
}

// ------------------------------------------------------------- layouts
{
  await page.keyboard.press("Escape");
  await selectOnly();
  await page.keyboard.press("f");
  await settle(page);
  const positions = () => st(() => Object.fromEntries(window.__cvStore.getState().doc.pages[0].nodes.map((n) => [n.id, n.position])));
  // The layouts are in the strip, behind the chevron beside Arrange by layer.
  const menu = async (label) => {
    await page.locator('[data-region="layout-menu"]').click();
    await settle(page);
    const item = page.locator(".cv-layout-menu .cv-dropdown-menu button", { hasText: label });
    const found = (await item.count()) > 0 && (await item.first().isVisible());
    if (found) await item.first().click();
    else await page.locator('[data-region="layout-menu"]').click();
    await settle(page);
    return found;
  };
  // And no longer in the canvas's right-click menu, which keeps to what is
  // under the pointer.
  {
    const bare = await page.evaluate(() => {
      const r = document.querySelector(".react-flow__pane").getBoundingClientRect();
      for (let y = r.top + 40; y < r.bottom - 40; y += 30)
        for (let x = r.left + 40; x < r.right - 40; x += 30)
          if (document.elementFromPoint(x, y)?.classList.contains("react-flow__pane")) return { x, y };
      return null;
    });
    await page.mouse.click(bare.x, bare.y, { button: "right" });
    await settle(page);
    const items = await page.locator(".cv-menu button").allInnerTexts();
    check("the canvas menu opens", items.length > 0, JSON.stringify(items));
    check("and lists no layout or colouring: those are in the strip",
      !items.some((x) => /^(Lay out|Tidy the layout|Arrange by layer|Colour devices by)/.test(x)), JSON.stringify(items));
    // Nor the grid or the overview box a second time: the strip's Grid menu
    // and overview button are the one control each.
    check("and no grid or overview switch: those are in the strip too",
      !items.some((x) => /^(Show grid|Hide grid|Show the overview box|Hide the overview box)/.test(x.trim())), JSON.stringify(items));
    check("the strip has the Grid menu and the overview button",
      (await page.locator('[data-region="grid-menu"]').count()) === 1 && (await page.locator('[data-region="overview-toggle"]').count()) === 1);
    await page.keyboard.press("Escape");
    await settle(page);
  }
  // Lock one box, which every layout must leave where it is.
  await st(() => window.__cvStore.getState().updateNodeData("c", { locked: true }));
  for (const [label, name] of [["Lay out as hub and spoke", "hub and spoke"], ["Lay out as a mesh", "force-directed"]]) {
    const before = await positions();
    const offered = await menu(label);
    check(`the strip's layout menu offers the ${name} layout`, offered);
    const after = await positions();
    const movedIds = Object.keys(after).filter((id) => after[id].x !== before[id].x || after[id].y !== before[id].y);
    check(`the ${name} layout moves the page's devices`, movedIds.length >= 3, movedIds.join(","));
    check(`and leaves the locked one where it is`, !movedIds.includes("c"), movedIds.join(","));
    await page.keyboard.press("Control+z");
    await settle(page);
    check(`one undo puts every device back`, JSON.stringify(await positions()) === JSON.stringify(before));
  }
  // On a selection, only the selection moves.
  await selectOnly("d", "e", "f");
  const before = await positions();
  await menu("Lay out as hub and spoke");
  const after = await positions();
  const movedIds = Object.keys(after).filter((id) => after[id].x !== before[id].x || after[id].y !== before[id].y);
  check("with a selection, only the selection is laid out",
    movedIds.length > 0 && movedIds.every((id) => ["d", "e", "f"].includes(id)), movedIds.join(","));
}

// ------------------------------------------------------------- routing round devices
{
  await page.keyboard.press("Escape");
  await selectOnly();
  // d above f with box a squarely between them, and the link d→f set to route
  // round devices.
  await st(() => {
    const s = window.__cvStore.getState();
    s.updateNodeData("c", { locked: false });
    const d = s.doc;
    const place = { d: { x: 900, y: 0 }, f: { x: 900, y: 460 }, a: { x: 860, y: 220 }, e: { x: 1400, y: 0 } };
    window.__cvStore.setState({
      doc: { ...d, pages: d.pages.map((p, i) => (i === 0 ? {
        ...p,
        nodes: p.nodes.map((n) => (place[n.id] ? { ...n, position: place[n.id] } : n)),
        edges: p.edges.map((e) => (e.id === "df" ? { ...e, source: "d", target: "f", data: { ...e.data, targetAnchor: undefined, sourceAnchor: undefined, pinnedSides: undefined, pathType: "avoid" } } : e)),
      } : p)) },
    });
  });
  await page.keyboard.press("f");
  await settle(page);
  const drawn = await page.locator('.react-flow__edge[data-id="df"] .react-flow__edge-path').first().getAttribute("d");
  const pts = [];
  for (const m of (drawn ?? "").matchAll(/([ML])\s*(-?[\d.]+)[ ,](-?[\d.]+)/g)) pts.push({ x: +m[2], y: +m[3] });
  const box = { x: 860, y: 220, w: 168, h: 92 };
  const cutsThrough = pts.slice(1).some((b, i) => {
    const a = pts[i];
    const x1 = Math.min(a.x, b.x), x2 = Math.max(a.x, b.x), y1 = Math.min(a.y, b.y), y2 = Math.max(a.y, b.y);
    return x2 > box.x && x1 < box.x + box.w && y2 > box.y && y1 < box.y + box.h;
  });
  check("a link set to route round devices is drawn", pts.length >= 3, drawn ?? "no path");
  check("and goes round the box standing between its ends", !cutsThrough, drawn ?? "");
  const option = page.locator(".cv-inspector select option", { hasText: "Around devices" });
  await st(() => window.__cvStore.getState().select(null, "df"));
  await settle(page);
  check("the link inspector offers Around devices as a path", (await option.count()) === 1);
}

// ------------------------------------------------------------- rich text
{
  await page.keyboard.press("Escape");
  await selectOnly();
  await st(() => window.__cvStore.getState().select("f", null));
  await settle(page);
  await inspectorTab("Identity");
  const nameSummary = page.locator(".cv-inspector details.cv-text-style summary", { hasText: "Name text" });
  check("the device inspector offers name text styling", (await nameSummary.count()) === 1);
  await nameSummary.click();
  const nameGroup = page.locator('.cv-inspector [role="group"][aria-label="Name text"]');
  const label = page.locator('.react-flow__node[data-id="f"] .cv-node-label');
  await nameGroup.locator('button[title="Bold"]').click();
  await nameGroup.locator('input[type="number"]').fill("20");
  await settle(page);
  const css = await label.evaluate((el) => ({ weight: getComputedStyle(el).fontWeight, size: getComputedStyle(el).fontSize }));
  check("bold and a size show on the device's name on the canvas", css.weight === "700" && css.size === "20px", JSON.stringify(css));
  const stored = await st(() => window.__cvStore.getState().doc.pages[0].nodes.find((n) => n.id === "f").data.labelStyle);
  check("and are kept on the device", stored?.bold === true && stored?.size === 20, JSON.stringify(stored));

  await st(() => {
    const s = window.__cvStore.getState();
    s.updateEdgeData("df", { label: "LINK-LABEL" });
    s.select(null, "df");
  });
  await settle(page);
  await page.locator(".cv-inspector details.cv-text-style summary", { hasText: /^Label text/ }).click();
  const labelGroup = page.locator('.cv-inspector [role="group"][aria-label="Label text"]');
  await labelGroup.locator('button[title="Italic"]').click();
  await settle(page);
  const centre = page.locator(".cv-edge-center", { hasText: "LINK-LABEL" });
  const style = (await centre.count()) ? await centre.evaluate((el) => getComputedStyle(el).fontStyle) : "missing";
  check("italic shows on the link's label", style === "italic", style);
  await labelGroup.locator('button[title="Italic"]').click();
  await settle(page);
  const cleared = await st(() => window.__cvStore.getState().doc.pages[0].edges.find((e) => e.id === "df").data.labelStyle);
  check("turning the last choice off clears the style entirely", cleared === undefined, JSON.stringify(cleared));
}

// ------------------------------------------------------------- text boxes
{
  await page.keyboard.press("Escape");
  await st(() => window.__cvStore.getState().select(null, null));
  await selectOnly();
  await settle(page);
  const before = await st(() => window.__cvStore.getState().doc.pages[0].nodes.map((n) => n.id));
  const bare = await page.evaluate(() => {
    const r = document.querySelector(".react-flow__pane").getBoundingClientRect();
    for (let y = r.top + 60; y < r.bottom - 60; y += 30)
      for (let x = r.left + 60; x < r.right - 260; x += 30)
        if (document.elementFromPoint(x, y)?.classList.contains("react-flow__pane")) return { x, y };
    return null;
  });
  await page.mouse.dblclick(bare.x, bare.y);
  await settle(page);
  const editor = page.locator("textarea.cv-inline-edit");
  check("double-clicking empty canvas opens a text box to type in", (await editor.count()) === 1);
  if (await editor.count()) {
    await editor.fill("");
    await page.keyboard.type("LINE ONE");
    await page.keyboard.press("Shift+Enter");
    await page.keyboard.type("LINE TWO");
    await page.keyboard.press("Enter");
    await settle(page);
    const made = await st((was) => window.__cvStore.getState().doc.pages[0].nodes.find((n) => !was.includes(n.id)), before);
    check("Shift+Enter starts a new line and Enter finishes", made?.data?.label === "LINE ONE\nLINE TWO", JSON.stringify(made?.data?.label));
    const rendered = page.locator(`.react-flow__node[data-id="${made?.id}"] .cv-node-label`);
    const lines = await rendered.evaluate((el) => {
      const range = document.createRange();
      range.selectNodeContents(el);
      return new Set([...range.getClientRects()].map((r) => Math.round(r.top))).size;
    });
    check("and the text box shows both lines", lines === 2, `${lines} line(s)`);
  }
}

// ------------------------------------------------------------- arrange by layer
//
// The layered arrangement is a button beside Fit. A device moved by hand
// after it stays where it was put through the next one, until unpinned.
{
  await page.keyboard.press("Escape");
  await selectOnly();
  await st(() => window.__cvStore.getState().updateNodeData("c", { locked: false }));
  const names = await page.locator('[data-region="canvas-tools"] .cv-strip-group').first().locator("button .cv-sr").allInnerTexts();
  check("Arrange by layer sits beside Fit at the head of the strip",
    names[0] === "Fit view" && names[1] === "Arrange by layer", JSON.stringify(names));
  const positions = () => st(() => Object.fromEntries(window.__cvStore.getState().doc.pages[0].nodes.map((n) => [n.id, n.position])));
  const message = () => page.locator(".cv-panel-message").innerText().catch(() => "");
  const placedBy = (id) => st((i) => window.__cvStore.getState().doc.pages[0].nodes.find((n) => n.id === i).data.placedBy, id);
  const before = await positions();
  await page.locator('[data-region="arrange-layers"]').click();
  await settle(page);
  const arranged = await positions();
  check("it arranges the page: the linked pair in two tiers, d above f", arranged.d.y < arranged.f.y, JSON.stringify(arranged));
  const movedIds = Object.keys(arranged).filter((id) => arranged[id].x !== before[id].x || arranged[id].y !== before[id].y);
  check("and moves the boxes", movedIds.length >= 3, movedIds.join(","));
  check("and says what it did", /^Arranged \d+ devices into \d+ layers/.test(await message()), await message());
  check("every box it placed is signed by the layout", (await placedBy("f")) === "layout" && (await placedBy("a")) === "layout");

  // Move one by hand, well clear of the rest.
  await page.keyboard.press("f");
  await settle(page);
  const r = await page.locator('.react-flow__node[data-id="f"]').boundingBox();
  await page.mouse.move(r.x + r.width / 2, r.y + r.height / 2);
  await page.mouse.down();
  await page.mouse.move(r.x + r.width / 2 + 140, r.y + r.height / 2 + 90, { steps: 12 });
  await page.mouse.up();
  await settle(page);
  const dropped = (await positions()).f;
  check("a box moved by hand after the arrangement is pinned", (await placedBy("f")) === "hand", String(await placedBy("f")));
  check("and the others are not", (await placedBy("a")) === "layout");

  await page.locator('[data-region="arrange-layers"]').click();
  await settle(page);
  const second = await positions();
  check("the next arrangement leaves it where it was put", second.f.x === dropped.x && second.f.y === dropped.y, JSON.stringify([dropped, second.f]));
  check("and says so", /1 device you moved by hand stayed put/.test(await message()), await message());

  // The Arrange menu releases the pin, and repeats no layout: those are one
  // list, behind the arrow beside Arrange by layer.
  await page.locator('[data-region="arrange-menu"]').click();
  await settle(page);
  const menu = page.locator(".cv-arrange-menu .cv-dropdown-menu");
  {
    const items = await menu.locator("button").allInnerTexts();
    check("the Arrange menu lists no layout a second time",
      !items.some((x) => /^(Lay out|Tidy the layout|Arrange by layer)/.test(x.trim())), JSON.stringify(items));
    check("and keeps unpinning, folding and lining up",
      items.some((x) => /^Unpin moved devices/.test(x.trim())) && items.some((x) => /^Expand everything/.test(x.trim())) && items.some((x) => /^Line up their left edges/.test(x.trim())), JSON.stringify(items));
  }
  const unpin = menu.locator('[data-region="unpin-moved"]');
  check("it offers Unpin moved devices, counting the one", /^Unpin moved devices \(1\)$/.test((await unpin.innerText()).trim()), await unpin.innerText());
  await unpin.click();
  await settle(page);
  check("unpinning says what it released", /^1 device unpinned/.test(await message()), await message());
  check("and the box is free again", (await placedBy("f")) === undefined);
  await page.locator('[data-region="arrange-layers"]').click();
  await settle(page);
  const third = await positions();
  check("so the next arrangement moves it", third.f.x !== dropped.x || third.f.y !== dropped.y, JSON.stringify([dropped, third.f]));
  check("back under its tier", third.d.y < third.f.y && Math.abs(third.f.y - arranged.f.y) < 1, JSON.stringify([arranged.f, third.f]));
  await page.locator('[data-region="arrange-menu"]').click();
  await settle(page);
  check("with nothing pinned, Unpin moved devices is greyed", await menu.locator('[data-region="unpin-moved"]').isDisabled());
  await page.keyboard.press("Escape");
}

// ------------------------------------------- a filled shape at the back
// A box drawn behind two devices and the link between them: at the back of
// the stack it is under the link too, and brought to the front it covers both.
{
  await st(() => {
    const s = window.__cvStore.getState();
    const node = (id, deviceType, x, y, w, h) => ({ id, type: "device", position: { x, y }, width: w, height: h,
      data: { label: id, deviceType, tags: [], addresses: [], locked: false, maintenance: false, showDetails: false } });
    s.addNode(node("zr", "router", 1300, 900, 96, 96));
    s.addNode(node("zs", "access-switch", 1700, 900, 96, 96));
    s.addNode(node("zbox", "rounded", 1200, 800, 700, 300));
    s.updateNodeData("zbox", { style: { background: "#e8e8e8" } });
    s.addEdge({ id: "zlink", source: "zr", target: "zs", sourceHandle: "r", targetHandle: "l", type: "live",
      data: { sourcePortLabel: "", targetPortLabel: "", label: "", pathType: "straight", direction: "none", width: 2,
        color: "#2fbf6b", enabled: true, maintenance: false, healthRule: { type: "manual", manualStatus: "unknown" } } });
  });
  await settle(page);
  const edgeZ = () => page.locator('.react-flow__edge[data-id="zlink"]').evaluate((el) => Number(getComputedStyle(el.closest("svg")).zIndex) || 0);
  const zs = async () => ({ box: await zOf("zbox"), link: await edgeZ(), router: await zOf("zr"), sw: await zOf("zs") });
  let z = await zs();
  check("a shape drawn last is over the devices and the link", z.box > z.link && z.box > z.router && z.box > z.sw, JSON.stringify(z));
  await selectOnly("zbox");
  await blur();
  await page.keyboard.press("Control+Shift+BracketLeft");
  await settle(page);
  z = await zs();
  check("sent to the back, it is under the link as well as the devices", z.box < z.link && z.link < z.router && z.link < z.sw, JSON.stringify(z));
  // On the light box the label is dark, with a halo of the box's colour — not the dark ground's light ink.
  const labelOf = (id) => page.locator(`.react-flow__node[data-id="${id}"] .cv-glyph-label`).evaluate((el) => {
    const cs = getComputedStyle(el);
    const [r, g, b] = cs.color.match(/[\d.]+/g).map(Number);
    // The halo is an outline under the letters, or shadows where the engine cannot order one.
    const halo = parseFloat(cs.webkitTextStrokeWidth) > 0 ? cs.webkitTextStrokeColor : cs.textShadow;
    return { light: (r + g + b) / 3 > 128, halo: halo.includes("232, 232, 232") };
  });
  const onBox = await labelOf("zr");
  check("a device on a light box is labelled in dark ink with the box's colour as its halo", !onBox.light && onBox.halo, JSON.stringify(onBox));
  const offBox = await page.locator('.cv-glyph-label').evaluateAll((els) => els.length);
  check("and there is a label to read", offBox >= 2, String(offBox));
  await page.keyboard.press("Control+Shift+BracketRight");
  await settle(page);
  const covered = await labelOf("zr");
  check("under the box again, the label goes back to the ground's ink", covered.light && !covered.halo, JSON.stringify(covered));
  // A device stands on the page, so the halo behind its name is the page's
  // colour: the desk's, on the page, is a glow of the wrong colour round
  // every label.
  const haloOnPage = await page.evaluate(() => {
    const probe = (v) => { const e = document.createElement("i"); e.style.color = `var(${v})`; document.querySelector(".cv-canvas").appendChild(e); const c = getComputedStyle(e).color; e.remove(); return c.replace(/^rgb\(|\)$/g, ""); };
    const cs = getComputedStyle(document.querySelector('.react-flow__node[data-id="zr"] .cv-glyph-label'));
    const shadow = parseFloat(cs.webkitTextStrokeWidth) > 0 ? cs.webkitTextStrokeColor : cs.textShadow;
    return { shadow: shadow.slice(0, 60), page: probe("--page"), desk: probe("--desk") };
  });
  check("a device's label is haloed in the page's colour, not the desk's",
    haloOnPage.shadow.includes(haloOnPage.page) && !haloOnPage.shadow.includes(haloOnPage.desk), JSON.stringify(haloOnPage));
  z = await zs();
  check("and brought to the front it covers them again", z.box > z.link && z.box > z.router && z.box > z.sw, JSON.stringify(z));
  await page.keyboard.press("Control+Shift+BracketLeft");
  await settle(page);
}

// ------------------------------------------- a box round the selection
// Two devices selected, one menu item: a box that holds both, with room for
// their names, under them and under the link between them — one undo step.
{
  await st(() => {
    const s = window.__cvStore.getState();
    const node = (id, x, y) => ({ id, type: "device", position: { x, y }, width: 96, height: 96,
      data: { label: id, deviceType: "router", tags: [], addresses: [], locked: false, maintenance: false, showDetails: false } });
    s.addNode(node("gb1", 2400, 1500));
    s.addNode(node("gb2", 2800, 1700));
    s.addEdge({ id: "gblink", source: "gb1", target: "gb2", sourceHandle: "r", targetHandle: "l", type: "live",
      data: { sourcePortLabel: "", targetPortLabel: "", label: "", pathType: "straight", direction: "none", width: 2,
        color: "#2fbf6b", enabled: true, maintenance: false, healthRule: { type: "manual", manualStatus: "unknown" } } });
    window.__cvStore.setState((state) => ({ doc: { ...state.doc, pages: state.doc.pages.map((pg) => pg.id === state.doc.activePageId
      ? { ...pg, nodes: pg.nodes.map((n) => ({ ...n, selected: n.id === "gb1" || n.id === "gb2" })) } : pg) } }));
  });
  await settle(page);
  await page.locator(".react-flow__pane").focus().catch(() => {});
  await page.keyboard.press("Shift+F");
  await settle(page);
  const before = await st(() => { const s = window.__cvStore.getState(); return s.doc.pages.find((pg) => pg.id === s.doc.activePageId).nodes.map((n) => n.id); });
  const gb = await page.locator('.react-flow__node[data-id="gb1"]').boundingBox();
  let boxedByMenu = false;
  if (gb && gb.x > 0 && gb.y > 0 && gb.x < 1500 && gb.y < 850) {
    await page.mouse.click(gb.x + gb.width / 2, gb.y + gb.height / 2, { button: "right" });
    await settle(page);
    const item = page.locator(".cv-menu button", { hasText: "Box around the selection" });
    boxedByMenu = (await item.count()) === 1;
    if (boxedByMenu) await item.click();
    await settle(page);
  }
  check("the menu on a selection offers a box around it", boxedByMenu, JSON.stringify(gb));
  const after = await st(() => {
    const s = window.__cvStore.getState();
    const nodes = s.doc.pages.find((pg) => pg.id === s.doc.activePageId).nodes;
    const by = (id) => nodes.find((n) => n.id === id);
    const box = nodes[0];
    const z = (sel) => Number(getComputedStyle(document.querySelector(sel)).zIndex) || 0;
    const link = document.querySelector('.react-flow__edge[data-id="gblink"]');
    return { ids: nodes.map((n) => n.id), box: { type: box.data.deviceType, x: box.position.x, y: box.position.y, w: box.width, h: box.height, label: box.data.label },
      a: by("gb1").position, b: by("gb2").position,
      zBox: z(`.react-flow__node[data-id="${box.id}"]`), zDev: z('.react-flow__node[data-id="gb1"]'),
      zLink: Number(getComputedStyle(link.closest("svg") ?? link).zIndex) || 0 };
  });
  check("one box is added, first in the stack", after.ids.length === before.length + 1 && !before.includes(after.ids[0]) && after.box.type === "rounded", JSON.stringify(after.ids.slice(0, 3)));
  check("it holds both devices with room for their names",
    after.box.x < after.a.x && after.box.y < after.a.y && after.box.x + after.box.w > after.b.x + 96 && after.box.y + after.box.h > after.b.y + 96 + 40, JSON.stringify(after.box));
  check("it is drawn under the devices and under the link", after.zBox < after.zLink && after.zLink < after.zDev, JSON.stringify({ box: after.zBox, link: after.zLink, dev: after.zDev }));
  await page.keyboard.press("Control+z");
  await settle(page);
  const undone = await st(() => { const s = window.__cvStore.getState(); return s.doc.pages.find((pg) => pg.id === s.doc.activePageId).nodes.map((n) => n.id); });
  check("and one undo takes it away again", undone.length === before.length && undone.every((id, i) => id === before[i]), JSON.stringify(undone.slice(0, 3)));
}

await browser.close();
console.log(failures === 0 ? "\nall checks passed" : `\n${failures} check(s) failed`);
process.exit(failures === 0 ? 0 : 1);
