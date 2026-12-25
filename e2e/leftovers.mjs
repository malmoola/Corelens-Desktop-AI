// What a drag draws goes when the drag is over, however it ended. Alignment
// guides:
// a mouse drag let go, and a touch drag that React Flow abandoned when a
// second finger came down (it sends the last position with `dragging: false`
// and never calls its drag-stop handler). A guide left behind stays on the
// canvas as a thin line, or a dot where it was short, until the app restarts.
// And a link's end dragged round a device: a gesture the system takes over
// ends in `pointercancel`, not `pointerup`, and the end, its port dots and its
// snap ring must not go on following the pointer. A selected device's band
// is drawn where the device is, not where a drag picked it up. And the box
// drawn on empty canvas to select goes when its press is cancelled or the
// window loses the pointer.
import { chromium, frames, settle, until } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const dev = (id, label, x, y) => ({
  id, type: "device", position: { x, y }, width: 76, height: 76,
  data: { label, deviceType: "access-switch", tags: [], addresses: [], locked: false, maintenance: false, showDetails: false },
});

const project = {
  meta: { id: "gd", name: "Guides", customer: "", site: "", ticket: "", engineer: "", description: "", createdAt: NOW, updatedAt: NOW, archived: false },
  documentVersion: 1,
  document: {
    nodes: [dev("a", "ANCHOR-A", 0, 0), dev("b", "ANCHOR-B", 300, 0), dev("m", "MOVER", 600, 160),
      { id: "memo", type: "note", position: { x: 150, y: 160 }, width: 76, height: 40, data: { title: "", body: "memo", variant: "sticky", fontSize: 12 } }],
    edges: [{
      id: "e1", source: "a", target: "b", sourceHandle: "b", targetHandle: "t", type: "live",
      data: { sourcePortLabel: "", targetPortLabel: "", label: "", pathType: "straight", direction: "none", width: 2, color: "#7c8fa3", enabled: true, maintenance: false, lineStyle: "solid", healthRule: { type: "manual", manualStatus: "unknown" } },
    }],
    probes: [], canvas: {},
  },
};

const browser = await chromium.launch();
const context = await browser.newContext({ viewport: { width: 1400, height: 900 }, hasTouch: true });
const page = await context.newPage();
await page.addInitScript(({ p }) => {
  localStorage.setItem("corelens.projects.v1", JSON.stringify({ [p.meta.id]: p }));
  let next = 1;
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__TAURI_INTERNALS__ = {
    transformCallback() { return next++; },
    invoke(cmd) {
      if (cmd === "plugin:event|listen") return Promise.resolve(next++);
      const meta = { id: p.meta.id, name: p.meta.name, customer: "", site: "", ticket: "", engineer: "", description: "", created_at: p.meta.createdAt, updated_at: p.meta.updatedAt, archived: false };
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

const named = (label) => page.locator(".react-flow__node", { hasText: label }).first();
const guides = () => page.locator(".cv-guide").count();
// A finger is Chromium's to send; WebKit on a desktop has none to be sent.
const cdp = process.env.BROWSER === "webkit" ? null : await context.newCDPSession(page);
const touch = (type, points) => cdp.send("Input.dispatchTouchEvent", { type, touchPoints: points.map(([x, y], id) => ({ x, y, id })) });

/** Drags MOVER by touch until it sits level with the anchors. */
async function touchIntoLine() {
  const anchor = await named("ANCHOR-A").boundingBox();
  const m = await named("MOVER").boundingBox();
  let at = [m.x + 38, m.y + 38];
  await touch("touchStart", [at]);
  const goal = anchor.y + 38 + 3;
  for (let i = 1; i <= 15; i++) {
    at = [m.x + 38 - i * 4, m.y + 38 + ((goal - (m.y + 38)) * i) / 15];
    await touch("touchMove", [at]);
    await settle(page);
  }
  // Measured and corrected: the drag starts only past a threshold, so
  // the device trails the finger.
  for (let i = 0; i < 6; i++) {
    await settle(page);
    const now = await named("MOVER").boundingBox();
    const dy = anchor.y + 2 - now.y;
    if (Math.abs(dy) < 1) break;
    at = [at[0], at[1] + dy];
    await touch("touchMove", [at]);
  }
  await settle(page);
  return at;
}

// --- a touch drag abandoned by a second finger --------------------------
if (cdp) {
  const at = await touchIntoLine();
  check("a guide shows while the device is level with others", (await guides()) >= 1, `${await guides()} guides`);
  // A second finger: React Flow abandons the drag.
  await touch("touchMove", [[at[0] + 2, at[1]], [at[0] + 200, at[1] + 120]]);
  await settle(page);
  await touch("touchEnd", []);
  await settle(page);
  check("no guide is left when a second finger ends the drag", (await guides()) === 0, `${await guides()} left`);
} else {
  // Put where the finger puts it, by the mouse: what follows starts there.
  const anchor = await named("ANCHOR-A").boundingBox();
  const m = await named("MOVER").boundingBox();
  await page.mouse.move(m.x + 38, m.y + 38);
  await page.mouse.down();
  await page.mouse.move(m.x + 38 - 60, anchor.y + 38 + 2, { steps: 15 });
  await page.mouse.up();
  await settle(page);
}

// --- a mouse drag let go -------------------------------------------------
{
  const anchor = await named("ANCHOR-B").boundingBox();
  const m = await named("MOVER").boundingBox();
  await page.mouse.move(m.x + 38, m.y + 38);
  await page.mouse.down();
  await page.mouse.move(m.x + 38 + 40, anchor.y + 38 + 140, { steps: 10 });
  await page.mouse.move(m.x + 38 + 60, anchor.y + 38 + 2, { steps: 12 });
  // Not until the page is at rest: near the canvas's edge a held device
  // scrolls the diagram for as long as it is held.
  check("a guide shows on a mouse drag", (await until(guides, (g) => g >= 1)) >= 1);
  await page.mouse.up();
  await settle(page);
  check("and goes when the mouse is let go", (await guides()) === 0, `${await guides()} left`);
}

// --- the window losing the pointer mid-drag -------------------------------
{
  const anchor = await named("ANCHOR-A").boundingBox();
  const m = await named("MOVER").boundingBox();
  await page.mouse.move(m.x + 38, m.y + 38);
  await page.mouse.down();
  await page.mouse.move(m.x + 38 + 30, anchor.y + 38 + 120, { steps: 8 });
  let py = anchor.y + 38 + 2;
  await page.mouse.move(m.x + 38 + 50, py, { steps: 10 });
  // Held at the canvas's edge the drag scrolls the diagram on every frame,
  // so the page never comes to rest: each step waits for frames drawn since
  // the last move instead.
  for (let i = 0; i < 6; i++) {
    await frames(page);
    const dy = anchor.y + 2 - (await named("MOVER").boundingBox()).y;
    if (Math.abs(dy) < 1) break;
    py += dy;
    await page.mouse.move(m.x + 38 + 50, py, { steps: 2 });
  }
  const shown = await until(guides, (g) => g >= 1);
  check("a guide shows before the window loses focus", shown >= 1, `${shown}`);
  // Where the diagram is scrolled to, and where the device is kept.
  const scrolled = () => page.evaluate(() => getComputedStyle(document.querySelector(".react-flow__viewport")).transform);
  const kept = () => page.evaluate(() => {
    const d = window.__cvStore.getState().doc;
    const mover = (d.pages ? Object.values(d.pages).flatMap((p) => p.nodes ?? []) : d.nodes).find((n) => n.id === "m");
    return `${Math.round(mover.position.x)},${Math.round(mover.position.y)}`;
  });
  const before = await kept();
  await page.evaluate(() => window.dispatchEvent(new Event("blur")));
  await settle(page);
  check("no guide outlives the window losing focus", (await guides()) === 0, `${await guides()} left`);
  // The device was held at the canvas's edge, where a drag scrolls the
  // diagram along. With the window gone nobody is holding it: the diagram
  // stops, and the device is put down where it was.
  const then = await scrolled();
  const put = await kept();
  await settle(page);
  check("the diagram stops scrolling once the window has lost focus", (await scrolled()) === then, `${then} -> ${await scrolled()}`);
  check("and the device is put down there", put !== before, `${before} -> ${put}`);
  await page.mouse.up();
  await settle(page);
  check("the button coming up later moves nothing", (await kept()) === put && (await scrolled()) === then, `${put} -> ${await kept()}`);
  // The drag scrolled the diagram while it was held at the edge, by an
  // amount that depends on how long that took. Fitted to the window again,
  // so what the next step clicks is on the screen.
  await page.evaluate(() => window.__cvStore.getState().requestFit());
  await settle(page);
}

// --- a drag that lines up and spaces evenly at once -------------------------
// A note shorter than the devices in the row, put with its middle level with
// theirs and as far after the last as that one is from the one before, is
// given two lines on one axis: the middle it lines up with and the one that
// says the gaps are equal. Both run from the row's first device: the same
// line, drawn twice, and none of either may be left behind.
{
  const a = await named("ANCHOR-A").boundingBox();
  const b = await named("ANCHOR-B").boundingBox();
  // The row: the anchors, and the device the drags above put in line with
  // them.
  const last = await named("MOVER").boundingBox();
  const s = await named("memo").boundingBox();
  const goal = () => ({ x: last.x + last.width + (last.x - (b.x + b.width)), y: a.y + a.height / 2 - s.height / 2 });
  let at = [s.x + s.width / 2, s.y + s.height / 2];
  await page.mouse.move(at[0], at[1]);
  await page.mouse.down();
  at = [goal().x + s.width / 2 + 20, goal().y + s.height / 2 + 40];
  await page.mouse.move(at[0], at[1], { steps: 12 });
  // Measured and corrected: the device trails the pointer by the drag's
  // threshold.
  for (let i = 0; i < 8; i++) {
    await settle(page);
    const now = await named("memo").boundingBox();
    const dx = goal().x + 1 - now.x;
    const dy = goal().y + 1 - now.y;
    if (Math.abs(dx) < 0.5 && Math.abs(dy) < 0.5) break;
    at = [at[0] + dx, at[1] + dy];
    await page.mouse.move(at[0], at[1], { steps: 2 });
  }
  await settle(page);
  const lines = () => page.locator(".cv-guide.is-horizontal").evaluateAll((els) => els.map((e) => Math.round(e.getBoundingClientRect().y)));
  const level = Math.round(a.y + a.height / 2);
  const held = await lines();
  check("in line and evenly spaced, the line shows through the middles", held.length >= 1 && held.every((y) => Math.abs(y - level) <= 1), JSON.stringify({ held, level }));
  // On a little, out of line, and back: the lines drawn change as it goes.
  for (const dy of [4, 12, 4, 0]) {
    await page.mouse.move(at[0] + dy, at[1] + dy, { steps: 2 });
    await settle(page);
  }
  await page.mouse.up();
  await settle(page);
  check("and none is left when the mouse is let go", (await guides()) === 0, `${await guides()} left: ${JSON.stringify(await lines())}`);
  // The note back where it was, and the diagram fitted to the window again,
  // for what follows.
  await page.keyboard.press("Control+z");
  await page.evaluate(() => window.__cvStore.getState().requestFit());
  await settle(page);
}

// --- Escape, and a cancelled gesture, while a device is held -----------------
for (const how of ["Escape", "pointercancel"]) {
  const anchor = await named("ANCHOR-B").boundingBox();
  const m = await named("MOVER").boundingBox();
  await page.mouse.move(m.x + m.width / 2, m.y + m.height / 2);
  await page.mouse.down();
  await page.mouse.move(m.x + m.width / 2 - 10, anchor.y + anchor.height / 2 + 140, { steps: 10 });
  let py = anchor.y + anchor.height / 2 + 2;
  await page.mouse.move(m.x + m.width / 2 - 30, py, { steps: 12 });
  await settle(page);
  // Measured and corrected until the device is level with the anchors.
  for (let i = 0; i < 6 && (await guides()) === 0; i++) {
    const dy = anchor.y - (await named("MOVER").boundingBox()).y;
    if (Math.abs(dy) < 1) break;
    py += dy;
    await page.mouse.move(m.x + m.width / 2 - 30, py, { steps: 2 });
    await settle(page);
  }
  check(`${how}: a guide shows on a mouse drag`, (await guides()) >= 1, `${await guides()}`);
  if (how === "Escape") await page.keyboard.press("Escape");
  else await page.evaluate(() => window.dispatchEvent(new PointerEvent("pointercancel", { bubbles: true, pointerId: 1, pointerType: "mouse" })));
  await settle(page);
  check(`${how}: the guides go`, (await guides()) === 0, `${await guides()} left`);
  if (how === "pointercancel") {
    // Nobody is holding the device any more: no guide is drawn for it again.
    await page.mouse.move(m.x + m.width / 2 - 32, py, { steps: 3 });
    await settle(page);
    check(`${how}: …and are not drawn again as the pointer moves`, (await guides()) === 0, `${await guides()} left`);
  }
  await page.mouse.up();
  await settle(page);
  check(`${how}: no guide is left once the button comes up`, (await guides()) === 0, `${await guides()} left`);
}
await page.evaluate(() => window.__cvStore.getState().requestFit());
await settle(page);

// --- a link's end, its drag cancelled -----------------------------------------
{
  // Clicked where the link itself is on top. A forced click at its middle
  // lands on whatever lies over that point, and the link is not selected.
  const open = await page.evaluate(() => {
    const path = document.querySelector('.cv-edge-hit path[data-id="e1"]');
    const length = path.getTotalLength();
    const toScreen = path.getScreenCTM();
    for (let i = 1; i < 40; i++) {
      const at = path.getPointAtLength((length * i) / 40).matrixTransform(toScreen);
      if (document.elementFromPoint(at.x, at.y) === path) return { x: at.x, y: at.y };
    }
    return null;
  });
  check("some part of the link is in the open to be clicked", open !== null);
  if (open) await page.mouse.click(open.x, open.y);
  await settle(page);
  const handles = page.locator(".cv-edge-endpoint");
  check("a selected link shows its end handles", (await handles.count()) >= 2, `${await handles.count()}`);
  const h = await handles.nth(1).boundingBox();
  const target = await named("MOVER").boundingBox();
  await page.mouse.move(h.x + h.width / 2, h.y + h.height / 2);
  await page.mouse.down();
  await page.mouse.move(target.x + target.width / 2, target.y + 4, { steps: 14 });
  await settle(page);
  const during = await page.locator(".cv-connection-snap").count();
  check("dragging the end onto a device snaps it there", during >= 1, `${during}`);
  // The system takes the gesture: no pointerup ever comes.
  await page.evaluate(() => window.dispatchEvent(new PointerEvent("pointercancel", { bubbles: true, pointerId: 1, pointerType: "mouse" })));
  await settle(page);
  check("a cancelled drag takes its snap ring away", (await page.locator(".cv-connection-snap").count()) === 0, `${await page.locator(".cv-connection-snap").count()} left`);
  check("and its port dots", (await page.locator(".cv-port-ticks").count()) === 0);
  const before = await page.locator('.react-flow__edge[data-id="e1"] .react-flow__edge-path').first().getAttribute("d");
  await page.mouse.move(200, 700, { steps: 6 });
  await settle(page);
  const after = await page.locator('.react-flow__edge[data-id="e1"] .react-flow__edge-path').first().getAttribute("d");
  check("and the end no longer follows the pointer", before === after, `${before} -> ${after}`);
  await page.mouse.up();
  await settle(page);
  const e1 = await page.evaluate(() => { const d = window.__cvStore.getState().doc; return (d.pages ? Object.values(d.pages).flatMap((p) => p.edges ?? []) : d.edges).find((e) => e.id === "e1"); });
  check("the link stays where it was", e1?.source === "a" && e1?.target === "b", JSON.stringify({ s: e1?.source, t: e1?.target }));
}

// --- a new link drawn from a ring band -------------------------------------
{
  const edges = () => page.evaluate(() => { const s = window.__cvStore.getState(); return s.doc.pages.find((p) => p.id === s.doc.activePageId).edges.length; });
  const drawn = () => page.locator(".cv-link-ghost, .cv-link-snap, .cv-link-band").count();
  /** Presses on ANCHOR-A's band, at the side named (a new place each time,
   *  so it is not the grip of a link drawn before), and drags to `to`. */
  const pressBand = async (to, side) => {
    await page.mouse.move(20, 600);
    const a = await named("ANCHOR-A").boundingBox();
    await page.mouse.move(a.x + a.width / 2, a.y + a.height / 2, { steps: 3 });
    await settle(page);
    const band = await page.locator(".cv-link-band.is-live").first().boundingBox();
    check("the device under the pointer shows its band", band !== null);
    if (!band) return false;
    const at = { bottom: [band.x + band.width / 2, band.y + band.height - 4], top: [band.x + band.width / 2, band.y + 4], left: [band.x + 4, band.y + band.height / 2] }[side];
    await page.mouse.move(at[0], at[1]);
    await settle(page);
    await page.mouse.down();
    await page.mouse.move(to.x, to.y, { steps: 10 });
    await settle(page);
    check("while drawn, a line follows the pointer", (await page.locator(".cv-link-ghost").count()) === 1);
    return true;
  };
  const b = await named("ANCHOR-B").boundingBox();
  let n0 = await edges();
  if (await pressBand({ x: b.x + b.width / 2, y: b.y + b.height / 2 }, "bottom")) {
    await page.mouse.up();
    await settle(page);
    check("let go on a device, a link is made", (await edges()) === n0 + 1);
    check("…and the line, the mark and the bands are gone", (await drawn()) === 0, `${await drawn()} left`);
  }
  n0 = await edges();
  if (await pressBand({ x: b.x + b.width / 2, y: b.y + b.height / 2 }, "top")) {
    await page.keyboard.press("Escape");
    await settle(page);
    check("Escape while drawing takes the line and the bands away", (await drawn()) === 0, `${await drawn()} left`);
    await page.mouse.up();
    await settle(page);
    check("…and makes nothing", (await edges()) === n0);
  }
  if (await pressBand({ x: b.x + b.width / 2, y: b.y + 300 }, "left")) {
    await page.mouse.up();
    await settle(page);
    check("let go on empty canvas, nothing is made", (await edges()) === n0);
    check("…and the line and the bands are gone", (await drawn()) === 0, `${await drawn()} left`);
  }
}

// --- a selected device's band, once it has been dragged -----------------------
// A selected device shows a faint band round it. It belongs to the device at
// rest: one drawn where the device was before a drag, a nudge or an arrange,
// is a ring of nothing left on the canvas.
/** Selection bands drawn away from the device they belong to. */
const strayBands = () => page.evaluate(() => [...document.querySelectorAll(".cv-link-band.is-selected")].filter((b) => {
  const r = b.getBoundingClientRect();
  const d = document.querySelector(`.react-flow__node[data-id="${CSS.escape(b.getAttribute("data-node"))}"]`)?.getBoundingClientRect();
  return !d || Math.abs(r.x + r.width / 2 - (d.x + d.width / 2)) > 2 || Math.abs(r.y + r.height / 2 - (d.y + d.height / 2)) > 2;
}).length);
/** How many pixels of two screenshots of one region differ. */
const differing = (a, b) => page.evaluate(async ([a, b]) => {
  const read = async (data) => {
    const bmp = await createImageBitmap(await (await fetch(`data:image/png;base64,${data}`)).blob());
    const cv = new OffscreenCanvas(bmp.width, bmp.height);
    const cx = cv.getContext("2d");
    cx.drawImage(bmp, 0, 0);
    return cx.getImageData(0, 0, bmp.width, bmp.height).data;
  };
  const [p, q] = [await read(a), await read(b)];
  let n = 0;
  for (let i = 0; i < p.length; i += 4) if (Math.abs(p[i] - q[i]) + Math.abs(p[i + 1] - q[i + 1]) + Math.abs(p[i + 2] - q[i + 2]) > 12) n++;
  return n;
}, [a.toString("base64"), b.toString("base64")]);
const selectNone = () => page.evaluate(() => window.__cvStore.getState().selectNone());
const pane = () => page.locator(".react-flow__pane").boundingBox();
/** Takes `label` by its middle and moves it down by `dy`, still held. */
async function holdAndMove(label, dy) {
  const m = await named(label).boundingBox();
  await page.mouse.move(m.x + m.width / 2, m.y + m.height / 2);
  await page.mouse.down();
  await page.mouse.move(m.x + m.width / 2 + 7, m.y + m.height / 2 + dy, { steps: 12 });
  await settle(page);
}
{
  await selectNone();
  await page.evaluate(() => window.__cvStore.getState().requestFit());
  await settle(page);
  await named("MOVER").click();
  await page.mouse.move(20, 600);
  await settle(page);
  const band = page.locator('.cv-link-band.is-selected[data-node="m"]');
  check("a selected device shows its band", (await band.count()) === 1, `${await band.count()}`);
  const r = await band.boundingBox();
  const was = { x: r.x - 8, y: r.y - 8, width: r.width + 16, height: r.height + 16 };
  const room = await pane();
  const m = await named("MOVER").boundingBox();
  await holdAndMove("MOVER", Math.min(220, room.y + room.height - 40 - (m.y + m.height)));
  check("while the device is held, no band is drawn away from it", (await strayBands()) === 0, `${await strayBands()}`);
  await page.mouse.up();
  await page.mouse.move(20, 600);
  await settle(page);
  check("once it is put down, no band is drawn away from it", (await strayBands()) === 0, `${await strayBands()}`);
  // Read from the pixels: where the device was looks the same as once
  // nothing at all is selected.
  const dropped = await page.screenshot({ clip: was });
  await selectNone();
  await settle(page);
  const clean = await page.screenshot({ clip: was });
  const n = await differing(dropped, clean);
  check("…and nothing is painted where it was", n === 0, `${n} pixels differ`);
}
{
  // Two selected devices dragged as one.
  await named("ANCHOR-B").click();
  await page.keyboard.down("Control");
  await named("MOVER").click();
  await page.keyboard.up("Control");
  await page.mouse.move(20, 600);
  await settle(page);
  check("two selected devices show their bands", (await page.locator(".cv-link-band.is-selected").count()) === 2);
  await holdAndMove("MOVER", -90);
  check("while two are held, no band is drawn away from them", (await strayBands()) === 0, `${await strayBands()}`);
  await page.mouse.up();
  await page.mouse.move(20, 600);
  await settle(page);
  check("once they are put down, no band is drawn away from them", (await strayBands()) === 0, `${await strayBands()}`);
  // Moved by the keyboard: the band goes with the device.
  await page.keyboard.press("Shift+ArrowRight");
  await page.keyboard.press("Shift+ArrowRight");
  await settle(page);
  check("nudged with the keyboard, no band is drawn away from them", (await strayBands()) === 0, `${await strayBands()}`);
  await selectNone();
  await settle(page);
}

// --- a selection box whose drag ends without the button coming up -----------
// The box drawn on empty canvas to catch devices goes when the press is
// over: a gesture the system takes over ends in `pointercancel`, and a
// button let go in another window never comes up here at all.
for (const how of ["pointercancel", "blur"]) {
  const room = await pane();
  const from = { x: room.x + 30, y: room.y + room.height - 150 };
  await page.mouse.move(from.x, from.y);
  await page.mouse.down();
  await page.mouse.move(from.x + 160, from.y + 90, { steps: 10 });
  await settle(page);
  const lasso = () => page.locator(".react-flow__selection").count();
  check(`${how}: a selection box is drawn while the button is held`, (await lasso()) === 1, `${await lasso()}`);
  // Taken to the canvas's edge, the box scrolls the diagram along on every
  // frame for as long as it is held.
  const scrolled = () => page.evaluate(() => getComputedStyle(document.querySelector(".react-flow__viewport")).transform);
  const still = await scrolled();
  await page.mouse.move(room.x + room.width - 5, from.y + 90, { steps: 4 });
  const moving = await until(scrolled, (t) => t !== still);
  check(`${how}: held at the edge, the box scrolls the diagram`, moving !== still, moving);
  if (how === "pointercancel") {
    await page.locator(".react-flow__pane").dispatchEvent("pointercancel", { bubbles: true, pointerId: 1, pointerType: "mouse", isPrimary: true });
  } else {
    await page.evaluate(() => window.dispatchEvent(new Event("blur")));
  }
  // Read over frames drawn since: a diagram scrolling by itself never
  // comes to rest.
  await frames(page, 3);
  const then = await scrolled();
  await frames(page, 30);
  check(`${how}: the diagram stops scrolling with the box gone`, (await scrolled()) === then, `${then} -> ${await scrolled()}`);
  // Back from the edge, where nothing scrolls whatever is still held.
  await page.mouse.move(from.x + 160, from.y + 90, { steps: 4 });
  await settle(page);
  check(`${how}: the selection box is gone`, (await lasso()) === 0, `${await lasso()} left`);
  await page.mouse.move(from.x + 260, from.y + 40, { steps: 4 });
  await settle(page);
  check(`${how}: …and does not follow the pointer after`, (await lasso()) === 0, `${await lasso()} left`);
  await page.mouse.up();
  await settle(page);
  await selectNone();
  await settle(page);
}

// --- nothing drawn as a dot ------------------------------------------------
{
  const sizes = await page.locator(".cv-guide").evaluateAll((els) => els.map((e) => [e.offsetWidth, e.offsetHeight]));
  check("no guide is ever a dot", sizes.every(([w, h]) => w > 2 || h > 2), JSON.stringify(sizes));
}

await browser.close();
console.log(failures ? `\n${failures} failed` : "\nall ok");
process.exit(failures ? 1 : 0);
