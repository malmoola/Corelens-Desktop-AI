// A link drawn by hand, wherever it is taken from and let go.
//
// Devices as the palette makes them, each with its class's ports. A link is
// dragged from the top, the right, the bottom and the left of a device's
// ring to a device below it, beside it and above it, and let go on that
// device's middle, on its ring at the far side and at a side, just inside
// its ring on the near side, and on its name. Every drag makes a link; the
// link leaves its device by the side facing the other and arrives by the
// side facing back, through neither; and it names no port, since nobody
// gave one. The same for an end moved by its grip on to another device, and
// for the steps the guide gives on a page with nothing drawn on it. An end
// let go on the middle of its own device is placed for it too. And a
// second link is drawn from where the first one ends: the first is not
// taken to the second device instead. And the end a link was dragged from
// is nobody's choice of place: moved to the other side of its neighbour, by
// hand or by a layout, its device is left by the side that faces it now,
// while an end put on a point of a ring stays there until it is let go.
//
//     npm run dev
//     node e2e/handlinks.mjs
import { launch, open } from "./linkshots.mjs";
import { settle } from "./harness.mjs";

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const browser = await launch();

const byHand = () => {
  const dev = (id, label, deviceType, x, y, portCount, portNaming) => ({
    id, type: "device", position: { x, y }, width: 76, height: 76,
    data: { label, deviceType, tags: [], addresses: [], locked: false, maintenance: false, showDetails: false, portCount, portNaming },
  });
  return {
    meta: { id: "by-hand", name: "Drawn by hand", customer: "", site: "", ticket: "", engineer: "", description: "", createdAt: 1756000000000, updatedAt: 1756000000000, archived: false },
    documentVersion: 1,
    document: {
      nodes: [
        dev("src", "LAB-RTR", "router", 300, 300, 4, "Port {n}"),
        dev("below", "LAB-ACC", "access-switch", 300, 520, 48, "Port {n}"),
        dev("beside", "LAB-FW", "firewall", 520, 300, 8, "Port {n}"),
        dev("above", "LAB-SRV", "server", 300, 80, 2, "NIC {n}"),
      ],
      edges: [], probes: [], canvas: {},
    },
  };
};

/** Two frames: what a press or a release set off has been drawn. */
const frames = (page) => page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));

// ------------------------------------------------------------- every point of the ring, every place on the device
{
  const page = await open(browser, byHand(), { width: 1500, height: 1000 });
  const view = () => page.evaluate(() => {
    const m = new DOMMatrixReadOnly(getComputedStyle(document.querySelector(".react-flow__viewport")).transform);
    const b = document.querySelector(".react-flow__pane").getBoundingClientRect();
    return { k: m.a, x: b.x + m.e, y: b.y + m.f, pane: { x: b.x, y: b.y, w: b.width, h: b.height } };
  });
  const count = () => page.evaluate(() => window.__cvStore.getState().doc.pages[0].edges.length);
  const zoomTo = async (percent) => {
    await page.locator('[data-region="zoom-level"]').click();
    await page.locator(".cv-zoom-menu button", { hasText: new RegExp(`^${percent} %`) }).click();
    await settle(page);
  };
  /** Brings a point of the page to the middle of the canvas, with the hand. */
  const centreOn = async (fx, fy) => {
    const v = await view();
    const at = { x: v.x + fx * v.k, y: v.y + fy * v.k };
    const mid = { x: v.pane.x + v.pane.w / 2, y: v.pane.y + v.pane.h / 2 };
    if (Math.hypot(mid.x - at.x, mid.y - at.y) < 4) return;
    const grab = { x: v.pane.x + 30, y: v.pane.y + v.pane.h - 30 };
    await page.keyboard.down("Space");
    await page.mouse.move(grab.x, grab.y);
    await page.mouse.down();
    await page.mouse.move(grab.x + (mid.x - at.x), grab.y + (mid.y - at.y), { steps: 6 });
    await page.mouse.up();
    await page.keyboard.up("Space");
    await settle(page);
  };
  /** Presses on the band of `from`'s device at one point of the page and
   *  lets go at another. */
  const drag = async (v, node, from, to) => {
    const s = (p) => ({ x: v.x + p.x * v.k, y: v.y + p.y * v.k });
    const a = s(from), b = s(to);
    await page.mouse.move(a.x, a.y, { steps: 3 });
    await page.locator(`.cv-link-band.is-live[data-node="${node}"]`).waitFor({ state: "attached", timeout: 10_000 });
    await page.mouse.down();
    await page.mouse.move(b.x, b.y, { steps: 8 });
    await frames(page);
    await page.mouse.up();
    await frames(page);
  };
  /** A link as the page holds it and as it is drawn, once its line has
   *  stopped changing: its port names, its placed ends, the side of each
   *  device it meets, and how much of its line lies inside either device's
   *  drawing. `over`: while an end is held over another device, that device. */
  const read = (id, over) => page.evaluate(async ([id, over]) => {
    const frame = () => new Promise((done) => requestAnimationFrame(done));
    const line = () => document.querySelector(`.react-flow__edge[data-id="${id}"] .react-flow__edge-path`);
    let was = null, same = 0;
    for (let i = 0; i < 120 && same < 3; i++) {
      await frame();
      const d = line()?.getAttribute("d") ?? null;
      same = d !== null && d === was ? same + 1 : 0;
      was = d;
    }
    const pg = window.__cvStore.getState().doc.pages[0];
    const e = pg.edges.find((x) => x.id === id);
    const path = line();
    if (!e || !path) return null;
    const len = path.getTotalLength();
    const pts = [];
    for (let l = 0; l <= len; l += 2) { const p = path.getPointAtLength(l); pts.push([p.x, p.y]); }
    const last = path.getPointAtLength(len);
    const box = (nid) => { const n = pg.nodes.find((x) => x.id === nid); return { x: n.position.x, y: n.position.y, w: n.width, h: n.height }; };
    const inside = (b, p) => p[0] > b.x + 2 && p[0] < b.x + b.w - 2 && p[1] > b.y + 2 && p[1] < b.y + b.h - 2;
    const side = (b, p) => { const dx = p[0] - (b.x + b.w / 2), dy = p[1] - (b.y + b.h / 2); return Math.abs(dx) > Math.abs(dy) ? (dx > 0 ? "r" : "l") : (dy > 0 ? "b" : "t"); };
    const sb = box(e.source), tb = box(over ?? e.target);
    return {
      source: e.source, target: e.target,
      ports: [e.data.sourcePortLabel ?? "", e.data.targetPortLabel ?? ""],
      anchors: [e.data.sourceAnchor ?? null, e.data.targetAnchor ?? null],
      sides: side(sb, pts[0]) + side(tb, [last.x, last.y]),
      through: pts.filter((p) => inside(sb, p) || inside(tb, p)).length,
    };
  }, [id, over ?? null]);
  const lastId = () => page.evaluate(() => { const es = window.__cvStore.getState().doc.pages[0].edges; return es[es.length - 1]?.id ?? null; });
  const C = { src: { x: 338, y: 338 }, below: { x: 338, y: 558 }, beside: { x: 558, y: 338 }, above: { x: 338, y: 118 } };
  // The side each end takes when the link faces its devices, source then target.
  const FACING = { below: "bt", beside: "rl", above: "tb" };
  // Two units inside the ring, which is 44 from the middle.
  const DOTS = { top: [0, -42], right: [42, 0], bottom: [0, 42], left: [-42, 0] };
  const nameOf = async (id) => {
    const v = await view();
    const r = await page.locator(`.react-flow__node[data-id="${id}"] .cv-glyph-label`).boundingBox();
    return { x: (r.x + r.width / 2 - v.x) / v.k, y: (r.y + r.height / 2 - v.y) / v.k };
  };

  const ALL = ["its middle", "its ring, far side", "its ring, at a side", "just inside its ring", "its name"];
  for (const [percent, targets, places] of [
    [100, ["below", "beside", "above"], ALL],
    [50, ["below", "beside", "above"], ["its middle", "its ring, far side", "its name"]],
    [200, ["beside"], ["its middle", "just inside its ring"]],
  ]) {
    await zoomTo(percent);
    const unmade = [], named = [], turned = [], crossing = [];
    let drawn = 0;
    for (const to of targets) {
      await centreOn((C.src.x + C[to].x) / 2, (C.src.y + C[to].y) / 2 + 10);
      const v = await view();
      const u = { x: Math.sign(C[to].x - C.src.x), y: Math.sign(C[to].y - C.src.y) };
      const drops = {
        "its middle": C[to],
        "its ring, far side": { x: C[to].x + u.x * 42, y: C[to].y + u.y * 42 },
        "its ring, at a side": { x: C[to].x + u.y * 42, y: C[to].y + u.x * 42 },
        "just inside its ring": { x: C[to].x - u.x * 39, y: C[to].y - u.y * 39 },
        "its name": await nameOf(to),
      };
      for (const [dot, [dx, dy]] of Object.entries(DOTS)) {
        for (const where of places) {
          const what = `${dot} to ${to}, ${where}`;
          const n0 = await count();
          await drag(v, "src", { x: C.src.x + dx, y: C.src.y + dy }, drops[where]);
          drawn += 1;
          if ((await count()) !== n0 + 1) {
            unmade.push(what);
            await page.keyboard.press("Escape");
            await frames(page);
            continue;
          }
          const link = await read(await lastId());
          if (!link || link.source !== "src" || link.target !== to) unmade.push(`${what}: ${JSON.stringify(link)}`);
          else {
            if (link.ports.some((p) => p !== "")) named.push(`${what}: ${link.ports.join(" / ")}`);
            if (link.sides !== FACING[to]) turned.push(`${what}: ${link.sides}`);
            if (link.through > 0) crossing.push(`${what}: ${link.through}`);
          }
          await page.keyboard.press("Control+z");
          await page.waitForFunction((n) => window.__cvStore.getState().doc.pages[0].edges.length === n, n0);
        }
      }
    }
    const said = (list) => `${list.length} of ${drawn}: ${list.slice(0, 6).join("; ")}`;
    check(`at ${percent} %, a link dragged from any point of a ring and let go anywhere on another device is made`, unmade.length === 0, said(unmade));
    check(`at ${percent} %, …and names no port, none having been given`, named.length === 0, said(named));
    check(`at ${percent} %, …and meets each device on the side facing the other`, turned.length === 0, said(turned));
    check(`at ${percent} %, …and runs through neither device`, crossing.length === 0, said(crossing));
  }

  // The band is as wide where it is pressed as it is drawn, on screen: twelve
  // pixels, and less only on a device drawn small, which keeps a middle to
  // be moved by. It used to be twelve of the page's units whatever the zoom:
  // half of that at 50 %, and at 35 % a strip four pixels wide.
  for (const [percent, wide] of [[50, 9.9], [100, 12], [200, 12]]) {
    await zoomTo(percent);
    await centreOn(C.src.x, C.src.y);
    const v = await view();
    const mid = { x: v.x + C.src.x * v.k, y: v.y + C.src.y * v.k };
    await page.mouse.move(mid.x - 4, mid.y + 4, { steps: 2 });
    await page.locator('.cv-link-band.is-live[data-node="src"]').waitFor({ state: "attached", timeout: 10_000 });
    await settle(page);
    const got = await page.evaluate(([x, y, far]) => {
      let n = 0;
      for (let r = 0; r < far; r += 0.25) if (document.elementFromPoint(x - r * Math.SQRT1_2, y - r * Math.SQRT1_2)?.classList.contains("cv-link-band")) n += 1;
      return n / 4;
    }, [mid.x, mid.y, 60 * v.k]);
    check(`at ${percent} %, the band a link is drawn from is ${wide} pixels wide to press on`, Math.abs(got - wide) <= 1.5, `${got}`);
  }

  // A drawn shape's band is on its outline and as wide, whatever the size and
  // the proportions it is drawn at. A cloud's was stretched with the cloud:
  // on one three times its size, thirty-six pixels, half of them inside it;
  // and a diamond's was drawn inside the shape, not along its sides.
  {
    await zoomTo(100);
    await page.evaluate(() => {
      const s = window.__cvStore.getState();
      const add = (id, deviceType, x, y, w, h) => s.addNode({ id, type: "device", position: { x, y }, width: w, height: h, data: { label: "", deviceType, tags: [], addresses: [], locked: false, maintenance: false, showDetails: false } });
      add("big", "cloud", 2000, 0, 600, 300);
      add("flat", "cloud", 2000, 600, 400, 90);
      add("tip", "diamond", 2000, 1000, 160, 160);
      add("oval", "circle", 2000, 1400, 300, 160);
      add("box", "rounded", 2000, 1800, 240, 120);
      s.selectNone();
    });
    for (const [id, cx, cy] of [["big", 2300, 150], ["flat", 2200, 645], ["tip", 2080, 1080], ["oval", 2150, 1480], ["box", 2120, 1860]]) {
      await centreOn(cx, cy);
      const v = await view();
      await page.mouse.move(v.x + cx * v.k, v.y + cy * v.k, { steps: 2 });
      await page.locator(`.cv-link-band.is-live[data-node="${id}"]`).waitFor({ state: "attached", timeout: 10_000 });
      await settle(page);
      // How far the band's edges are from the outline, across it at eight
      // points of it.
      const got = await page.evaluate(async ([id, v]) => {
        const { canvasShapeOf, projectToOutline } = await import("/src/lib/linkLayout.ts");
        const { outlineDistance } = await import("/src/lib/ringHit.ts");
        const n = window.__cvStore.getState().doc.pages[0].nodes.find((x) => x.id === id);
        const s = canvasShapeOf("glyph")(n);
        const c = { x: s.x + s.w / 2, y: s.y + s.h / 2 };
        const out = [];
        for (let i = 0; i < 8; i++) {
          const a = (i * Math.PI) / 4 + 0.2;
          const toward = (r) => ({ x: c.x + Math.cos(a) * r, y: c.y + Math.sin(a) * r });
          const q = projectToOutline(s, toward(1000));
          const turn = (d) => { const p = projectToOutline(s, { x: c.x + Math.cos(a + d) * 1000, y: c.y + Math.sin(a + d) * 1000 }); return p; };
          const p1 = turn(-0.02), p2 = turn(0.02);
          const l = Math.hypot(p2.x - p1.x, p2.y - p1.y);
          const m = { x: (p2.y - p1.y) / l, y: -(p2.x - p1.x) / l };
          let inside = 0, outside = 0;
          for (let r = -30; r <= 30; r += 0.5) {
            const p = { x: q.x + m.x * r, y: q.y + m.y * r };
            if (!document.elementFromPoint(v.x + p.x * v.k, v.y + p.y * v.k)?.classList.contains("cv-link-band")) continue;
            if (outlineDistance(s, p) > 0) outside += 0.5; else inside += 0.5;
          }
          out.push([inside, outside]);
        }
        return out;
      }, [id, v]);
      // Eight inside and four outside; a fold of the cloud, seen across, is
      // a little more.
      const right = got.filter(([i, o]) => Math.abs(i - 8) <= 1.5 && Math.abs(o - 4) <= 1.5).length;
      check(`the band of a drawn shape (${id}) is on its outline, eight pixels inside and four out`, right >= 7 && got.every(([i, o]) => i + o < 20), JSON.stringify(got));
    }
    for (let i = 0; i < 5; i++) await page.keyboard.press("Control+z");
    await page.waitForFunction(() => window.__cvStore.getState().doc.pages[0].nodes.length === 4);
  }

  // Let go on the ring at the side facing the device it came from, an end
  // is placed there. The end it was dragged from is not: a link has to be
  // pressed out of some point of the ring, and kept there it stayed on that
  // side when its device was moved to the other side of its neighbour.
  {
    await zoomTo(100);
    await centreOn(448, 348);
    const v = await view();
    const n0 = await count();
    const at = (c, deg) => ({ x: c.x + Math.cos((deg * Math.PI) / 180) * 42, y: c.y + Math.sin((deg * Math.PI) / 180) * 42 });
    await drag(v, "src", at(C.src, 30), at(C.beside, 200));
    const link = (await count()) === n0 + 1 ? await read(await lastId()) : null;
    check("a link drawn from a point on the facing side of one ring to a point on the facing side of another keeps the point it was let go at", Boolean(link) && link.anchors[1] !== null && link.sides === "rl" && link.through === 0, JSON.stringify(link));
    check("…and leaves the end it was dragged from to be placed", Boolean(link) && link.anchors[0] === null, JSON.stringify(link?.anchors));
    check("…and still names no port", Boolean(link) && link.ports.every((p) => p === ""), JSON.stringify(link?.ports));
    await page.keyboard.press("Control+z");
    await page.waitForFunction((n) => window.__cvStore.getState().doc.pages[0].edges.length === n, n0);
  }

  // An end moved by its grip on to the middle of another device goes to
  // that device and is left to be placed, as a new link let go there is.
  await zoomTo(100);
  await centreOn(448, 338);
  await page.evaluate(() => {
    window.__cvStore.getState().addEdge({ id: "moved", source: "src", target: "beside", type: "live",
      data: { sourcePortLabel: "", targetPortLabel: "", label: "", pathType: "bezier", enabled: true, maintenance: false, healthRule: { type: "manual", manualStatus: "unknown" } } });
  });
  await settle(page);
  // Selected by name: where the line runs is what is being changed here.
  const pick = async (id) => {
    await page.evaluate((id) => window.__cvStore.getState().selectOnly(null, id), id);
    await page.locator(".cv-edge-endpoint").nth(1).waitFor({ state: "attached", timeout: 10_000 });
    await settle(page);
  };
  /** Takes the link's target end by its grip to a point of the page; what
   *  was drawn while it was held there. */
  const moveEnd = async (to, over) => {
    await page.keyboard.press("Escape");
    await pick("moved");
    const v = await view();
    const g = await page.locator(".cv-edge-endpoint").nth(1).boundingBox();
    const onto = { x: v.x + to.x * v.k, y: v.y + to.y * v.k };
    await page.mouse.move(g.x + g.width / 2, g.y + g.height / 2);
    await page.mouse.down();
    await page.mouse.move(onto.x, onto.y, { steps: 14 });
    const during = await read("moved", over);
    await page.mouse.up();
    await settle(page);
    return during;
  };
  for (const [percent, to, facing] of [[100, "above", "tb"], [50, "below", "bt"], [100, "above", "tb"], [50, "beside", "rl"]]) {
    await zoomTo(percent);
    await centreOn(338, 338);
    const during = await moveEnd(C[to], to);
    const after = await read("moved");
    check(`at ${percent} %, an end moved by its grip on to the middle of another device goes to it`, after?.target === to, JSON.stringify(after));
    check("…and is left to be placed, on the side facing the link's other end", after?.anchors[1] === null && after?.sides === facing && after?.through === 0, JSON.stringify(after));
    check("…where it was shown while it was held there", during?.sides[1] === facing[1], JSON.stringify(during));
    check("…and takes no port, none having been pointed at", after?.ports[1] === "", JSON.stringify(after?.ports));
  }
  // On its name, which hangs right under its ring and within reach of it,
  // and on the lower half of its drawing, near the ports along the bottom
  // of a flat one: the device is meant, and the link comes from above.
  for (const [what, dy] of [["its name", null], ["the lower half of its drawing", 23]]) {
    await moveEnd(C.above, "above");
    const onto = dy === null ? await nameOf("below") : { x: C.below.x, y: C.below.y + dy };
    const during = await moveEnd(onto, "below");
    const after = await read("moved");
    check(`an end moved by its grip on to another device, let go on ${what}, is placed for it on the side facing the link's other end`, after?.target === "below" && after?.anchors[1] === null && after?.sides === "bt" && after?.through === 0, JSON.stringify(after));
    check("…where it was shown while it was held there, with no port named", during?.sides[1] === "t" && after?.ports[1] === "", JSON.stringify([during, after?.ports]));
  }
  // On the line under the name, which zoomed out is as near the ring as the
  // name is; and a new link let go there the same.
  {
    await page.evaluate(() => window.__cvStore.getState().updateNodeData("below", { showDetails: true, addresses: [{ id: "a1", label: "Mgmt", address: "192.0.2.17", isPrimary: true }] }));
    await zoomTo(50);
    await centreOn(338, 338);
    const line = async () => {
      const v = await view();
      const r = await page.locator('.react-flow__node[data-id="below"] .cv-glyph-addr').boundingBox();
      return { x: (r.x + r.width / 2 - v.x) / v.k, y: (r.y + 2 - v.y) / v.k };
    };
    await moveEnd(C.above, "above");
    const during = await moveEnd(await line(), "below");
    const after = await read("moved");
    check("an end let go on another device's address is placed for it on the side facing the link's other end", after?.target === "below" && after?.anchors[1] === null && after?.sides === "bt" && after?.through === 0, JSON.stringify(after));
    check("…where it was shown while it was held there", during?.sides[1] === "t", JSON.stringify(during));
    await page.keyboard.press("Escape");
    const n0 = await count();
    await drag(await view(), "src", { x: C.src.x + 42, y: C.src.y }, await line());
    const made = (await count()) === n0 + 1 ? await read(await lastId()) : null;
    check("and so is a new link's", made?.target === "below" && made?.anchors[1] === null && made?.sides === "bt" && made?.through === 0, JSON.stringify(made));
    check("(the line lets the pointer through again after)", (await page.evaluate(() => getComputedStyle(document.querySelector('.react-flow__node[data-id="below"] .cv-glyph-addr')).pointerEvents)) === "none");
  }

  // The band a link itself is pressed by: twelve pixels across the line on
  // screen at any zoom, and where two lie over each other, the nearer line's.
  {
    for (const percent of [50, 100, 200]) {
      await zoomTo(percent);
      await centreOn(338, 448);
      await page.keyboard.press("Escape");
      await page.mouse.move(5, 5);
      await settle(page);
      await page.waitForTimeout(200);
      const got = await page.evaluate(() => {
        const own = [...document.querySelectorAll(".cv-edge-hit path")];
        const line = own.find((p) => p.dataset.id === "moved");
        const m = line.getScreenCTM();
        const mid = line.getPointAtLength(line.getTotalLength() / 2).matrixTransform(m);
        let n = 0;
        for (let d = -30; d <= 30; d += 0.25) if (document.elementsFromPoint(mid.x + d, mid.y).includes(line)) n += 1;
        return n / 4;
      });
      check(`at ${percent} %, the band a link is pressed by is twelve pixels wide`, Math.abs(got - 12) <= 1, `${got}`);
    }
    await zoomTo(50);
    await centreOn(338, 448);
    const two = await page.evaluate(() => window.__cvStore.getState().doc.pages[0].edges.filter((e) => e.source === "src" && e.target === "below").map((e) => e.id));
    // As orthogonal links, whose lanes are a few units apart.
    await page.evaluate((ids) => { for (const id of ids) window.__cvStore.getState().updateEdgeData(id, { pathType: "step" }); }, two);
    await settle(page);
    const wrong = [];
    let apart = 0;
    for (const id of two) {
      const at = await page.evaluate((id) => {
        const line = document.querySelector(`.cv-edge-hit path[data-id="${id}"]`);
        const p = line.getPointAtLength(line.getTotalLength() / 2).matrixTransform(line.getScreenCTM());
        return { x: p.x, y: p.y };
      }, id);
      apart = Math.abs(at.x - apart);
      await page.mouse.move(at.x + 25, at.y, { steps: 2 });
      await page.mouse.move(at.x, at.y, { steps: 3 });
      await frames(page);
      await page.mouse.down();
      await page.mouse.up();
      await frames(page);
      const chosen = await page.evaluate(() => window.__cvStore.getState().selectedEdgeId);
      if (chosen !== id) wrong.push(`${id}: ${chosen}`);
      await page.keyboard.press("Escape");
    }
    check("(two links side by side, nearer each other than a band is wide)", two.length === 2 && apart > 1 && apart < 12, `${two.length}, ${apart}`);
    check("a press on the line of either is that link's", wrong.length === 0, wrong.join("; "));
    await page.keyboard.press("Control+z");
    await settle(page);
  }

  // Let go on that device's ring, the end stays where it was put, as it
  // does on its own device: here the far side of the device beside.
  await zoomTo(100);
  await centreOn(448, 338);
  await moveEnd({ x: C.above.x, y: C.above.y }, "above");
  await moveEnd({ x: C.beside.x + 43, y: C.beside.y }, "beside");
  const placed = await read("moved");
  check("an end let go on another device's ring is placed there, wherever on it", placed?.target === "beside" && placed?.anchors[1] !== null && placed?.sides[1] === "r", JSON.stringify(placed));

  // Let go on the middle of the device it is already on, the end is placed
  // for it as well, on the side facing the link's other end: a little right
  // of the middle, at it, and a little left, none of them a point anyone chose.
  for (const [dx, dy] of [[5, -3], [0, 0], [-6, 4]]) {
    await moveEnd({ x: C.beside.x + 43, y: C.beside.y }, "beside");
    const held = await moveEnd({ x: C.beside.x + dx, y: C.beside.y + dy }, "beside");
    const after = await read("moved");
    check(`an end let go ${dx},${dy} from the middle of its own device stays on it and is left to be placed`, after?.target === "beside" && after?.anchors[1] === null, JSON.stringify(after));
    check("…on the side facing the link's other end, the line through neither device", after?.sides === "rl" && after?.through === 0, JSON.stringify(after));
    check("…where it was shown while it was held there", held?.sides[1] === "l", JSON.stringify(held));
  }

  // A second link from where the first one ends. A device above two others:
  // the first link is dragged from the bottom of its ring to the one below,
  // and ends at the bottom of the ring; the second is dragged from that
  // same point to the one below on the right.
  await page.keyboard.press("Escape");
  await page.evaluate(() => {
    const s = window.__cvStore.getState();
    s.select(null, null);
    s.selectNone();
    s.addNode({ id: "right", type: "device", position: { x: 520, y: 560 }, width: 76, height: 76,
      data: { label: "LAB-ACC-2", deviceType: "access-switch", tags: [], addresses: [], locked: false, maintenance: false, showDetails: false, portCount: 48, portNaming: "Port {n}" } });
  });
  await settle(page);
  const R = { x: 558, y: 598 };
  const linksOf = () => page.evaluate(() => window.__cvStore.getState().doc.pages[0].edges
    .filter((e) => e.id !== "moved").map((e) => ({ id: e.id, source: e.source, target: e.target, anchors: [e.data.sourceAnchor ?? null, e.data.targetAnchor ?? null] })));
  for (const [percent, first] of [[100, "bottom"], [100, "top"], [50, "bottom"]]) {
    await zoomTo(percent);
    await centreOn(430, 450);
    const v = await view();
    const n0 = (await linksOf()).length;
    const [dx, dy] = DOTS[first];
    await drag(v, "src", { x: C.src.x + dx, y: C.src.y + dy }, C.below);
    const one = (await linksOf()).at(-1);
    const drawn = await read(one?.id);
    check(`at ${percent} %, a link from the ${first} of a device to the one below ends at the bottom of its ring, where it was placed for it`, (await linksOf()).length === n0 + 1 && drawn?.sides === "bt" && one.anchors[0] === null, JSON.stringify([one, drawn]));
    // The very point the first link ends at.
    await drag(v, "src", { x: C.src.x, y: C.src.y + 42 }, R);
    const all = await linksOf();
    const two = all.at(-1);
    check(`at ${percent} %, a second link dragged from where it ends to another device is made`, all.length === n0 + 2 && two?.source === "src" && two?.target === "right", JSON.stringify(all));
    check("…and the first is as it was, on the device it was drawn to", JSON.stringify(all.find((e) => e.id === one.id)) === JSON.stringify(one), JSON.stringify([one, all.find((e) => e.id === one.id)]));
    const second = all.length === n0 + 2 ? await read(two.id) : null;
    check("…the second leaving by the side facing its own device, naming no port", second?.sides[0] === "b" && second?.through === 0 && second?.ports.every((p) => p === ""), JSON.stringify(second));
    // The end under the pointer is still taken hold of to be slid round
    // the ring it is on: from the bottom of it round to its left.
    {
      const s = (p) => ({ x: v.x + p.x * v.k, y: v.y + p.y * v.k });
      const on = (deg) => s({ x: C.src.x + Math.cos((deg * Math.PI) / 180) * 44, y: C.src.y + Math.sin((deg * Math.PI) / 180) * 44 });
      const before = await linksOf();
      await page.mouse.move(on(90).x, on(90).y - 2 * v.k, { steps: 3 });
      await page.locator('.cv-link-band.is-live[data-node="src"]').waitFor({ state: "attached", timeout: 10_000 });
      await page.mouse.down();
      for (const deg of [105, 120, 135, 150, 165, 180]) await page.mouse.move(on(deg).x, on(deg).y, { steps: 3 });
      await frames(page);
      await page.mouse.up();
      await frames(page);
      const slid = await linksOf();
      const changed = slid.filter((e, i) => JSON.stringify(e) !== JSON.stringify(before[i]));
      // On the left of the ring: at its middle, or on the port drawn beside it.
      check(`at ${percent} %, dragged along the ring instead, an end that was there is slid round it and no link is made`,
        slid.length === before.length && changed.length === 1 && changed[0].source === "src" && changed[0].anchors[0] !== null && changed[0].anchors[0].x < 0.15 && Math.abs(changed[0].anchors[0].y - 0.5) < 0.15, JSON.stringify(changed));
      await page.keyboard.press("Control+z");
      await frames(page);
    }
    for (let i = 0; i < 2; i++) await page.keyboard.press("Control+z");
    await page.waitForFunction((n) => window.__cvStore.getState().doc.pages[0].edges.filter((e) => e.id !== "moved").length === n, n0);
  }
  await page.close();
}

// ------------------------------------------------------------- after the devices move
// A server drawn above its switch and linked from the bottom of its own
// ring, one link let go on the switch's middle; and a second server whose
// link was put on a point of the switch's ring. Then the servers go below.
{
  const project = byHand();
  const node = (id) => project.document.nodes.find((n) => n.id === id);
  node("above").position = { x: 200, y: 80 };
  node("beside").position = { x: 420, y: 80 };
  node("beside").data = { ...node("above").data, label: "LAB-SRV-2" };
  node("src").position = { x: 300, y: 300 };
  node("src").data = { ...node("below").data, label: "LAB-DIST" };
  node("below").position = { x: 300, y: 560 };
  const page = await open(browser, project, { width: 1500, height: 1000 });
  const point = (id, dx, dy) => page.evaluate(([id, dx, dy]) => {
    const m = new DOMMatrixReadOnly(getComputedStyle(document.querySelector(".react-flow__viewport")).transform);
    const b = document.querySelector(".react-flow__pane").getBoundingClientRect();
    const n = window.__cvStore.getState().doc.pages[0].nodes.find((x) => x.id === id);
    return { x: b.x + m.e + (n.position.x + 38 + dx) * m.a, y: b.y + m.f + (n.position.y + 38 + dy) * m.a };
  }, [id, dx, dy]);
  const dragTo = async (a, b) => {
    await page.mouse.move(a.x, a.y, { steps: 3 });
    await settle(page);
    await page.mouse.down();
    await page.mouse.move(b.x, b.y, { steps: 12 });
    await frames(page);
    await page.mouse.up();
    await settle(page);
  };
  await dragTo(await point("above", 0, 42), await point("src", 0, 0));
  await dragTo(await point("beside", 0, 42), await point("src", 24, -35));
  const ends = () => page.evaluate(() => {
    const pg = window.__cvStore.getState().doc.pages[0];
    return Object.fromEntries(pg.edges.map((e) => {
      const line = document.querySelector(`.react-flow__edge[data-id="${e.id}"] .react-flow__edge-path`);
      const len = line.getTotalLength();
      const side = (id, p) => { const n = pg.nodes.find((x) => x.id === id); const dx = p.x - n.position.x - 38, dy = p.y - n.position.y - 38; return Math.abs(dx) > Math.abs(dy) ? (dx > 0 ? "r" : "l") : (dy > 0 ? "b" : "t"); };
      return [e.source, { sides: side(e.source, line.getPointAtLength(0)) + side(e.target, line.getPointAtLength(len)), put: [Boolean(e.data.sourceAnchor), Boolean(e.data.targetAnchor)] }];
    }));
  });
  const first = await ends();
  check("two servers above a switch are linked to it from the bottom of their rings", first.above?.sides === "bt" && first.beside?.sides === "bt", JSON.stringify(first));
  check("only the end let go on a point of a ring is one that was put there", JSON.stringify([first.above?.put, first.beside?.put]) === JSON.stringify([[false, false], [false, true]]), JSON.stringify(first));

  // One of them dragged to the other side of the switch by hand.
  await dragTo(await point("above", 0, 0), await point("src", -110, 230));
  const moved = await ends();
  check("a server dragged below its switch is left by the top, and the switch by the bottom", moved.above?.sides === "tb", JSON.stringify(moved));
  // Both of them, as a layout does it: every device put somewhere else.
  await page.evaluate(() => window.__cvStore.getState().flowLayout());
  await settle(page);
  const where = await page.evaluate(() => Object.fromEntries(window.__cvStore.getState().doc.pages[0].nodes.map((n) => [n.id, n.position.y])));
  check("(Arrange by layer puts both servers under the switch)", where.above > where.src + 76 && where.beside > where.src + 76, JSON.stringify(where));
  const arranged = await ends();
  check("after Arrange by layer, a link leaves its server by the side facing the switch", arranged.above?.sides === "tb" && arranged.beside?.sides[0] === "t", JSON.stringify(arranged));
  check("…and the end put on the switch's ring by hand is where it was put", arranged.beside?.sides[1] === "t" && arranged.beside.put[1], JSON.stringify(arranged));

  // Let go from the page's menu, that end swings round there and then.
  // Wherever the canvas is bare: the arranged page takes its corners too.
  const bare = await page.evaluate(() => {
    const r = document.querySelector(".react-flow__pane").getBoundingClientRect();
    for (let y = r.top + 60; y < r.bottom - 60; y += 17) for (let x = r.right - 40; x > r.left; x -= 23) {
      if (document.elementFromPoint(x, y)?.classList.contains("react-flow__pane")) return { x, y };
    }
    return null;
  });
  await page.mouse.click(bare.x, bare.y, { button: "right" });
  await settle(page);
  await page.locator(".cv-menu button", { hasText: /^Let every link follow its devices$/ }).click();
  await settle(page);
  const freed = await ends();
  check("Let every link follow its devices puts every end on the side facing the other device at once", freed.above?.sides === "tb" && freed.beside?.sides === "tb" && !freed.beside.put[1], JSON.stringify(freed));
  const said = await page.evaluate(() => window.__cvStore.getState().statusMessage);
  check("…and says how many it let go", /^1 link released\./.test(said ?? ""), said);
  await page.keyboard.press("Control+z");
  await settle(page);
  const back = await ends();
  check("…which one Undo takes back", back.beside?.sides[1] === "t" && back.beside.put[1], JSON.stringify(back));
  await page.close();
}

// ------------------------------------------------------------- the guide's own steps, from the palette
// On a page nothing is drawn on yet: four shapes dragged from the palette,
// then, zoomed out, a link dragged from the edge of each device's box to
// the middle of another. The last is taken from the top of a device where
// a link already ends: it is a new link all the same.
{
  const page = await open(browser, byHand(), { width: 1600, height: 1000 });
  await page.evaluate(() => window.__cvStore.getState().closeProject());
  await settle(page);
  await page.evaluate(() => window.__cvStore.getState().createProject({ name: "Drawn from the palette" }));
  await page.waitForSelector(".react-flow__pane");
  await settle(page);
  const pane = await page.locator(".react-flow__pane").boundingBox();
  const place = async (label, x, y) => {
    await page.locator(".cv-palette-item", { hasText: label }).first().hover();
    await page.mouse.down();
    await page.mouse.move(pane.x + x - 20, pane.y + y - 20, { steps: 20 });
    await page.mouse.move(pane.x + x, pane.y + y, { steps: 10 });
    await page.mouse.up();
    await settle(page);
  };
  await place("Router", 300, 200);
  await place("Firewall", 760, 200);
  await place("Access switch", 300, 640);
  await place("Server", 760, 640);
  await page.locator('[data-region="zoom-level"]').click();
  await page.locator(".cv-zoom-menu button", { hasText: /^50 %/ }).click();
  await settle(page);
  const boxOf = (label) => page.locator(".react-flow__node", { hasText: label }).first().boundingBox();
  const links = () => page.evaluate(() => {
    const s = window.__cvStore.getState();
    const pg = s.doc.pages.find((p) => p.id === s.doc.activePageId) ?? s.doc.pages[0];
    const name = (id) => pg.nodes.find((n) => n.id === id)?.data.label;
    return pg.edges.map((e) => ({ from: name(e.source), to: name(e.target), ports: [e.data.sourcePortLabel ?? "", e.data.targetPortLabel ?? ""] }));
  });
  check("four shapes dragged from the palette are on the page", (await page.locator(".react-flow__node").count()) === 4, String(await page.locator(".react-flow__node").count()));
  for (const [from, to, side] of [["Router", "Firewall", "top"], ["Router", "Access switch", "top"], ["Firewall", "Server", "top"], ["Access switch", "Server", "top"]]) {
    const a = await boxOf(from), b = await boxOf(to);
    const n0 = (await links()).length;
    await page.mouse.move(a.x + a.width / 2, a.y + a.height / 2, { steps: 3 });
    await settle(page);
    // The middle of a side of the device's box: just inside its ring.
    const at = side === "top" ? { x: a.x + a.width / 2, y: a.y } : { x: a.x + a.width, y: a.y + a.height / 2 };
    await page.mouse.move(at.x, at.y, { steps: 2 });
    await settle(page);
    await page.mouse.down();
    await page.mouse.move(b.x + b.width / 2, b.y + b.height / 2, { steps: 20 });
    await settle(page);
    await page.mouse.up();
    await settle(page);
    const all = await links();
    const link = all[all.length - 1];
    check(`dragged from the ${side} of ${from} to the middle of ${to}, a link is made`, all.length === n0 + 1 && link?.from === from && link?.to === to, JSON.stringify(all));
    check("…with no port named at either end", all.length === n0 + 1 && link.ports.every((p) => p === ""), JSON.stringify(link?.ports));
  }
  await page.close();
}

await browser.close();
console.log(failures === 0 ? "\nall passed" : `\n${failures} failed`);
process.exit(failures === 0 ? 0 : 1);
