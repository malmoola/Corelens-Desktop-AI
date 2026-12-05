// Links meet a device on its ring, and stay there when an end is moved.
//
// What is checked, on the two-interconnects-and-a-chassis wiring from
// linkshots.mjs: every link end is on its device's ring; no two links at a
// device share an end; an orthogonal link has no slanted run; an end dragged
// by its handle slides round the ring and lands on it; an end dragged onto
// another device lands on that device's ring.
//
//     npm run dev
//     node e2e/ringends.mjs [outdir]
import { fixture, launch, open } from "./linkshots.mjs";

const out = process.argv[2] ?? null;
let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const browser = await launch();

/** Each link's plain geometry, read from the page: its ends, and whether
 *  every straight run is horizontal or vertical. */
const links = (page) => page.evaluate(() => {
  const s = window.__cvStore.getState();
  const pg = s.doc.pages.find((p) => p.id === s.doc.activePageId) ?? s.doc.pages[0];
  const centre = new Map(pg.nodes.map((n) => [n.id, { x: n.position.x + n.width / 2, y: n.position.y + n.height / 2, r: n.width / 2 + 6 }]));
  return pg.edges.map((e) => {
    const d = document.querySelector(`.react-flow__edge[data-id="${e.id}"] .react-flow__edge-path`)?.getAttribute("d") ?? "";
    // Corners only: M and L points, and a rounded corner's own corner (Q's
    // control point). Hops (A) sit on a run and do not move it.
    const pts = [];
    for (const t of d.match(/[MLQCA][^MLQCA]*/g) ?? []) {
      const n = (t.slice(1).match(/-?\d*\.?\d+/g) ?? []).map(Number);
      if (t[0] === "M" || t[0] === "L") pts.push([n[0], n[1]]);
      else if (t[0] === "Q") pts.push([n[0], n[1]]);
      else if (t[0] === "A") pts.push([n[5], n[6]]);
      else if (t[0] === "C") pts.push([n[4], n[5]]);
    }
    const square = pts.slice(1).every((p, i) => Math.abs(p[0] - pts[i][0]) < 0.6 || Math.abs(p[1] - pts[i][1]) < 0.6);
    const a = pts[0], b = pts[pts.length - 1];
    const cs = centre.get(e.source), ct = centre.get(e.target);
    return { id: e.id, source: e.source, target: e.target, start: a, end: b, square, d,
      startOff: Math.abs(Math.hypot(a[0] - cs.x, a[1] - cs.y) - cs.r), endOff: Math.abs(Math.hypot(b[0] - ct.x, b[1] - ct.y) - ct.r),
      anchors: [e.data.sourceAnchor ?? null, e.data.targetAnchor ?? null] };
  });
});

for (const type of ["bezier", "straight", "smoothstep", "step", "auto"]) {
  const page = await open(browser, fixture(type));
  const all = await links(page);
  const off = all.filter((l) => l.startOff > 1 || l.endOff > 1);
  check(`${type}: every link end is on its device's ring`, off.length === 0, JSON.stringify(off.map((l) => [l.id, l.startOff.toFixed(1), l.endOff.toFixed(1)])));
  const seen = new Map();
  const shared = [];
  for (const l of all) for (const [node, p] of [[l.source, l.start], [l.target, l.end]]) {
    const key = `${node}:${p[0].toFixed(1)},${p[1].toFixed(1)}`;
    if (seen.has(key)) shared.push([seen.get(key), l.id]);
    seen.set(key, l.id);
  }
  check(`${type}: no two links share an end on a device`, shared.length === 0, JSON.stringify(shared));
  if (type !== "bezier" && type !== "straight") {
    const slanted = all.filter((l) => !l.square);
    check(`${type}: no link has a slanted run`, slanted.length === 0, JSON.stringify(slanted.map((l) => [l.id, l.d])));
  }
  await page.close();
}

// ------------------------------------------------------------- moving an end
{
  const page = await open(browser, fixture("smoothstep"));
  const view = () => page.evaluate(() => {
    const m = new DOMMatrixReadOnly(getComputedStyle(document.querySelector(".react-flow__viewport")).transform);
    const b = document.querySelector(".react-flow__pane").getBoundingClientRect();
    return { k: m.a, x: b.x + m.e, y: b.y + m.f };
  });
  const v = await view();
  const screen = (fx, fy) => ({ x: v.x + fx * v.k, y: v.y + fy * v.k });
  const one = async (id) => (await links(page)).find((l) => l.id === id);

  /** Selects a link the way a person does: by clicking the middle of it. */
  const pick = async (id) => {
    const at = await page.evaluate((id) => {
      const path = document.querySelector(`.react-flow__edge[data-id="${id}"] .react-flow__edge-path`);
      const p = path.getPointAtLength(path.getTotalLength() / 2);
      const m = path.getScreenCTM();
      return { x: p.x * m.a + m.e, y: p.y * m.d + m.f };
    }, id);
    await page.mouse.click(at.x, at.y);
    await page.waitForTimeout(250);
  };

  // Select the link from Core 1 to Core 2 and take hold of its Core 1 end.
  await pick("cc");
  check("a selected link shows a handle at each end", (await page.locator(".cv-edge-endpoint").count()) === 2);
  const before = await one("cc");
  const grip = screen(before.start[0], before.start[1]);
  // Core 1 is at (80, 0): its centre is (118, 38). Round to the upper left.
  const centre = { x: 118, y: 38 };
  const mid = screen(centre.x - 60, centre.y - 20);
  const drop = screen(centre.x - 60, centre.y - 60);
  await page.mouse.move(grip.x, grip.y);
  await page.mouse.down();
  await page.mouse.move(mid.x, mid.y, { steps: 6 });
  await page.waitForTimeout(120);
  const during = await one("cc");
  check("while it is dragged, the end slides round the ring", during.startOff < 1.5 && during.start[0] < centre.x, JSON.stringify(during.start));
  check("…and the link stays square", during.square, during.d);
  await page.mouse.move(drop.x, drop.y, { steps: 6 });
  await page.mouse.up();
  await page.waitForTimeout(300);
  const after = await one("cc");
  check("let go, the end is on the ring where it was put", after.startOff < 1.5 && after.start[0] < centre.x && after.start[1] < centre.y, JSON.stringify(after.start));
  check("…on the diagonal the pointer was eased onto", Math.abs((centre.x - after.start[0]) - (centre.y - after.start[1])) < 1.5, JSON.stringify(after.start));
  check("…and that is what the document saved", after.anchors[0] !== null, JSON.stringify(after.anchors));
  check("…with the link still square", after.square, after.d);
  check("the other end, which nobody touched, still faces its device", after.endOff < 1.5, JSON.stringify(after.end));
  if (out) await page.locator(".react-flow").screenshot({ path: `${out}/end-moved.png` });

  // The saved end is a bearing from Core 1's centre: switched to cards it
  // meets the card's edge on that bearing, and back to glyphs the ring.
  const bearing = (p) => (Math.atan2(p[1] - centre.y, p[0] - centre.x) * 180) / Math.PI;
  const style = async (nodeStyle) => {
    await page.evaluate((nodeStyle) => window.__cvStore.getState().setCanvas({ nodeStyle }), nodeStyle);
    await page.waitForTimeout(300);
    return one("cc");
  };
  const asCard = await style("card");
  const asCardEdge = Math.max(Math.abs(asCard.start[0] - centre.x), Math.abs(asCard.start[1] - centre.y));
  check("switched to cards, the placed end keeps its bearing", Math.abs(bearing(asCard.start) - bearing(after.start)) < 1, `${bearing(asCard.start).toFixed(2)} vs ${bearing(after.start).toFixed(2)}`);
  check("…on the card's edge, not off it", Math.abs(asCardEdge - 38) < 1, JSON.stringify(asCard.start));
  const asGlyph = await style("glyph");
  check("back to glyphs, it keeps its bearing", Math.abs(bearing(asGlyph.start) - bearing(after.start)) < 1, `${bearing(asGlyph.start).toFixed(2)} vs ${bearing(after.start).toFixed(2)}`);
  check("…and is on the ring again", asGlyph.startOff < 1.5, JSON.stringify(asGlyph.start));
  check("…and the document's anchor was not rewritten", JSON.stringify(asGlyph.anchors[0]) === JSON.stringify(after.anchors[0]), JSON.stringify([asGlyph.anchors[0], after.anchors[0]]));

  // Undo puts it back.
  await page.keyboard.press("Control+z");
  await page.waitForTimeout(300);
  const undone = await one("cc");
  check("undo puts the end back", undone.anchors[0] === null && Math.abs(undone.start[0] - before.start[0]) < 1, JSON.stringify(undone.start));

  // Take the FI2 end of the Core 1 – FI2 link (u2) over to the blade chassis.
  await pick("u2");
  const u2 = await one("u2");
  const from = screen(u2.end[0], u2.end[1]);
  // The blade chassis is at (300, 420): centre (338, 458).
  const onto = screen(338 + 10, 458 - 30);
  await page.mouse.move(from.x, from.y);
  await page.mouse.down();
  await page.mouse.move(onto.x, onto.y, { steps: 12 });
  await page.waitForTimeout(150);
  await page.mouse.up();
  await page.waitForTimeout(300);
  const moved = await one("u2");
  check("an end dragged onto another device moves to it", moved.target === "bc", moved.target);
  check("…and lands on that device's ring", moved.endOff < 1.5, JSON.stringify(moved.end));
  check("…with the link still square", moved.square, moved.d);
  await page.close();
}

// ------------------------------------------------------------- a new link, from the ring band
{
  const page = await open(browser, fixture("smoothstep"));
  const errors = [];
  page.on("console", (m) => { if (/\b008\b/.test(m.text())) errors.push(m.text()); });
  const view = await page.evaluate(() => {
    const m = new DOMMatrixReadOnly(getComputedStyle(document.querySelector(".react-flow__viewport")).transform);
    const b = document.querySelector(".react-flow__pane").getBoundingClientRect();
    return { k: m.a, x: b.x + m.e, y: b.y + m.f };
  });
  const screen = (fx, fy) => ({ x: view.x + fx * view.k, y: view.y + fy * view.k });
  const ring = (cx, cy, deg, r = 44) => screen(cx + Math.cos((deg * Math.PI) / 180) * r, cy + Math.sin((deg * Math.PI) / 180) * r);
  const count = () => page.evaluate(() => window.__cvStore.getState().doc.pages[0].edges.length);
  const drawnCount = () => page.evaluate(() => document.querySelectorAll(".react-flow__edge").length);
  const countBefore = await count();
  check("every link of the document is drawn after open", (await drawnCount()) === countBefore, `${await drawnCount()} vs ${countBefore}`);

  // ESX 1 is at (240, 640): centre (278, 678). ESX 2 at (380, 640): centre (418, 678).
  const s1 = { x: 278, y: 678 }, s2 = { x: 418, y: 678 };
  const start = ring(s1.x, s1.y, 30);
  await page.mouse.move(start.x - 30, start.y + 30);
  await page.mouse.move(start.x, start.y, { steps: 4 });
  await page.waitForTimeout(150);
  const band = await page.locator('.cv-link-band.is-live[data-node="s1"]').count();
  check("the device under the pointer shows its ring band", band === 1);
  const handlesHidden = await page.evaluate(() => [...document.querySelectorAll('.react-flow__node[data-id="s1"] .react-flow__handle')].every((h) => getComputedStyle(h).visibility === "hidden" && getComputedStyle(h).pointerEvents === "none"));
  check("…and its four handles stay hidden and untouchable", handlesHidden);
  const bandOnRing = await page.evaluate(() => {
    const el = document.querySelector('.cv-link-band.is-live[data-node="s1"]');
    return { rx: Number(el.getAttribute("rx")), cx: Number(el.getAttribute("cx")) };
  });
  check("…which sits on the ring, not on four dots", Math.abs(bandOnRing.rx - 42) < 0.6 && Math.abs(bandOnRing.cx - 278) < 0.6, JSON.stringify(bandOnRing));
  await page.mouse.down();
  const end = ring(s2.x, s2.y, 200);
  await page.mouse.move(end.x, end.y, { steps: 14 });
  await page.waitForTimeout(120);
  check("while it is drawn, a line follows the pointer", (await page.locator(".cv-link-ghost").count()) === 1);
  check("…and the ring it will land on is marked", (await page.locator(".cv-link-snap").count()) === 1);
  await page.mouse.up();
  await page.waitForTimeout(400);
  check("a link drawn from 30° on one ring to 200° on another is made", (await count()) === countBefore + 1);
  check("…and the line and the mark are gone", (await page.locator(".cv-link-ghost, .cv-link-snap").count()) === 0);
  const all = await links(page);
  const fresh = all[all.length - 1];
  const deg = (p, c) => (Math.atan2(p[1] - c.y, p[0] - c.x) * 180) / Math.PI;
  check("…and starts at 30° on the first ring", Math.abs(deg(fresh.start, s1) - 30) < 1 && fresh.startOff < 1.5, JSON.stringify(fresh.start));
  check("…and ends at 200° on the other", Math.abs(((deg(fresh.end, s2) + 360) % 360) - 200) < 1 && fresh.endOff < 1.5, JSON.stringify(fresh.end));
  check("…with both ends saved", fresh.anchors[0] !== null && fresh.anchors[1] !== null, JSON.stringify(fresh.anchors));
  const selected = await page.evaluate(() => window.__cvStore.getState().selectedEdgeId);
  check("…and the new link is selected", selected === fresh.id, String(selected));
  await page.keyboard.press("Control+z");
  await page.waitForTimeout(300);
  check("one Undo takes the link away", (await count()) === countBefore, `${await count()}`);

  // Let go on the middle of the other device, which is where anyone aims:
  // that end is left for the layout to place.
  const a = ring(s1.x, s1.y, 0);
  await page.mouse.move(a.x, a.y, { steps: 3 });
  await page.waitForTimeout(150);
  await page.mouse.down();
  const mid = screen(s2.x, s2.y);
  await page.mouse.move(mid.x, mid.y, { steps: 12 });
  await page.mouse.up();
  await page.waitForTimeout(400);
  check("a new link let go on the middle of a device connects to it", (await count()) === countBefore + 1);
  const all2 = await links(page);
  const fresh2 = all2[all2.length - 1];
  check("…and meets both devices on their rings", fresh2.startOff < 1.5 && fresh2.endOff < 1.5, JSON.stringify([fresh2.start, fresh2.end]));
  check("…with the end let go on the middle left to the layout", fresh2.anchors[1] === null, JSON.stringify(fresh2.anchors));

  // Let go on empty canvas: nothing.
  const n0 = await count();
  await page.mouse.move(a.x, a.y, { steps: 3 });
  await page.waitForTimeout(150);
  await page.mouse.down();
  const empty = screen(s1.x + 60, s1.y + 200);
  await page.mouse.move(empty.x, empty.y, { steps: 8 });
  await page.mouse.up();
  await page.waitForTimeout(300);
  check("a new link let go on empty canvas makes nothing", (await count()) === n0);
  // Let go on its own device: nothing.
  await page.mouse.move(a.x, a.y, { steps: 3 });
  await page.waitForTimeout(150);
  await page.mouse.down();
  const own = screen(s1.x, s1.y);
  await page.mouse.move(own.x, own.y, { steps: 8 });
  await page.mouse.up();
  await page.waitForTimeout(300);
  check("a new link let go on its own device makes nothing", (await count()) === n0);

  // The drawn links follow the document after a resize and a renamed device.
  await page.evaluate(() => {
    const s = window.__cvStore.getState();
    s.onNodesChange([{ type: "dimensions", id: "s2", dimensions: { width: 96, height: 96 }, setAttributes: true, resizing: false }]);
    s.updateNodeData("s1", { label: "ESX 1 with a much longer name than before" });
  });
  await page.waitForTimeout(500);
  check("after a resize and a renamed device, every link is still drawn", (await drawnCount()) === (await count()), `${await drawnCount()} vs ${await count()}`);
  check("…and React Flow reported no missing handle", errors.length === 0, errors.join(" | ").slice(0, 300));
  await page.close();
}

// ------------------------------------------------------------- any link's end, through the band
{
  const page = await open(browser, fixture("bezier"));
  const view = await page.evaluate(() => {
    const m = new DOMMatrixReadOnly(getComputedStyle(document.querySelector(".react-flow__viewport")).transform);
    const b = document.querySelector(".react-flow__pane").getBoundingClientRect();
    return { k: m.a, x: b.x + m.e, y: b.y + m.f };
  });
  const screen = (fx, fy) => ({ x: view.x + fx * view.k, y: view.y + fy * view.k });
  const one = async (id) => (await links(page)).find((l) => l.id === id);
  const past = () => page.evaluate(() => window.__cvStore.getState().past.length);
  const count = () => page.evaluate(() => window.__cvStore.getState().doc.pages[0].edges.length);
  const deg = (p, c) => (Math.atan2(p[1] - c.y, p[0] - c.x) * 180) / Math.PI;
  const c1 = { x: 118, y: 38 };
  // Nothing selected: the link from Core 1 to Core 2 has no grips of its own.
  await page.mouse.click(view.x + 5, view.y + 900 * view.k);
  await page.waitForTimeout(200);
  check("an unselected link shows no end handles", (await page.locator(".cv-edge-endpoint").count()) === 0);
  const before = await one("cc");
  const grip = screen(before.start[0], before.start[1]);
  await page.mouse.move(screen(c1.x, c1.y).x, screen(c1.x, c1.y).y, { steps: 3 });
  await page.waitForTimeout(150);
  check("pointed at, a device shows a grip on every link end it has", (await page.locator('.cv-link-grip[data-node="c1"]').count()) === 3, `${await page.locator('.cv-link-grip[data-node="c1"]').count()}`);
  const cursor = await page.evaluate(() => getComputedStyle(document.querySelector(".cv-link-grip")).cursor);
  check("…with a grab cursor", cursor === "grab", cursor);

  // A press that does not move commits nothing.
  const p0 = await past();
  await page.mouse.move(grip.x, grip.y);
  await page.waitForTimeout(80);
  await page.mouse.down();
  await page.mouse.up();
  await page.waitForTimeout(250);
  check("a press on an end that does not move commits nothing", (await past()) === p0, `${p0} -> ${await past()}`);
  check("…and moves no end", JSON.stringify((await one("cc")).anchors) === JSON.stringify(before.anchors));

  // Dragged from where it is round to 90°, the bottom of the ring.
  await page.mouse.click(view.x + 5, view.y + 900 * view.k);
  await page.mouse.move(screen(c1.x, c1.y).x, screen(c1.x, c1.y).y, { steps: 3 });
  await page.waitForTimeout(150);
  await page.mouse.move(grip.x, grip.y);
  await page.waitForTimeout(80);
  await page.mouse.down();
  const bottom = screen(c1.x + 3, c1.y + 44 + 10);
  await page.mouse.move(bottom.x, bottom.y, { steps: 10 });
  await page.waitForTimeout(100);
  await page.mouse.up();
  await page.waitForTimeout(300);
  const moved = await one("cc");
  check("an unselected link's end is dragged round the ring to 90°", Math.abs(deg(moved.start, c1) - 90) < 1 && moved.startOff < 1.5, JSON.stringify(moved.start));
  check("…and saved", moved.anchors[0] !== null && moved.source === "c1", JSON.stringify(moved.anchors));
  check("…as one step", (await past()) === p0 + 1, `${p0} -> ${await past()}`);
  await page.keyboard.press("Control+z");
  await page.waitForTimeout(300);
  const undone = await one("cc");
  check("…and one Undo puts it back", undone.anchors[0] === null && Math.abs(undone.start[0] - before.start[0]) < 1 && Math.abs(undone.start[1] - before.start[1]) < 1, JSON.stringify(undone.start));

  // The blade chassis with eight ends: Alt and a press on one of them
  // draws a new link instead of taking the end.
  await page.evaluate(() => {
    const s = window.__cvStore.getState();
    const e = (id, source, target) => ({ id, source, target, type: "live", data: { sourcePortLabel: "", targetPortLabel: "", label: "", pathType: "bezier", enabled: true, maintenance: false, healthRule: { type: "manual", manualStatus: "unknown" } } });
    s.addEdge(e("d3", "bc", "s1"));
    s.addEdge(e("d4", "bc", "s2"));
  });
  await page.waitForTimeout(400);
  const bc = { x: 338, y: 458 };
  await page.mouse.click(view.x + 5, view.y + 900 * view.k);
  await page.mouse.move(screen(bc.x, bc.y).x, screen(bc.x, bc.y).y, { steps: 3 });
  await page.waitForTimeout(150);
  const bcGrips = await page.locator('.cv-link-grip[data-node="bc"]').count();
  check("a device with eight link ends shows eight grips", bcGrips === 8, `${bcGrips}`);
  const g = await page.locator('.cv-link-grip[data-node="bc"]').first();
  const gEdge = await g.getAttribute("data-edge");
  const gb = await g.boundingBox();
  const gBefore = await one(gEdge);
  const n0 = await count();
  await page.mouse.move(gb.x + gb.width / 2, gb.y + gb.height / 2);
  await page.waitForTimeout(80);
  await page.keyboard.down("Alt");
  await page.mouse.down();
  const c2m = screen(558, 38);
  await page.mouse.move(c2m.x, c2m.y, { steps: 12 });
  await page.mouse.up();
  await page.keyboard.up("Alt");
  await page.waitForTimeout(400);
  check("Alt with a press on an end draws a new link", (await count()) === n0 + 1, `${n0} -> ${await count()}`);
  const gAfter = await one(gEdge);
  check("…and leaves the end under it where it was", JSON.stringify(gAfter.anchors) === JSON.stringify(gBefore.anchors) && gAfter.source === gBefore.source && gAfter.target === gBefore.target);

  // At a selected device's corner, the press resizes it.
  await page.mouse.click(screen(c1.x, c1.y).x, screen(c1.x, c1.y).y);
  await page.waitForTimeout(250);
  const w0 = await page.evaluate(() => window.__cvStore.getState().doc.pages[0].nodes.find((n) => n.id === "c1").width);
  const corner = await page.locator('.react-flow__node[data-id="c1"] .react-flow__resize-control.handle.bottom.right').boundingBox();
  const n1 = await count();
  await page.mouse.move(corner.x + corner.width / 2, corner.y + corner.height / 2, { steps: 2 });
  await page.waitForTimeout(100);
  await page.mouse.down();
  await page.mouse.move(corner.x + 40, corner.y + 40, { steps: 8 });
  await page.mouse.up();
  await page.waitForTimeout(300);
  const w1 = await page.evaluate(() => window.__cvStore.getState().doc.pages[0].nodes.find((n) => n.id === "c1").width);
  check("at a selected device's corner, the press resizes it", w1 > w0 + 10, `${w0} -> ${w1}`);
  check("…and draws no link", (await count()) === n1);
  await page.close();
}

await browser.close();
console.log(failures === 0 ? "\nall passed" : `\n${failures} failed`);
process.exit(failures === 0 ? 0 : 1);
