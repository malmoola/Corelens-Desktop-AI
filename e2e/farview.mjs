// A large page from far out, driven through the real app. What is held:
// a page of twelve hundred devices opens drawn on one canvas, its fans
// already folded, without an element for any device or link having been
// drawn on the way; the view pans and zooms there; a click selects the
// device under it and Ctrl+click another; a click on empty canvas lets go;
// a box selects what it touches and the links between; a device is dragged
// and one undo puts it back; a device in maintenance is drawn in that
// colour and a selected one ringed; a right-click on a device opens the
// device's menu; a double-click goes in, to elements, with the device
// selected, where one selected link glows by itself and many are each lit
// without a filter; zooming back out brings the far view back; Find points at a
// device far out; the overview is one canvas and a drag on it moves the
// view; fitting works with no elements to fit; and for the print job every
// device of the page is an element. A cable bent far from its two devices is
// drawn where its line crosses the window, on a page still drawn only where
// it is in sight. The overview can be switched off, and
// the page is then drawn as devices and links however far out. A page of
// three hundred devices is drawn as it always was, at every zoom.
// Invented names only.
//
//     npm run dev            # in another terminal
//     node e2e/farview.mjs
import { chromium, settle } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const SIZE = 76;
const device = (id, label, x, y, deviceType = "access-switch", more = {}) => ({
  id, type: "device", position: { x, y }, width: SIZE, height: SIZE,
  data: { label, deviceType, tags: [], addresses: [], locked: false, maintenance: false, showDetails: false, ...more },
});
const link = (id, source, target) => ({
  id, source, target, type: "live",
  data: { sourcePortLabel: "", targetPortLabel: "", label: "", pathType: "bezier", direction: "none", width: 2,
    color: "#2fbf6b", enabled: true, maintenance: false, healthRule: { type: "manual", manualStatus: "unknown" } },
});
const packageOf = (id, name, nodes, edges) => ({
  meta: { id, name, customer: "", site: "", ticket: "", engineer: "", description: "", createdAt: NOW, updatedAt: NOW, archived: false },
  documentVersion: 1,
  document: { nodes, edges, probes: [], canvas: { nodeStyle: "glyph" } },
});

/** A core, `sites` distribution switches in a row under it, `per` access
 *  switches under each, and `hosts` workstations under each of those. */
const estate = (sites, per, hosts) => {
  const nodes = [device("core", "CORE-1", (sites * per * 260) / 2, 0, "core-switch")];
  const edges = [];
  for (let s = 0; s < sites; s++) {
    const dx = s * per * 260 + (per * 260) / 2;
    nodes.push(device(`d${s}`, `DIST-${s + 1}`, dx, 600, "distribution-switch"));
    edges.push(link(`cd${s}`, "core", `d${s}`));
    for (let a = 0; a < per; a++) {
      const ax = s * per * 260 + a * 260;
      const sw = `d${s}a${a}`;
      nodes.push(device(sw, `ACC-${s + 1}-${a + 1}`, ax, 1400, "access-switch"));
      edges.push(link(`l-${sw}`, `d${s}`, sw));
      for (let h = 0; h < hosts; h++) {
        nodes.push(device(`${sw}h${h}`, `PC-${s + 1}-${a + 1}-${h + 1}`, ax + (h % 2) * 110 - 20, 1700 + Math.floor(h / 2) * 130, "workstation"));
        edges.push(link(`l-${sw}h${h}`, sw, `${sw}h${h}`));
      }
    }
  }
  return { nodes, edges };
};

const browser = await chromium.launch();
/** A page with one project behind a stubbed backend, opened. */
const open = async (p, settings = {}) => {
  const page = await browser.newPage({ viewport: { width: 1500, height: 950 } });
  await page.addInitScript(({ p, settings }) => {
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
        if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1", ...settings });
        return Promise.resolve([]);
      },
    };
    // The most device and link elements the page ever held at once.
    window.__most = { nodes: 0, edges: 0 };
    const nodes = document.getElementsByClassName("react-flow__node");
    const edges = document.getElementsByClassName("react-flow__edge");
    new MutationObserver(() => {
      if (nodes.length > window.__most.nodes) window.__most.nodes = nodes.length;
      if (edges.length > window.__most.edges) window.__most.edges = edges.length;
    }).observe(document, { subtree: true, childList: true });
  }, { p, settings });
  page.on("pageerror", (e) => { failures++; console.log("PAGE EXCEPTION:", String(e).slice(0, 300)); });
  await page.goto(URL, { waitUntil: "networkidle" });
  await settle(page);
  await page.locator(".cv-project-open").first().click();
  await page.waitForSelector('.react-flow__node, [data-region="far-view"][data-devices]');
  await settle(page);
  return page;
};

/** What the page is drawn as, and what of it is selected. */
const state = (page) => page.evaluate(() => {
  const far = document.querySelector('[data-region="far-view"]');
  const s = window.__cvStore.getState();
  const pg = s.doc.pages.find((p) => p.id === s.doc.activePageId);
  const vp = document.querySelector(".react-flow__viewport");
  const m = new DOMMatrixReadOnly(getComputedStyle(vp).transform);
  return {
    far: far ? { devices: Number(far.dataset.devices), links: Number(far.dataset.links), live: far.dataset.live === "true", paints: far.paints ?? 0 } : null,
    elements: document.getElementsByClassName("react-flow__node").length,
    edgeElements: document.getElementsByClassName("react-flow__edge").length,
    selected: pg.nodes.filter((n) => n.selected).map((n) => n.id),
    selectedLinks: pg.edges.filter((e) => e.selected).map((e) => e.id),
    inspected: s.selectedNodeId,
    folded: s.autoCollapsed.length,
    view: { x: m.e, y: m.f, zoom: m.a },
    most: window.__most,
  };
});
/** Where a device's middle is in the window. */
const pointOf = (page, id) => page.evaluate((id) => {
  const s = window.__cvStore.getState();
  const n = s.doc.pages.find((p) => p.id === s.doc.activePageId).nodes.find((x) => x.id === id);
  const box = document.querySelector(".react-flow").getBoundingClientRect();
  const m = new DOMMatrixReadOnly(getComputedStyle(document.querySelector(".react-flow__viewport")).transform);
  return { x: box.left + (n.position.x + 38) * m.a + m.e, y: box.top + (n.position.y + 38) * m.a + m.f, px: n.position.x, py: n.position.y };
}, id);
/** The colour the far view has painted at a point of the window. */
const inkAt = (page, x, y) => page.evaluate(({ x, y }) => {
  const el = document.querySelector('[data-region="far-view"]');
  const box = el.getBoundingClientRect();
  const k = el.width / box.width;
  const d = el.getContext("2d").getImageData(Math.round((x - box.left) * k), Math.round((y - box.top) * k), 1, 1).data;
  return { r: d[0], g: d[1], b: d[2], a: d[3] };
}, { x, y });
const near = (c, hex, by = 40) => {
  const n = parseInt(hex.slice(1), 16);
  return c.a > 100 && Math.abs(c.r - (n >> 16)) <= by && Math.abs(c.g - ((n >> 8) & 255)) <= by && Math.abs(c.b - (n & 255)) <= by;
};
const wheel = async (page, x, y, dy, times) => {
  await page.mouse.move(x, y);
  for (let i = 0; i < times; i++) { await page.mouse.wheel(0, dy); await page.waitForTimeout(16); }
  await settle(page);
};

// ------------------------------------------------- a large page, far out
{
  // 12 sites of 9 access switches with 10 workstations each: 1,201 devices.
  const { nodes, edges } = estate(12, 9, 10);
  nodes.find((n) => n.id === "d3a4").data.maintenance = true;
  const page = await open(packageOf("far-large", "Far large", nodes, edges));
  let s = await state(page);
  check("a large page opens drawn on one canvas", s.far !== null && s.far.live && s.elements === 0 && s.edgeElements === 0, JSON.stringify(s.far));
  check("no device or link was ever drawn as an element on the way", s.most.nodes === 0 && s.most.edges === 0, JSON.stringify(s.most));
  check("the fans were folded for the view it opened at", s.folded > 0 && s.far.devices === nodes.length - 12 * 9 * 10, `${s.folded} folded, ${s.far?.devices} drawn of ${nodes.length}`);
  check("the page is fitted to the window", s.view.zoom > 0.02 && s.view.zoom < 0.16, JSON.stringify(s.view));
  check("the cluster chips are drawn over it", (await page.locator('[data-region="cluster-chip"]').count()) > 0);
  // What the stylesheet goes by, where the engine paints on the processor:
  // so many chips cast no blurred shadow, and the empty viewport of a page
  // drawn far is given no layer of its own while it is panned.
  const cheap = await page.evaluate(() => {
    const chip = document.querySelector('[data-region="cluster-chip"]');
    return { chips: document.querySelectorAll('[data-region="cluster-chip"]').length, shadow: getComputedStyle(chip).boxShadow, far: document.querySelector(".react-flow").hasAttribute("data-far") };
  });
  check("its many chips cast a shadow without a blur", cheap.chips > 40 && / 0px 1px 0px 0px$/.test(cheap.shadow), JSON.stringify(cheap));
  check("and the flow says the page is drawn far", cheap.far);
  check("the far view says what it is", /1,?093 devices|\d+ devices/.test((await page.locator('[data-region="far-view"]').getAttribute("aria-label")) ?? ""));

  // Drawn far with its fans folded, a selection is of the whole page all the
  // same, and a switch carries the workstations folded away behind it.
  await page.keyboard.press("Control+a");
  await settle(page);
  s = await state(page);
  check("Select all takes what is behind the chips too", s.selected.length === nodes.length, `${s.selected.length} of ${nodes.length}`);
  check("and says so", (await page.evaluate(() => window.__cvStore.getState().statusMessage)) === `Selected ${nodes.length} devices, 1080 of them folded away.`, await page.evaluate(() => window.__cvStore.getState().statusMessage));
  await page.keyboard.press("Escape");
  await settle(page);
  if (process.env.CV_SHOT) await page.screenshot({ path: `${process.env.CV_SHOT}-farfolds.png` });
  {
    const first = await pointOf(page, "d6a0");
    const last = await pointOf(page, "d6a8");
    const half = (130 * s.view.zoom) / 2;
    await page.mouse.move(first.x - half, first.y - 8);
    await page.mouse.down();
    await page.mouse.move((first.x + last.x) / 2, first.y, { steps: 4 });
    await page.mouse.move(last.x + half, first.y + 3, { steps: 6 });
    await page.mouse.up();
    await settle(page);
    s = await state(page);
    check("a box round a site's switches takes what they carry, and its links", s.selected.length === 99 && s.selected.every((id) => id.startsWith("d6a")) && s.selectedLinks.length === 99, `${s.selected.length} devices, ${s.selectedLinks.length} links`);
    await page.mouse.click(first.x, 200);
    await settle(page);
    check("a click on empty canvas lets go of all of it", (await state(page)).selected.length === 0, String((await state(page)).selected.length));
    const held = await pointOf(page, "d6a4h9");
    await page.mouse.move((await pointOf(page, "d6a4")).x, first.y);
    await page.mouse.down();
    await page.mouse.move((await pointOf(page, "d6a4")).x + 24, first.y - 30, { steps: 8 });
    await page.mouse.up();
    await settle(page);
    const sw = await pointOf(page, "d6a4");
    const gone = await pointOf(page, "d6a4h9");
    const was = nodes.find((n) => n.id === "d6a4").position;
    check("a switch dragged carries what is behind its chip", sw.px !== was.x && Math.abs(gone.px - held.px - (sw.px - was.x)) < 1 && Math.abs(gone.py - held.py - (sw.py - was.y)) < 1, `${sw.px - was.x},${sw.py - was.y} and ${gone.px - held.px},${gone.py - held.py}`);
    await page.keyboard.press("Control+z");
    await settle(page);
    const back = await pointOf(page, "d6a4h9");
    check("and one undo puts all of it back", back.px === held.px && back.py === held.py && (await pointOf(page, "d6a4")).px === was.x);
    await page.keyboard.press("Escape");
    await settle(page);
  }

  // Open the fans, so that every device is on the picture.
  await page.evaluate(() => { const st = window.__cvStore.getState(); st.setSettings({ foldFans: false }); });
  await settle(page);
  // One site folded into its box: pressed, it is what is in it, less what a
  // filter hides, and let go of it leaves no link behind.
  {
    const inside = nodes.filter((n) => n.id.startsWith("d6a")).map((n) => n.id);
    await page.evaluate((ids) => {
      const st = window.__cvStore.getState();
      st.updateManyNodeData(ids, { site: "Annex" });
      st.setFoldedGroups(["site:Annex"]);
    }, inside);
    await settle(page);
    // The box is 200 by 96 from its devices' top left corner.
    const boxAt = async () => {
      const corner = await pointOf(page, "d6a0");
      const { zoom } = (await state(page)).view;
      return { x: corner.x + (100 - 20 - 38) * zoom, y: corner.y + (48 - 38) * zoom };
    };
    let box = await boxAt();
    await page.mouse.click(box.x, box.y);
    await settle(page);
    s = await state(page);
    check("a click on a folded site's box selects what is in it", s.far && s.selected.length === 99 && s.selected.every((id) => id.startsWith("d6a")), `${s.selected.length}`);
    await page.mouse.click(box.x, box.y, { button: "right" });
    await settle(page);
    s = await state(page);
    check("a right-click on it keeps that, and names nothing that is not there", s.selected.length === 99 && s.inspected === null, `${s.selected.length} ${s.inspected}`);
    await page.keyboard.press("Escape");
    await page.keyboard.press("Escape");
    await settle(page);
    const chip = page.locator('[data-region="cluster-chip"][data-id="collapsed:site:Annex"]');
    await chip.click({ modifiers: ["Control"] });
    await settle(page);
    s = await state(page);
    check("Ctrl+click on its chip takes the links too", s.selected.length === 99 && s.selectedLinks.length === 99, `${s.selected.length} ${s.selectedLinks.length}`);
    await page.keyboard.down("Control");
    await page.mouse.click(box.x, box.y);
    await page.keyboard.up("Control");
    await settle(page);
    s = await state(page);
    check("and on its box lets go of both", s.selected.length === 0 && s.selectedLinks.length === 0, `${s.selected.length} ${s.selectedLinks.length}`);
    await page.evaluate(() => window.__cvStore.getState().setCanvasFilter({ text: "ACC-7-3", hide: true }));
    await settle(page);
    // The toolbar says what is hidden, and can take a second row for it.
    box = await boxAt();
    await page.mouse.click(box.x, box.y);
    await settle(page);
    s = await state(page);
    check("of a site a filter hides most of, a click takes what matches", s.selected.join() === "d6a2", s.selected.join().slice(0, 80));
    await page.keyboard.press("Escape");
    await page.evaluate(() => {
      const st = window.__cvStore.getState();
      st.setCanvasFilter(null);
      st.setFoldedGroups([]);
      st.undo();
    });
    await settle(page);
  }
  s = await state(page);
  check("with folding off every device is on the picture", s.far?.devices === nodes.length && s.far?.links === edges.length && s.elements === 0, JSON.stringify(s.far));

  // Pan with the middle button, zoom with the wheel: still far, drawn again.
  const before = s;
  await page.mouse.move(700, 500);
  await page.mouse.down({ button: "middle" });
  await page.mouse.move(760, 540, { steps: 6 });
  await page.mouse.up({ button: "middle" });
  await settle(page);
  s = await state(page);
  check("a pan moves the picture", Math.abs(s.view.x - before.view.x - 60) < 2 && Math.abs(s.view.y - before.view.y - 40) < 2 && s.far.paints > before.far.paints && s.elements === 0, JSON.stringify(s.view));
  await wheel(page, 700, 500, -60, 3);
  const zoomed = await state(page);
  check("the wheel zooms it, still far", zoomed.view.zoom > s.view.zoom && zoomed.far !== null && zoomed.elements === 0, `${s.view.zoom} to ${zoomed.view.zoom}`);

  // A click selects; Ctrl+click adds; a click on empty canvas lets go.
  let at = await pointOf(page, "d5");
  await page.mouse.click(at.x, at.y);
  await settle(page);
  s = await state(page);
  check("a click on a device selects it", s.selected.join() === "d5" && s.inspected === "d5", JSON.stringify(s.selected));
  const ring = await inkAt(page, at.x, at.y - (SIZE * s.view.zoom) / 2 - 2.5);
  check("the selected device is ringed on the picture", ring.a > 60, JSON.stringify(ring));
  const at2 = await pointOf(page, "d7");
  await page.keyboard.down("Control");
  await page.mouse.click(at2.x, at2.y);
  await page.keyboard.up("Control");
  await settle(page);
  s = await state(page);
  check("Ctrl+click adds another", s.selected.sort().join() === "d5,d7", `${JSON.stringify(s.selected)} at ${JSON.stringify(at2)}`);
  await page.mouse.click(at.x + 3, 120);
  await settle(page);
  s = await state(page);
  check("a click on empty canvas lets go of the selection", s.selected.length === 0, JSON.stringify(s.selected));

  // Health in the picture: the device in maintenance is its colour.
  at = await pointOf(page, "d3a4");
  check("a device in maintenance is drawn in that colour", near(await inkAt(page, at.x, at.y), "#8b7ff0"), JSON.stringify(await inkAt(page, at.x, at.y)));
  const plain = await pointOf(page, "d3a5");
  check("and its neighbour is not", !near(await inkAt(page, plain.x, plain.y), "#8b7ff0") && (await inkAt(page, plain.x, plain.y)).a > 100);

  // A box over one site's access switches and what stands under them.
  const a0 = await pointOf(page, "d6a0");
  const a8 = await pointOf(page, "d6a8");
  const low = await pointOf(page, "d6a8h9");
  const gap = (130 * s.view.zoom) / 2;
  // Well past the last column: a mouse in WebKit is at whole pixels, and at
  // this zoom one pixel is nine of the page's.
  const past = 150 * s.view.zoom;
  await page.mouse.move(a0.x - gap, a0.y - 8);
  await page.mouse.down();
  await page.mouse.move((a0.x + a8.x) / 2, a0.y + 10, { steps: 4 });
  await page.mouse.move(a8.x + past, low.y + 10, { steps: 6 });
  await page.mouse.up();
  await settle(page);
  s = await state(page);
  check("a box selects what it touches", s.selected.length === 9 * 11 && s.selected.every((id) => id.startsWith("d6a")), `${s.selected.length} selected: ${s.selected.filter((id) => !id.startsWith("d6a")).join(" ")}`);
  // Each access switch's link up, and its ten down.
  check("and the links that end on those", s.selectedLinks.length === 9 * 11, `${s.selectedLinks.length} links`);
  await page.mouse.click(a0.x, 120);
  await settle(page);

  // A drag moves a device; one undo puts it back.
  at = await pointOf(page, "d9");
  await page.mouse.move(at.x, at.y);
  await page.mouse.down();
  await page.mouse.move(at.x + 20, at.y - 30, { steps: 8 });
  await page.mouse.up();
  await settle(page);
  const moved = await pointOf(page, "d9");
  s = await state(page);
  check("a drag moves the device", Math.abs(moved.px - at.px - 20 / s.view.zoom) < 30 && Math.abs(moved.py - at.py + 30 / s.view.zoom) < 30, `${at.px},${at.py} to ${moved.px},${moved.py}`);
  check("and selects it alone", s.selected.join() === "d9" && s.far !== null && s.elements === 0);
  check("the picture has it where it was dropped, and not where it was", (await inkAt(page, moved.x, moved.y)).a === 255 && (await inkAt(page, at.x, at.y)).a < 255, `${JSON.stringify(await inkAt(page, moved.x, moved.y))} ${JSON.stringify(await inkAt(page, at.x, at.y))}`);
  await page.keyboard.press("Control+z");
  await settle(page);
  const back = await pointOf(page, "d9");
  check("one undo puts it back", back.px === at.px && back.py === at.py, `${back.px},${back.py}`);

  // A box drawn straight after a drag, the dragged device still selected,
  // is a box like any other. The drag starts on a device with chips round
  // it and goes across them and back: it moves the device and selects none
  // of the writing it passes, which the next press would otherwise pick up
  // and drag away as text, with no box drawn at all.
  const among = await pointOf(page, "d6a4");
  await page.mouse.move(among.x, among.y);
  await page.mouse.down();
  await page.mouse.move(among.x + 240, among.y + 120, { steps: 12 });
  await page.mouse.move(among.x - 240, among.y + 140, { steps: 12 });
  await page.mouse.move(among.x + 6, among.y - 6, { steps: 12 });
  await page.mouse.up();
  await settle(page);
  check("(a device among chips dragged and left selected)", (await state(page)).selected.join() === "d6a4");
  const writing = await page.evaluate(() => ({ kind: getSelection().type, text: String(getSelection()).slice(0, 60) }));
  // Not so much as a caret: a press that leaves one has begun a selection
  // of text, which the moves after it stretch over whatever writing they
  // pass (the chips of a page with folded fans).
  // WebKit has a caret wherever it was last pressed, also where no writing
  // can be selected; what may not be is any writing in it.
  check("a drag begins no selection of the page's writing", writing.text === "" && (writing.kind === "None" || (process.env.BROWSER === "webkit" && writing.kind === "Caret")), JSON.stringify(writing));
  await page.mouse.move(a0.x - gap, a0.y - 8);
  await page.mouse.down();
  for (let i = 1; i <= 30; i++) {
    await page.mouse.move(a0.x - gap + ((a8.x + past + gap - a0.x) * i) / 30, a0.y - 8 + ((low.y + 18 - a0.y) * i) / 30);
  }
  const during = await page.evaluate(() => Boolean(document.querySelector(".react-flow__selection")));
  await page.mouse.up();
  await settle(page);
  s = await state(page);
  check("a box drawn after a drag is still being drawn at its last move", during);
  check("and has selected no writing either", (await page.evaluate(() => getSelection().type)) !== "Range");
  check("and selects what it touches, letting go of what was dragged", s.selected.length === 9 * 11 && s.selected.every((id) => id.startsWith("d6a")), `${s.selected.length} selected: ${s.selected.slice(0, 4).join(" ")}`);
  await page.mouse.click(a0.x, 120);
  await settle(page);
  await page.keyboard.press("Control+z");
  await settle(page);

  // The device's own menu.
  at = await pointOf(page, "d2");
  await page.mouse.click(at.x, at.y, { button: "right" });
  await settle(page);
  const menu = await page.locator(".cv-menu").first().innerText().catch(() => "");
  check("a right-click on a device opens the device's menu", /Edit properties/.test(menu) && /Duplicate/.test(menu) && (await state(page)).selected.join() === "d2", menu.slice(0, 80).replace(/\n/g, " | "));
  await page.keyboard.press("Escape");
  await settle(page);

  // Find points at a device without leaving the far view.
  await page.keyboard.press("Control+f");
  await page.keyboard.type("ACC-7-3");
  await page.keyboard.press("Enter");
  await settle(page);
  s = await state(page);
  const found = await pointOf(page, "d6a2");
  check("Find brings a device to the middle, still far", s.inspected === "d6a2" && s.far !== null && Math.abs(found.x - 750) < 400 && Math.abs(found.y - 475) < 300, `${Math.round(found.x)},${Math.round(found.y)}`);
  check("and marks it", (await inkAt(page, found.x, found.y - (SIZE * s.view.zoom) / 2 - 2.5)).a > 60);

  // The overview is a canvas, and a drag on it moves the view.
  const mini = page.locator('[data-region="minimap-canvas"]');
  check("the overview is one canvas, with no element per device", (await mini.count()) === 1 && (await page.locator(".react-flow__minimap-node").count()) === 0);
  const mb = await mini.boundingBox();
  const was = (await state(page)).view;
  await page.mouse.move(mb.x + mb.width / 2, mb.y + mb.height / 2);
  await page.mouse.down();
  await page.mouse.move(mb.x + mb.width / 2 + 15, mb.y + mb.height / 2, { steps: 4 });
  await page.mouse.up();
  await settle(page);
  s = await state(page);
  check("a drag on the overview moves the view", Math.abs(s.view.x - was.x) > 20 && s.view.zoom === was.zoom, `${was.x} to ${s.view.x}`);

  // A double-click goes in: elements, the device selected and in sight.
  at = await pointOf(page, "d4");
  await page.mouse.dblclick(at.x, at.y);
  await page.waitForSelector('.react-flow__node[data-id="d4"]');
  await settle(page);
  s = await state(page);
  check("a double-click on a device goes in to it", s.far === null && Math.abs(s.view.zoom - 1) < 0.01 && s.elements > 0 && s.elements < 200, `${s.elements} elements at ${s.view.zoom}`);
  check("and gone in, the flow no longer says the page is drawn far", !(await page.evaluate(() => document.querySelector(".react-flow").hasAttribute("data-far"))));
  check("with the device selected and no text left behind", s.selected.join() === "d4" && (await page.evaluate(() => { const st = window.__cvStore.getState(); return st.doc.pages.find((p) => p.id === st.doc.activePageId).nodes.length; })) === nodes.length);
  const el = await page.locator('.react-flow__node[data-id="d4"]').boundingBox();
  check("and its element in the middle of the window", el !== null && Math.abs(el.x + el.width / 2 - 750) < 420 && Math.abs(el.y + el.height / 2 - 475) < 320, JSON.stringify(el));
  check("links are elements there too", s.edgeElements > 0);

  // How selected links are lit: one, by a glow of its own; a whole
  // selection of them, each by a wider copy of its line and none by a
  // filter, which is what a box let go over a site used to wait on.
  const lit = () => page.evaluate(() => {
    const paths = [...document.querySelectorAll(".react-flow__edge path.react-flow__edge-path")];
    return { links: paths.length, filtered: paths.filter((p) => p.style.filter.includes("drop-shadow")).length, wide: document.querySelectorAll(".react-flow__edge .cv-edge-glow").length };
  });
  const choose = (ids) => page.evaluate((ids) => {
    const st = window.__cvStore.getState();
    const pg = st.doc.pages.find((p) => p.id === st.doc.activePageId);
    st.onEdgesChange(pg.edges.filter((e) => Boolean(e.selected) !== (ids === "all" || ids.includes(e.id))).map((e) => ({ type: "select", id: e.id, selected: ids === "all" || ids.includes(e.id) })));
  }, ids);
  await choose(["cd4"]);
  await settle(page);
  let glow = await lit();
  check("one selected link glows by itself", glow.filtered === 1 && glow.wide === 0, JSON.stringify(glow));
  await choose("all");
  await settle(page);
  glow = await lit();
  check("every link selected, each is lit by a wider line and none by a filter", glow.links > 6 && glow.filtered === 0 && glow.wide === glow.links, JSON.stringify(glow));
  await choose([]);
  await settle(page);
  glow = await lit();
  check("and let go of, none is lit", glow.filtered === 0 && glow.wide === 0, JSON.stringify(glow));

  // Out again with the wheel: the far view comes back, the elements go.
  await wheel(page, 700, 500, 120, 30);
  s = await state(page);
  check("zoomed out again the page is drawn far", s.far !== null && s.far.live && s.elements === 0 && s.view.zoom < 0.16, `${s.elements} elements at ${s.view.zoom}`);
  // And in with the wheel: the elements take it back once the view rests.
  at = await pointOf(page, "d6a4");
  await wheel(page, at.x, at.y, -120, 22);
  await page.waitForFunction(() => !document.querySelector('[data-region="far-view"]'));
  await settle(page);
  s = await state(page);
  check("zoomed in with the wheel the elements take the page back", s.far === null && s.elements > 0 && s.view.zoom > 0.16, `${s.elements} elements at ${s.view.zoom}`);

  // Fit view from in close, with only the window's devices as elements.
  await page.evaluate(() => window.__cvStore.getState().setCanvas({ sheet: false }));
  await page.keyboard.press("f");
  await settle(page);
  s = await state(page);
  check("Fit view fits the whole page from the document", s.far !== null && s.far.devices === nodes.length && s.view.zoom < 0.16, `${s.far?.devices} at ${s.view.zoom}`);

  // The print job draws every device as an element.
  await page.evaluate(() => window.__cvStore.getState().setPrinting(true));
  await page.waitForFunction((n) => document.getElementsByClassName("react-flow__node").length === n, nodes.length, { timeout: 120000 });
  s = await state(page);
  check("for the print job every device and link is an element", s.elements === nodes.length && s.edgeElements === edges.length && s.far === null, `${s.elements} devices, ${s.edgeElements} links`);
  await page.evaluate(() => window.__cvStore.getState().setPrinting(false));
  await page.waitForFunction(() => document.getElementsByClassName("react-flow__node").length === 0, null, { timeout: 120000 });
  await settle(page);
  s = await state(page);
  check("and the far view is back after it", s.far !== null && s.far.live && s.elements === 0);
  await page.close();
}

// ------------------------------------- a link that runs far from its ends
{
  const { nodes, edges } = estate(12, 9, 10);
  // A cable bent by hand through a point far above its two devices, passing
  // a device that stands by itself up there.
  const core = nodes.find((n) => n.id === "core");
  const bent = edges.find((e) => e.id === "cd6");
  bent.data = { ...bent.data, pathType: "straight", waypoints: [{ x: core.position.x + 38, y: -6000 }] };
  nodes.push(device("lone", "LONE-1", core.position.x + 300, -3000));
  const page = await open(packageOf("far-bent", "Far bent", nodes, edges));
  const at = await pointOf(page, "lone");
  await page.mouse.dblclick(at.x, at.y);
  await page.waitForSelector('.react-flow__node[data-id="lone"]');
  await settle(page);
  let s = await state(page);
  const drawn = () => page.locator('.react-flow__edge[data-id="cd6"]').count();
  check("a page with a cable bent far from its devices still draws only what is in sight", s.far === null && s.elements > 0 && s.elements < 200, `${s.elements} elements`);
  check("and that cable is drawn where its line crosses the window, once", (await drawn()) === 1 && (await page.locator('.react-flow__edge[data-stray][data-id="cd6"]').count()) === 1, `${await drawn()} drawn, ${s.edgeElements} links in all`);
  // The point of the line level with the device, which a click selects.
  const on = await page.evaluate(() => {
    const line = document.querySelector('.react-flow__edge[data-id="cd6"] path.react-flow__edge-path');
    if (!line) return null;
    const m = line.getScreenCTM();
    let best = null;
    for (let i = 0; i <= 2000; i++) {
      const p = line.getPointAtLength((line.getTotalLength() * i) / 2000);
      const y = p.y * m.d + m.f;
      if (!best || Math.abs(y - 475) < Math.abs(best.y - 475)) best = { x: p.x * m.a + m.e, y };
    }
    return best;
  });
  if (on) await page.mouse.click(on.x, on.y);
  await settle(page);
  s = await state(page);
  check("a click on it selects it", s.selectedLinks.join() === "cd6", `${JSON.stringify(on)} selected ${s.selectedLinks.join()}`);
  await page.close();
}

// ------------------------------------------ the overview switched off
{
  const { nodes, edges } = estate(12, 9, 10);
  const page = await open(packageOf("far-off", "Far off", nodes, edges));
  let s = await state(page);
  check("the large page opens as an overview", s.far !== null && s.elements === 0);
  // Arrange > Draw a large page as an overview when far out.
  await page.locator('[data-region="arrange-menu"]').click();
  await page.locator(".cv-arrange-menu[open]").waitFor();
  const tick = page.locator('.cv-arrange-menu[open] [data-region="far-view-setting"]');
  check("the view setting is in the Arrange menu, on", (await tick.count()) === 1 && (await tick.isChecked()));
  await tick.click();
  await page.waitForFunction(() => !document.querySelector('[data-region="far-view"]') && document.getElementsByClassName("react-flow__node").length > 0, null, { timeout: 120000 });
  await settle(page);
  s = await state(page);
  check("switched off, the page is drawn as devices and links however far out", s.far === null && s.elements > 0 && s.view.zoom < 0.16, `${s.elements} elements at ${s.view.zoom}`);
  check("and that is remembered for this machine", (await page.evaluate(() => localStorage.getItem("corelens.view.farView"))) === "0");
  await page.close();
}

// ---------------------------------------------- a page that is not large
{
  // 3 sites of 9 access switches with 10 workstations: 301 devices.
  const { nodes, edges } = estate(3, 9, 10);
  const page = await open(packageOf("far-small", "Far small", nodes, edges));
  let s = await state(page);
  check("a page of three hundred devices opens as elements", s.far === null && s.elements > 0, `${s.elements} elements`);
  check("its overview is the one with an element per device", (await page.locator('[data-region="minimap-canvas"]').count()) === 0 && (await page.locator(".react-flow__minimap-node").count()) > 0);
  await wheel(page, 700, 500, 120, 40);
  s = await state(page);
  check("and stays elements however far out", s.far === null && s.elements > 0 && s.view.zoom < 0.1, `${s.elements} at ${s.view.zoom}`);
  await page.close();
}

await browser.close();
console.log(failures === 0 ? "\nall checks passed" : `\n${failures} failed`);
process.exit(failures === 0 ? 0 : 1);
