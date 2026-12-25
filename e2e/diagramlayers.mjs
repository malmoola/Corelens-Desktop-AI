// The diagram is one layer, and nothing it draws is a layer of its own.
//
// A layer is a picture the engine keeps in memory whole. WebKit, which is
// the application's window on a Mac and on Linux, gives a layer to whatever
// is painted after a layer and might cover it, and measures that by the
// thing's whole reach, not by what the pane's edge leaves of it. The shapes
// palette beside the diagram scrolls, and a list that scrolls is a layer; a
// link that bows far outside the sheet reaches under it; so that link
// became a layer, and then every link, device and label that touched it.
// Seen in the real application: a page of 640 devices taken from Fit to
// 50 % took sixteen gigabytes in twenty seconds and painted no frame.
//
// What is held here, on such a page, at each side of the zoom where fans
// fold, and while the page is dragged about:
//   - the diagram's host is a layer for a reason of its own, so what it
//     holds is compared only with itself;
//   - nothing the diagram draws has a style that would set it apart in a
//     layer: asked of what the page ends up with, so a style a component
//     writes is seen as well as a rule of the stylesheet;
//   - the page goes on drawing and answering through each zoom, which is
//     what the fault took away;
//   - in Chromium, which says what its layers are: there are a few of
//     them, not one for each device or link, and none is larger than a few
//     panes;
//   - while the page is dragged about, the drawing is a layer of its own in
//     Chromium, which keeps only the tiles near the window, and is not one
//     in WebKit, which kept the whole sheet whatever the zoom: 300 MB by
//     its own count on this page, in the application's window, for as long
//     as the button was held;
//   - a page of 150 devices, whose elements are all kept, has in WebKit one
//     layer while it is dragged, by the middle button or by the hand held
//     with space: the pane, grown by a room that is bounded whatever is
//     drawn (src/lib/panSlide.ts). Without it every step paints the page
//     again: a third to a fifth of the frames, in the application's window.
//     The drawing stays under the pointer to the pixel all the while, and
//     the frame a selection box left stays round what it caught;
//   - a drag or a scroll begun within a moment of the last one, whose end
//     the canvas is told of late, keeps its marks to its own end.
//
// The page holds a change note at the back, its text longer than its box,
// and a text box. A note that scrolled was a layer in WebKit, and a layer
// inside the drawing is never small: the drawing is moved and scaled as one
// element, so the whole of it became a layer as large as the sheet, and
// every device and label drawn over the note one more. Seen in the
// application's window on this page: one such note, 272 layers. A text box
// being typed into is a field of several lines, which scrolls the same way
// unless a rule says otherwise.
//
// BROWSER=webkit runs it in Playwright's WebKit (which has to be installed:
// npx playwright install webkit); Chromium otherwise. Neither makes the
// layers the application's window made: Chromium never did, and Playwright's
// WebKit, which has no window, went on drawing with the stylesheet as it
// was. So the first two are what fail here without the fix, in both; the
// sixteen gigabytes are only to be seen in the application itself.
// Invented names and documentation addresses only.
//
//     npm run dev            # in another terminal
//     node e2e/diagramlayers.mjs
//     BROWSER=webkit node e2e/diagramlayers.mjs
import { chromium, webkit, settle, until } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const ENGINE = process.env.BROWSER === "webkit" ? "webkit" : "chromium";
const NOW = 1756000000000;
const ID = "dl";

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

// The page a list of devices and a list of links make when they are
// imported: a grid six wide, two cores and sixteen distribution switches at
// the top, 622 access switches below, each linked to a distribution switch
// far above it by a curve.
const COLUMNS = 6, CORES = 2, DISTRIBUTION = 16, DEVICES = 640;
const NETS = ["192.0.2", "198.51.100", "203.0.113"];
const kind = (i) => (i < CORES ? "core-switch" : i < CORES + DISTRIBUTION ? "distribution-switch" : "access-switch");
const nodes = Array.from({ length: DEVICES }, (_, i) => ({
  id: `d${i}`, type: "device", position: { x: 80 + (i % COLUMNS) * 230, y: 80 + Math.floor(i / COLUMNS) * 140 }, width: 76, height: 76,
  data: { label: `${kind(i) === "core-switch" ? "CORE" : kind(i) === "distribution-switch" ? "DIST" : "ACC"}-${i + 1}`, deviceType: kind(i), tags: [],
    addresses: [{ id: `d${i}-a`, label: "mgmt", address: `${NETS[Math.floor(i / 250)]}.${(i % 250) + 1}`, isPrimary: true }],
    locked: false, maintenance: false, showDetails: true },
}));
const link = (id, source, target, label) => ({
  id, source, target, type: "live", sourceHandle: "b", targetHandle: "t",
  data: { sourcePortLabel: "Te1/1/1", targetPortLabel: "Te1/0/1", label, pathType: "bezier", direction: "none", width: 2, lineStyle: "solid",
    color: "#5f6f82", enabled: true, maintenance: false, healthRule: { type: "both-endpoints" } },
});
// A change note as one was made before notes stopped scrolling, 260 by 160
// with more text than that holds, at the back of the page with devices
// drawn over it; and a text box beside the grid, its text longer than two
// lines of its width.
const NOTE_BODY = "## Pre-check\n- [ ] Baseline captured\n\n## Implementation\n- [ ] Step 1\n- [ ] Step 2\n\n## Rollback\n- [ ] Restore config\n\n## After\n- [ ] Compare with the baseline";
nodes.unshift({ id: "note-back", type: "note", position: { x: 560, y: 7400 }, width: 260, height: 160,
  data: { title: "Change note", body: NOTE_BODY, variant: "change", fontSize: 13, locked: false } });
const TEXT = "Uplinks of this row move to the new distribution pair in the second window; the access switches keep their addresses.";
nodes.push({ id: "text-box", type: "device", position: { x: 1400, y: 7420 }, width: 220, height: 60,
  data: { label: TEXT, deviceType: "text", tags: [], addresses: [], locked: false, maintenance: false, showDetails: false } });
const edges = [];
for (let d = CORES; d < CORES + DISTRIBUTION; d++) for (let c = 0; c < CORES; c++) edges.push(link(`u${d}-${c}`, `d${d}`, `d${c}`, "uplink"));
for (let a = CORES + DISTRIBUTION; a < DEVICES; a++) edges.push(link(`a${a}`, `d${a}`, `d${CORES + (a % DISTRIBUTION)}`, "access uplink"));
const meta = { id: ID, name: "Imported campus", customer: "", site: "", ticket: "", engineer: "", description: "", created_at: NOW, updated_at: NOW, archived: false };
const project = { meta, document_version: 1, document: { nodes, edges, probes: [], canvas: { nodeStyle: "glyph", foldParallel: true, gridEnabled: true, gridStyle: "dots" } } };

const browser = await (ENGINE === "webkit" ? webkit : chromium).launch();
const context = await browser.newContext({ viewport: { width: 1600, height: 1000 } });
const page = await context.newPage();
/** The application's back end, for a page that has this one project. */
const serve = (to, project) => to.addInitScript(({ project }) => {
  let next = 1;
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__TAURI_INTERNALS__ = {
    transformCallback() { return next++; },
    invoke(cmd) {
      if (cmd === "plugin:event|listen") return Promise.resolve(next++);
      if (cmd === "list_projects") return Promise.resolve([project.meta]);
      if (cmd === "load_project") return Promise.resolve(project);
      if (cmd === "get_open_project") return Promise.resolve({ project: null });
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1" });
      return Promise.resolve([]);
    },
  };
}, { project });
await serve(page, project);
page.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));

/** What the page shows of the diagram. */
const state = () => page.evaluate(() => ({
  zoom: document.querySelector('[data-region="zoom-level"]')?.textContent.trim(),
  devices: document.querySelectorAll(".react-flow__node").length,
  links: document.querySelectorAll(".react-flow__edge").length,
  folded: document.querySelectorAll(".react-flow__node.is-collapsed").length,
  chips: document.querySelectorAll(".cv-cluster-chip").length,
  far: document.querySelector(".cv-canvas .react-flow")?.hasAttribute("data-far") ?? false,
}));
/** The notes in sight: where each is in the page's stack, and how much of
 *  its text its box shows. */
const notes = () => page.evaluate(() => [...document.querySelectorAll(".react-flow__node .cv-note")].map((n) => {
  const node = n.closest(".react-flow__node");
  return { id: node.getAttribute("data-id"), z: Number(node.style.zIndex), text: n.scrollHeight, box: n.clientHeight, overflow: getComputedStyle(n).overflowY };
}));

/** Every element in the diagram's host with a style that sets it apart in a
 *  layer of its own, in either engine, as "what: why", each kind once with
 *  how many there are. Left out, and why: the two canvases over the pane
 *  (the travelling dots, the page drawn from far out), each one picture the
 *  size of the pane for the whole page; and the minimap, one small panel in
 *  the pane's corner. */
const layered = (of = page) => of.evaluate(() => {
  const host = document.querySelector(".cv-canvas .react-flow");
  const moved = ["opacity", "transform", "translate", "scale", "rotate", "filter", "backdrop-filter", "all"];
  const found = new Map();
  for (const el of host.querySelectorAll("*")) {
    if (el.matches("canvas.cv-link-dots, canvas.cv-far-view") || el.closest(".react-flow__minimap")) continue;
    const cs = getComputedStyle(el);
    const why = [];
    if (cs.willChange !== "auto") why.push(`will-change ${cs.willChange}`);
    if (cs.filter !== "none") why.push(`filter ${cs.filter}`);
    if ((cs.backdropFilter ?? cs.webkitBackdropFilter ?? "none") !== "none") why.push("backdrop-filter");
    if (cs.transform.startsWith("matrix3d")) why.push("a transform with depth");
    if (cs.perspective !== "none") why.push("perspective");
    if (cs.backfaceVisibility === "hidden") why.push("a hidden back face");
    if (cs.position === "fixed" || cs.position === "sticky") why.push(`position ${cs.position}`);
    if (/auto|scroll/.test(`${cs.overflowX} ${cs.overflowY}`) && (el.scrollHeight > el.clientHeight || el.scrollWidth > el.clientWidth)) why.push("a box that scrolls");
    const properties = cs.transitionProperty.split(",").map((p) => p.trim());
    const durations = cs.transitionDuration.split(",").map((d) => parseFloat(d));
    properties.forEach((p, i) => { if ((durations[i % durations.length] || 0) > 0 && moved.includes(p)) why.push(`a transition of ${p}`); });
    if (!why.length) continue;
    const what = `${el.tagName.toLowerCase()}${[...el.classList].slice(0, 3).map((c) => `.${c}`).join("")}: ${why.join(", ")}`;
    found.set(what, (found.get(what) ?? 0) + 1);
  }
  return [...found].map(([what, n]) => (n > 1 ? `${n} x ${what}` : what));
});

/** Counts the frames the page draws, from now on. */
const countFrames = () => page.evaluate(() => {
  window.__frames = [];
  window.__framesOn = true;
  const tick = (now) => { if (!window.__framesOn) return; window.__frames.push(now); requestAnimationFrame(tick); };
  requestAnimationFrame(tick);
});
/** Chooses a zoom from the zoom menu, as a person does, and says how the
 *  three seconds after went: the frames drawn, the longest wait between
 *  two, and how long the page took to answer at the end of them. */
const WATCH_MS = 3000;
const zoomTo = async (percent) => {
  await countFrames();
  await page.locator('[data-region="zoom-level"]').click();
  const started = await page.evaluate(() => performance.now());
  await page.locator(".cv-zoom-menu button", { hasText: new RegExp(`^${percent}\\s*%`) }).click();
  await new Promise((r) => setTimeout(r, WATCH_MS));
  const asked = Date.now();
  const stamps = await page.evaluate(() => { window.__framesOn = false; return window.__frames; });
  const answered = Date.now() - asked;
  const during = stamps.filter((t) => t >= started && t <= started + WATCH_MS);
  let longest = during.length ? during[0] - started : WATCH_MS;
  for (let i = 1; i < during.length; i++) longest = Math.max(longest, during[i] - during[i - 1]);
  return { frames: during.length, longest: Math.round(longest), answered };
};
/** A page that goes on drawing and answers when asked. With the fault the
 *  application's window drew three frames in two seconds and did not answer
 *  for half a minute. Not a measure of speed: folding 600 devices is one
 *  long frame on a development build, and the machine may be busy. */
const alive = (z) => z.frames >= 5 && z.answered < 5000;

/** Chromium says what its layers are; WebKit, driven from here, does not. */
const cdp = ENGINE === "chromium" ? await context.newCDPSession(page) : null;
let layers = [];
cdp?.on("LayerTree.layerTreeDidChange", (e) => { if (e.layers) layers = e.layers; });
const drawnLayers = async () => {
  await page.evaluate(() => new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r))));
  await until(() => layers.length, (n) => n > 0, { timeout: 10_000 });
  const drawn = layers.filter((l) => l.drawsContent);
  return { count: drawn.length, largest: Math.max(0, ...drawn.map((l) => l.width * l.height)) };
};
/** More layers than this is a layer for each of something. The window's own
 *  panels and the diagram's few are a dozen. */
const FEW_LAYERS = 30;

await page.goto(URL, { waitUntil: "networkidle" });
await page.locator(`[data-project="${ID}"] .cv-project-open`).click();
await page.waitForSelector(".cv-canvas .react-flow__pane");
await settle(page);
await cdp?.send("LayerTree.enable");

const pane = await page.evaluate(() => { const r = document.querySelector(".cv-canvas .react-flow").getBoundingClientRect(); return { x: r.x, y: r.y, width: r.width, height: r.height }; });
const fitted = await state();
check(`the page of ${DEVICES} devices opens fitted, drawn from far out`, fitted.far && fitted.devices === 0, JSON.stringify(fitted));
const engine = await page.evaluate(() => ({ said: document.documentElement.dataset.engine, agent: navigator.userAgent }));
check(`the page says which engine draws it: ${ENGINE === "webkit" ? "WebKit" : "Chromium"}`, engine.said === (ENGINE === "webkit" ? "webkit" : "blink"), JSON.stringify(engine));
const palette = await page.evaluate(() => { const p = document.querySelector(".cv-palette"); return p ? { scrolls: /auto|scroll/.test(getComputedStyle(p).overflowY), over: p.scrollHeight - p.clientHeight, right: Math.round(p.getBoundingClientRect().right) } : null; });
check("beside it the shapes palette is a list that scrolls, which an engine keeps in a layer", !!palette && palette.scrolls && palette.over > 0 && palette.right <= pane.x + 1, JSON.stringify(palette));

const host = await page.evaluate(() => getComputedStyle(document.querySelector(".cv-canvas .react-flow")).transform);
check("the diagram's host is a layer for a reason of its own: a depth, which moves nothing", /^matrix3d\(1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 1, 1\)$/.test(host), host);
check("drawn from far out, nothing in it has a style that sets it apart in a layer", (await layered()).length === 0, (await layered()).join(" | "));

// From Fit to 50 %: the fans unfold and the links are drawn as elements,
// the long ones reaching far outside the pane.
const first = await zoomTo(50);
await settle(page);
const half = await state();
check("at 50 % the devices and links in sight are elements", half.zoom?.startsWith("50") && !half.far && half.devices >= 30 && half.links >= 100, JSON.stringify(half));
const reach = await page.evaluate(() => {
  let left = Infinity, right = -Infinity;
  for (const g of document.querySelectorAll(".react-flow__edge")) { const r = g.getBoundingClientRect(); if (r.width || r.height) { left = Math.min(left, r.left); right = Math.max(right, r.right); } }
  return { left: Math.round(left), right: Math.round(right) };
});
check("and links reach past the pane's edge, under the palette", reach.left < pane.x, `links from ${reach.left} to ${reach.right}, the pane from ${pane.x}`);
const back = (await notes()).find((n) => n.id === "note-back");
const over = await page.evaluate(() => {
  const note = document.querySelector('.react-flow__node[data-id="note-back"]').getBoundingClientRect();
  return [...document.querySelectorAll(".react-flow__node-device")].filter((d) => { const r = d.getBoundingClientRect(); return r.left < note.right && r.right > note.left && r.top < note.bottom && r.bottom > note.top; }).length;
});
check("the change note is in sight at the back of the page, its text longer than its box, devices drawn over it", !!back && back.z === 1 && back.text > back.box && over > 0, `${JSON.stringify(back)}, ${over} devices over it`);
check("and it is not a box that scrolls: it shows what it has room for", back?.overflow === "hidden", JSON.stringify(back));
check("the page went on drawing and answering through the zoom", alive(first), JSON.stringify(first));
check("nothing in the diagram has a style that sets it apart in a layer", (await layered()).length === 0, (await layered()).join(" | "));
if (cdp) {
  const atHalf = await drawnLayers();
  check(`Chromium draws ${half.devices} devices and ${half.links} links in a few layers, not one for each`, atHalf.count > 0 && atHalf.count <= FEW_LAYERS, `${atHalf.count} layers`);
  // Whatever height the strip above it leaves the pane: at a fraction of a
  // pixel each label over the devices used to be kept as a layer.
  for (const h of ["40px", "40.3px", "41.7px"]) {
    await page.evaluate((v) => { document.querySelector(".cv-canvas-tools").style.height = v; }, h);
    await settle(page);
    const n = (await drawnLayers()).count;
    check(`and as few with the strip above it ${h} high`, n > 0 && n <= FEW_LAYERS, `${n} layers`);
  }
  await page.evaluate(() => { document.querySelector(".cv-canvas-tools").style.height = ""; });
  await settle(page);
  check("and none of them larger than four panes", atHalf.largest <= 4 * pane.width * pane.height, `${atHalf.largest} px, the pane ${pane.width * pane.height}`);
}

// To 25 %, under the zoom at which fans fold: the devices that hold a
// folded fan are marked, and were once set apart by a filter that drew
// nothing.
const folding = await zoomTo(25);
await settle(page);
const quarter = await state();
check("at 25 % the fans are folded behind chips", quarter.zoom?.startsWith("25") && quarter.folded > 0 && quarter.chips > 0, JSON.stringify(quarter));
check("and through the fold", alive(folding), JSON.stringify(folding));
check("no device that holds a folded fan, and nothing else, is set apart in a layer", (await layered()).length === 0, (await layered()).join(" | "));

// Across the fold and back, as a person looking for something does.
let worst = { frames: Infinity, longest: 0, answered: 0 };
let stalled = 0;
for (let i = 0; i < 6; i++) {
  const z = await zoomTo(i % 2 ? 25 : 50);
  if (!alive(z)) stalled++;
  worst = { frames: Math.min(worst.frames, z.frames), longest: Math.max(worst.longest, z.longest), answered: Math.max(worst.answered, z.answered) };
}
await settle(page);
check("six more times across the fold, and it went on drawing each time", stalled === 0, `${stalled} stalled; at worst ${JSON.stringify(worst)}`);
check("and nothing is set apart in a layer afterwards", (await layered()).length === 0, (await layered()).join(" | "));

// A text box typed into: its field is not a box that scrolls, which a field
// of several lines is unless told otherwise.
await zoomTo(50);
await settle(page);
const label = page.locator('.react-flow__node[data-id="text-box"] .cv-node-label');
check("the text box is in sight", (await label.count()) === 1);
if ((await label.count()) === 1) {
  // Where the zooming left it, it may be under the overview in the corner,
  // which is put away for as long.
  const overview = page.locator('.cv-canvas-tools [data-region="overview-toggle"]');
  await overview.click();
  await settle(page);
  await label.dblclick();
  const field = page.locator('.react-flow__node[data-id="text-box"] textarea.cv-inline-edit-multi');
  await field.waitFor();
  const typed = await field.evaluate((el) => { const cs = getComputedStyle(el); return { x: cs.overflowX, y: cs.overflowY, wider: el.scrollWidth > el.clientWidth }; });
  check("typed into, its field holds more text than it shows and is not a box that scrolls", typed.x === "hidden" && typed.y === "hidden" && typed.wider, JSON.stringify(typed));
  check("and nothing is set apart in a layer while it is typed into", (await layered()).length === 0, (await layered()).join(" | "));
  await page.keyboard.press("Escape");
  await settle(page);
  await overview.click();
  await settle(page);
}

// A change note made now, from the canvas's own menu, is large enough for
// the text it starts with: nothing of it is cut off, since it no longer
// scrolls.
const emptyAt = () => page.evaluate(({ x, y, width, height }) => {
  for (let dy = 60; dy < height - 60; dy += 40) for (let dx = 60; dx < width - 260; dx += 40) {
    if (document.elementFromPoint(x + dx, y + dy)?.classList.contains("react-flow__pane")) return { x: x + dx, y: y + dy };
  }
  return null;
}, pane);
const spot = await emptyAt();
check("there is empty canvas for a new note", spot !== null);
if (spot) {
  await page.mouse.click(spot.x, spot.y, { button: "right" });
  await page.locator(".cv-menu button", { hasText: /^Add change note$/ }).click();
  await settle(page);
  const made = (await notes()).filter((n) => n.id !== "note-back");
  check("a new change note shows all of the text it starts with", made.length === 1 && made[0].text <= made[0].box && made[0].overflow === "hidden", JSON.stringify(made));
  check("and with it on the page nothing is set apart in a layer", (await layered()).length === 0, (await layered()).join(" | "));
  await page.keyboard.press("Escape");
  await settle(page);
}

// The page dragged about with the middle button. In Chromium the drawing
// itself is one layer the engine slides for as long as the drag lasts (the
// stylesheet says what that is worth), and nothing else is. In WebKit it is
// not: that layer was the whole sheet. When the button is let go, nothing
// is, in either.
const empty = await emptyAt();
check("there is empty canvas to drag the page by", empty !== null);
if (empty) {
  await page.mouse.move(empty.x, empty.y);
  await page.mouse.down({ button: "middle" });
  await page.mouse.move(empty.x + 30, empty.y + 20, { steps: 4 });
  await page.mouse.move(empty.x + 90, empty.y + 50, { steps: 6 });
  const dragging = await page.evaluate(() => document.querySelector(".react-flow__pane")?.classList.contains("dragging"));
  const held = await layered();
  await page.mouse.up({ button: "middle" });
  await settle(page);
  check("the page is being dragged about", dragging === true);
  if (ENGINE === "webkit") check("while it is, in WebKit, nothing is a layer: the drawing is painted again inside the diagram's own", held.length === 0, held.join(" | "));
  else check("while it is, in Chromium, only the drawing itself is a layer", held.length === 1 && /^div\.react-flow__viewport[^:]*: will-change transform$/.test(held[0]), held.join(" | "));
  check("and when the button is let go, nothing is", (await layered()).length === 0, (await layered()).join(" | "));
}

// A page of 150 devices: every device and link of it is an element all the
// while, so nothing in it changes as it is dragged about.
{
  /** What src/lib/panSlide.ts allows the layer, at four bytes a pixel. */
  const BOUND = 96 * 1024 * 1024;
  const few = new Set(nodes.filter((n) => /^d\d+$/.test(n.id) && Number(n.id.slice(1)) < 150).map((n) => n.id));
  const site = { meta: { ...meta, name: "Site" }, document_version: 1, document: { ...project.document,
    nodes: nodes.filter((n) => few.has(n.id)), edges: edges.filter((e) => few.has(e.source) && few.has(e.target)) } };
  const second = await context.newPage();
  second.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));
  await serve(second, site);
  await second.goto(URL, { waitUntil: "networkidle" });
  await second.locator(`[data-project="${ID}"] .cv-project-open`).click();
  await second.waitForSelector(".cv-canvas .react-flow__pane");
  await settle(second);
  /** Where the pane is, what it may take as a layer, and where one device
   *  is against the view the page holds. */
  const at = (id) => second.evaluate((id) => {
    const flow = document.querySelector(".cv-canvas .react-flow").getBoundingClientRect();
    const pane = document.querySelector(".react-flow__pane").getBoundingClientRect();
    const d = document.querySelector(`.react-flow__node[data-id="${id}"]`).getBoundingClientRect();
    return { x: d.x, y: d.y, dragging: document.querySelector(".react-flow__pane").classList.contains("dragging"),
      bytes: pane.width * pane.height * devicePixelRatio ** 2 * 4,
      covers: pane.left <= flow.left + 0.5 && pane.top <= flow.top + 0.5 && pane.right >= flow.right - 0.5 && pane.bottom >= flow.bottom - 0.5 };
  }, id);
  const near = (a, b) => Math.abs(a - b) <= 1;
  for (const percent of [50, 100, 400]) {
    await second.locator('[data-region="zoom-level"]').click();
    await second.locator(".cv-zoom-menu button", { hasText: new RegExp(`^${percent}\\s*%`) }).click();
    await settle(second);
    for (const by of ["the middle button", "the hand held with space"]) {
      const hand = by !== "the middle button";
      const from = await second.evaluate(() => {
        const r = document.querySelector(".cv-canvas .react-flow").getBoundingClientRect();
        for (let y = r.y + 100; y < r.bottom - 260; y += 14) for (let x = r.x + 260; x < r.right - 320; x += 14) if (document.elementFromPoint(x, y)?.classList.contains("react-flow__pane")) return { x: Math.round(x), y: Math.round(y) };
        return null;
      });
      const what = `150 devices at ${percent} %, dragged by ${by}`;
      check(`${what}: there is empty canvas to drag it by`, from !== null);
      if (!from) continue;
      const was = await at("d20");
      await second.mouse.move(from.x, from.y);
      if (hand) { await second.keyboard.down("Space"); await second.mouse.down(); }
      else await second.mouse.down({ button: "middle" });
      await second.mouse.move(from.x + 8, from.y + 4, { steps: 4 });
      // To the window's corners and back: farther down than the room goes
      // from a press near the top, so that the pane starts again on the way.
      let largest = 0, bare = 0;
      const astray = [];
      const seen = new Set();
      const starts = new Set();
      const corner = { x: 1590 - from.x, y: 990 - from.y };
      for (const [dx, dy] of [[60, 30], [corner.x / 2, corner.y / 2], [corner.x, corner.y], [corner.x, 40], [10 - from.x, 10 - from.y], [-60, -40]]) {
        await second.mouse.move(from.x + dx, from.y + dy, { steps: 4 });
        const now = await at("d20");
        // A drag of the pane counts from a few pixels after the press.
        if (Math.abs(now.x - was.x - dx) > 8.5 || Math.abs(now.y - was.y - dy) > 8.5) astray.push({ pointer: [dx, dy], drawing: [now.x - was.x, now.y - was.y] });
        if (!now.covers) bare++;
        largest = Math.max(largest, now.bytes);
        for (const l of await layered(second)) seen.add(l);
        starts.add(await second.evaluate(() => document.querySelector(".react-flow__viewport").style.getPropertyValue("--slide-at")));
      }
      const last = await at("d20");
      if (hand) { await second.mouse.up(); await second.keyboard.up("Space"); }
      else await second.mouse.up({ button: "middle" });
      await settle(second);
      const after = await at("d20");
      const layers = [...seen].join(" | ");
      if (ENGINE === "webkit") {
        check(`${what}: the pane is the one layer`, seen.size === 1 && /^div\.react-flow__pane[^:]*: will-change transform$/.test(layers), layers || "no layer");
        check(`${what}: which takes no more than its bound`, largest <= BOUND, `${Math.round(largest / 1048576)} MB`);
        check(`${what}: and starts again when its room is used up, not at every step`, starts.size >= 2 && starts.size <= 5, `${starts.size} starts; pressed at ${JSON.stringify(from)}`);
      } else check(`${what}: in Chromium the drawing is the one layer`, seen.size === 1 && /^div\.react-flow__viewport[^:]*: will-change transform$/.test(layers), layers || "no layer");
      check(`${what}: the pane is never drawn short of its edges`, bare === 0, `${bare} times`);
      check(`${what}: the drawing goes with the pointer`, astray.length === 0, JSON.stringify(astray));
      check(`${what}: let go, it is where it was held, and nothing is a layer`, near(after.x, last.x) && near(after.y, last.y) && (await layered(second)).length === 0, `${JSON.stringify({ last, after })} ${(await layered(second)).join(" | ")}`);
    }
  }

  // Several devices caught by a box, which leaves its frame round them. The
  // frame is in the pane beside the drawing, and goes with them.
  await second.locator('[data-region="zoom-level"]').click();
  await second.locator(".cv-zoom-menu button", { hasText: /^50\s*%/ }).click();
  await settle(second);
  const emptyNear = (left, top) => second.evaluate(({ left, top }) => {
    const r = document.querySelector(".cv-canvas .react-flow").getBoundingClientRect();
    for (let y = r.y + top; y < r.bottom - 260; y += 8) for (let x = r.x + left; x < r.right - 200; x += 8) if (document.elementFromPoint(x, y)?.classList.contains("react-flow__pane")) return { x: Math.round(x), y: Math.round(y) };
    return null;
  }, { left, top });
  const corner = await emptyNear(60, 80);
  check("there is empty canvas to draw a box from", corner !== null);
  if (corner) {
    await second.mouse.move(corner.x, corner.y);
    await second.mouse.down();
    await second.mouse.move(corner.x + 420, corner.y + 260, { steps: 8 });
    await second.mouse.up();
    await settle(second);
    /** The frame's four edges less those of the devices it is round. */
    const off = () => second.evaluate(() => {
      const f = document.querySelector(".react-flow__nodesselection-rect")?.getBoundingClientRect();
      const caught = [...document.querySelectorAll(".react-flow__node.selected")].map((n) => n.getBoundingClientRect());
      if (!f || caught.length < 2) return null;
      return [f.left - Math.min(...caught.map((r) => r.left)), f.top - Math.min(...caught.map((r) => r.top)),
        f.right - Math.max(...caught.map((r) => r.right)), f.bottom - Math.max(...caught.map((r) => r.bottom))].map((n) => Math.round(n * 10) / 10);
    });
    const at0 = await off();
    const together = (o) => o !== null && o.every((n, i) => Math.abs(n - at0[i]) <= 1);
    check("a box leaves its frame round the devices it caught", at0 !== null && at0.every((n) => Math.abs(n) <= 3), JSON.stringify(at0));
    for (const by of ["the middle button", "the hand held with space", "a scroll"]) {
      const from = await emptyNear(420, 200);
      if (!at0 || !from) { check(`the frame, moved by ${by}: there is empty canvas to do it from`, false); continue; }
      if (by === "a scroll") await second.evaluate(() => window.__cvStore.getState().setSettings({ wheel: "scroll" }));
      await settle(second);
      await second.mouse.move(from.x, from.y);
      if (by === "the hand held with space") { await second.keyboard.down("Space"); await second.mouse.down(); }
      else if (by === "the middle button") await second.mouse.down({ button: "middle" });
      const apart = [];
      let slid = 0;
      for (let i = 1; i <= 14; i++) {
        if (by === "a scroll") await second.mouse.wheel(i % 4 ? 25 : -40, 30);
        else await second.mouse.move(from.x + i * 30, from.y + i * 22);
        await second.evaluate(() => new Promise((r) => requestAnimationFrame(() => r())));
        const o = await off();
        if (!together(o)) apart.push(o);
        if (await second.evaluate(() => document.querySelector(".cv-canvas .react-flow").hasAttribute("data-slid"))) slid++;
      }
      if (by === "the hand held with space") { await second.mouse.up(); await second.keyboard.up("Space"); }
      else if (by === "the middle button") await second.mouse.up({ button: "middle" });
      await settle(second);
      if (ENGINE === "webkit") check(`the page is slid while it is moved by ${by}`, slid > 0, `${slid} steps`);
      check(`moved by ${by}, the frame stays round its devices at every step`, apart.length === 0, `${apart.length} of 14 apart, as ${JSON.stringify(apart[0])}`);
      check(`and after it, moved by ${by}`, together(await off()), JSON.stringify(await off()));
    }
  }

  // One gesture right after another. The canvas is told of the first one's
  // end up to 150 ms late, in the middle of the second.
  const marks = () => second.evaluate(() => {
    const flow = document.querySelector(".cv-canvas .react-flow");
    return { moving: flow.hasAttribute("data-moving"), slid: flow.hasAttribute("data-slid"), dragging: flow.querySelector(".react-flow__pane").classList.contains("dragging") };
  });
  for (const [wheel, first] of [["scroll", "a drag"], ["scroll", "a scroll"], ["zoom", "a zoom"]]) {
    await second.evaluate((wheel) => window.__cvStore.getState().setSettings({ wheel }), wheel);
    await second.keyboard.press("Escape");
    await second.locator('[data-region="zoom-level"]').click();
    await second.locator(".cv-zoom-menu button", { hasText: /^50\s*%/ }).click();
    await settle(second);
    const from = await emptyNear(420, 200);
    const what = `a drag right after ${first}, the wheel set to ${wheel}`;
    if (!from) { check(`${what}: there is empty canvas to do it from`, false); continue; }
    await second.mouse.move(from.x, from.y);
    if (first === "a drag") {
      await second.mouse.down({ button: "middle" });
      await second.mouse.move(from.x + 40, from.y + 30, { steps: 2 });
      await second.mouse.up({ button: "middle" });
    } else await second.mouse.wheel(0, first === "a zoom" ? -60 : 30);
    await second.mouse.down({ button: "middle" });
    await second.mouse.move(from.x + 60, from.y + 40, { steps: 2 });
    await new Promise((r) => setTimeout(r, 400));
    await second.mouse.move(from.x + 120, from.y + 90, { steps: 4 });
    const held = await marks();
    await second.mouse.up({ button: "middle" });
    await settle(second);
    check(`${what}: goes on as a drag past the late end of the first`, held.moving && held.dragging && held.slid === (ENGINE === "webkit"), JSON.stringify(held));
    await until(marks, (m) => !m.moving && !m.slid && !m.dragging, { timeout: 5000 });
    const after = await marks();
    check(`${what}: and is over when it is let go`, !after.moving && !after.slid && !after.dragging, JSON.stringify(after));
  }
  // And a scroll right after a drag, which has no start of its own to tell.
  await second.evaluate(() => window.__cvStore.getState().setSettings({ wheel: "scroll" }));
  await settle(second);
  const spot = await emptyNear(420, 200);
  if (spot) {
    await second.mouse.move(spot.x, spot.y);
    await second.mouse.down({ button: "middle" });
    await second.mouse.move(spot.x + 40, spot.y + 30, { steps: 2 });
    await second.mouse.up({ button: "middle" });
    let lost = 0;
    for (let i = 0; i < 30; i++) {
      await second.mouse.wheel(6, 4);
      await new Promise((r) => setTimeout(r, 25));
      if (i >= 20 && !(await marks()).moving) lost++;
    }
    check("a scroll right after a drag keeps its marks past the late end of the drag", lost === 0, `${lost} of 10 steps without them`);
    await until(marks, (m) => !m.moving, { timeout: 5000 });
    check("and they are gone when it is over", !(await marks()).moving);
  }
  await second.close();
}

await browser.close();
if (failures) {
  console.log(`\n${failures} check(s) failed`);
  process.exit(1);
}
console.log(`\nall diagram layer checks passed (${ENGINE})`);
