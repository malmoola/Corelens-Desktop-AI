// What a drag draws goes when the drag is over, however it ended. Alignment
// guides:
// a mouse drag let go, and a touch drag that React Flow abandoned when a
// second finger came down (it sends the last position with `dragging: false`
// and never calls its drag-stop handler). A guide left behind stays on the
// canvas as a thin line, or a dot where it was short, until the app restarts.
// And a link's end dragged round a device: a gesture the system takes over
// ends in `pointercancel`, not `pointerup`, and the end, its port dots and its
// snap ring must not go on following the pointer.
import { chromium } from "playwright";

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
    nodes: [dev("a", "ANCHOR-A", 0, 0), dev("b", "ANCHOR-B", 300, 0), dev("m", "MOVER", 600, 160)],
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
await page.locator(".cv-project-open").first().click();
await page.waitForTimeout(900);

const named = (label) => page.locator(".react-flow__node", { hasText: label }).first();
const guides = () => page.locator(".cv-guide").count();
const cdp = await context.newCDPSession(page);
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
    await page.waitForTimeout(16);
  }
  // Measured and corrected: the drag starts only past a threshold, so
  // the device trails the finger.
  for (let i = 0; i < 6; i++) {
    await page.waitForTimeout(100);
    const now = await named("MOVER").boundingBox();
    const dy = anchor.y + 2 - now.y;
    if (Math.abs(dy) < 1) break;
    at = [at[0], at[1] + dy];
    await touch("touchMove", [at]);
  }
  await page.waitForTimeout(200);
  return at;
}

// --- a touch drag abandoned by a second finger --------------------------
{
  const at = await touchIntoLine();
  check("a guide shows while the device is level with others", (await guides()) >= 1, `${await guides()} guides`);
  // A second finger: React Flow abandons the drag.
  await touch("touchMove", [[at[0] + 2, at[1]], [at[0] + 200, at[1] + 120]]);
  await page.waitForTimeout(30);
  await touch("touchEnd", []);
  await page.waitForTimeout(500);
  check("no guide is left when a second finger ends the drag", (await guides()) === 0, `${await guides()} left`);
}

// --- a mouse drag let go -------------------------------------------------
{
  const anchor = await named("ANCHOR-B").boundingBox();
  const m = await named("MOVER").boundingBox();
  await page.mouse.move(m.x + 38, m.y + 38);
  await page.mouse.down();
  await page.mouse.move(m.x + 38 + 40, anchor.y + 38 + 140, { steps: 10 });
  await page.mouse.move(m.x + 38 + 60, anchor.y + 38 + 2, { steps: 12 });
  await page.waitForTimeout(200);
  check("a guide shows on a mouse drag", (await guides()) >= 1);
  await page.mouse.up();
  await page.waitForTimeout(400);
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
  for (let i = 0; i < 6; i++) {
    await page.waitForTimeout(100);
    const dy = anchor.y + 2 - (await named("MOVER").boundingBox()).y;
    if (Math.abs(dy) < 1) break;
    py += dy;
    await page.mouse.move(m.x + 38 + 50, py, { steps: 2 });
  }
  await page.waitForTimeout(150);
  check("a guide shows before the window loses focus", (await guides()) >= 1, `${await guides()}`);
  // Where the diagram is scrolled to, and where the device is kept.
  const scrolled = () => page.evaluate(() => getComputedStyle(document.querySelector(".react-flow__viewport")).transform);
  const kept = () => page.evaluate(() => {
    const d = window.__cvStore.getState().doc;
    const mover = (d.pages ? Object.values(d.pages).flatMap((p) => p.nodes ?? []) : d.nodes).find((n) => n.id === "m");
    return `${Math.round(mover.position.x)},${Math.round(mover.position.y)}`;
  });
  const before = await kept();
  await page.evaluate(() => window.dispatchEvent(new Event("blur")));
  await page.waitForTimeout(300);
  check("no guide outlives the window losing focus", (await guides()) === 0, `${await guides()} left`);
  // The device was held at the canvas's edge, where a drag scrolls the
  // diagram along. With the window gone nobody is holding it: the diagram
  // stops, and the device is put down where it was.
  const then = await scrolled();
  const put = await kept();
  await page.waitForTimeout(700);
  check("the diagram stops scrolling once the window has lost focus", (await scrolled()) === then, `${then} -> ${await scrolled()}`);
  check("and the device is put down there", put !== before, `${before} -> ${put}`);
  await page.mouse.up();
  await page.waitForTimeout(300);
  check("the button coming up later moves nothing", (await kept()) === put && (await scrolled()) === then, `${put} -> ${await kept()}`);
  // The drag scrolled the diagram while it was held at the edge, by an
  // amount that depends on how long that took. Fitted to the window again,
  // so what the next step clicks is on the screen.
  await page.evaluate(() => window.__cvStore.getState().requestFit());
  await page.waitForTimeout(600);
}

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
  await page.waitForTimeout(300);
  const handles = page.locator(".cv-edge-endpoint");
  check("a selected link shows its end handles", (await handles.count()) >= 2, `${await handles.count()}`);
  const h = await handles.nth(1).boundingBox();
  const target = await named("MOVER").boundingBox();
  await page.mouse.move(h.x + h.width / 2, h.y + h.height / 2);
  await page.mouse.down();
  await page.mouse.move(target.x + target.width / 2, target.y + 4, { steps: 14 });
  await page.waitForTimeout(150);
  const during = await page.locator(".cv-connection-snap").count();
  check("dragging the end onto a device snaps it there", during >= 1, `${during}`);
  // The system takes the gesture: no pointerup ever comes.
  await page.evaluate(() => window.dispatchEvent(new PointerEvent("pointercancel", { bubbles: true, pointerId: 1, pointerType: "mouse" })));
  await page.waitForTimeout(200);
  check("a cancelled drag takes its snap ring away", (await page.locator(".cv-connection-snap").count()) === 0, `${await page.locator(".cv-connection-snap").count()} left`);
  check("and its port dots", (await page.locator(".cv-port-ticks").count()) === 0);
  const before = await page.locator('.react-flow__edge[data-id="e1"] .react-flow__edge-path').first().getAttribute("d");
  await page.mouse.move(200, 700, { steps: 6 });
  await page.waitForTimeout(150);
  const after = await page.locator('.react-flow__edge[data-id="e1"] .react-flow__edge-path').first().getAttribute("d");
  check("and the end no longer follows the pointer", before === after, `${before} -> ${after}`);
  await page.mouse.up();
  await page.waitForTimeout(300);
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
    await page.waitForTimeout(150);
    const band = await page.locator(".cv-link-band.is-live").first().boundingBox();
    check("the device under the pointer shows its band", band !== null);
    if (!band) return false;
    const at = { bottom: [band.x + band.width / 2, band.y + band.height - 4], top: [band.x + band.width / 2, band.y + 4], left: [band.x + 4, band.y + band.height / 2] }[side];
    await page.mouse.move(at[0], at[1]);
    await page.waitForTimeout(80);
    await page.mouse.down();
    await page.mouse.move(to.x, to.y, { steps: 10 });
    await page.waitForTimeout(100);
    check("while drawn, a line follows the pointer", (await page.locator(".cv-link-ghost").count()) === 1);
    return true;
  };
  const b = await named("ANCHOR-B").boundingBox();
  let n0 = await edges();
  if (await pressBand({ x: b.x + b.width / 2, y: b.y + b.height / 2 }, "bottom")) {
    await page.mouse.up();
    await page.waitForTimeout(200);
    check("let go on a device, a link is made", (await edges()) === n0 + 1);
    check("…and the line, the mark and the bands are gone", (await drawn()) === 0, `${await drawn()} left`);
  }
  n0 = await edges();
  if (await pressBand({ x: b.x + b.width / 2, y: b.y + b.height / 2 }, "top")) {
    await page.keyboard.press("Escape");
    await page.waitForTimeout(150);
    check("Escape while drawing takes the line and the bands away", (await drawn()) === 0, `${await drawn()} left`);
    await page.mouse.up();
    await page.waitForTimeout(200);
    check("…and makes nothing", (await edges()) === n0);
  }
  if (await pressBand({ x: b.x + b.width / 2, y: b.y + 300 }, "left")) {
    await page.mouse.up();
    await page.waitForTimeout(200);
    check("let go on empty canvas, nothing is made", (await edges()) === n0);
    check("…and the line and the bands are gone", (await drawn()) === 0, `${await drawn()} left`);
  }
}

// --- nothing drawn as a dot ------------------------------------------------
{
  const sizes = await page.locator(".cv-guide").evaluateAll((els) => els.map((e) => [e.offsetWidth, e.offsetHeight]));
  check("no guide is ever a dot", sizes.every(([w, h]) => w > 2 || h > 2), JSON.stringify(sizes));
}

await browser.close();
console.log(failures ? `\n${failures} failed` : "\nall ok");
process.exit(failures ? 1 : 0);
