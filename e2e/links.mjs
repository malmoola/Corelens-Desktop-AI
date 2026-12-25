// How a link meets a device and where its labels sit: a
// core switch above an access switch, one link between them with two port
// labels and a cable tag. The link must end on the switch's drawn tile, not
// on the square around it, and the port chips must sit beside the line, clear
// of the device's name and of the centre label.
import { chromium, settle } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const device = (id, label, x, y, deviceType, extra = {}) => ({
  id, type: "device", position: { x, y }, width: 76, height: 76,
  data: { label, deviceType, tags: [], addresses: [{ id: `${id}-a`, address: "192.0.2.10", isPrimary: true }], locked: false, maintenance: false, showDetails: true, ...extra },
});

const project = {
  meta: { id: "links", name: "Links", customer: "", site: "", ticket: "", engineer: "",
    description: "", createdAt: NOW, updatedAt: NOW, archived: false },
  documentVersion: 1,
  document: {
    nodes: [
      device("core", "Core switch", 300, 100, "core-switch", { portCount: 48, portNaming: "Gi1/0/{n}" }),
      device("acc", "Access switch 1", 300, 320, "access-switch"),
      device("rtr", "Router", 700, 100, "router", { portCount: 4, portNaming: "Gi0/0/{n}" }),
      device("fw", "Edge firewall", 300, -60, "firewall"),
    ],
    edges: [
      { id: "e1", source: "core", target: "acc", type: "live",
        data: { sourcePortLabel: "Gi1/0/24", targetPortLabel: "Gi1/0/1", label: "Trunk VLAN 10,20", pathType: "smoothstep", cableType: "trunk",
          direction: "none", width: 2, enabled: true, maintenance: false, healthRule: { type: "manual", manualStatus: "healthy" } } },
      { id: "e2", source: "core", target: "rtr", type: "live",
        data: { sourcePortLabel: "Te1/1/1", targetPortLabel: "Gi0/0/0", label: "", pathType: "straight",
          direction: "none", width: 2, enabled: true, maintenance: false, healthRule: { type: "manual", manualStatus: "healthy" } } },
      { id: "e3", source: "fw", target: "core", type: "live",
        data: { sourcePortLabel: "port3", targetPortLabel: "Gi1/0/48", label: "10 Gb", pathType: "smoothstep", cableType: "fiber-mm",
          direction: "none", width: 2, enabled: true, maintenance: false, healthRule: { type: "manual", manualStatus: "healthy" } } },
    ],
    probes: [],
    canvas: {},
  },
};

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1400, height: 900 } });
await page.addInitScript(({ p }) => {
  localStorage.setItem("corelens.projects.v1", JSON.stringify({ [p.meta.id]: p }));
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
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1" });
      return Promise.resolve([]);
    },
  };
}, { p: project });
page.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));
await page.goto(URL, { waitUntil: "networkidle" });
await settle(page);
await page.locator(".cv-project-open").first().click();
await settle(page);
// Screen boxes are read back into flow units through the viewport's transform.
const vp = async () => {
  const origin = await page.locator(".react-flow").first().boundingBox();
  const m = await page.evaluate(() => getComputedStyle(document.querySelector(".react-flow__viewport")).transform);
  const n = (m.match(/-?\d+(\.\d+)?/g) ?? ["1", "0", "0", "1", "0", "0"]).map(Number);
  return { k: n[0], tx: n[4], ty: n[5], ox: origin.x, oy: origin.y };
};
const overlap = (a, b) => a && b && a.x < b.x + b.width && b.x < a.x + a.width && a.y < b.y + b.height && b.y < a.y + a.height;
// The lines of text under a device, as one box: its name and whatever it
// shows below it. They are the device's own children, with no block round them.
const textUnder = async (id) => {
  const b = await page.evaluate((id) => {
    const lines = [...document.querySelectorAll(`[data-id="${id}"] .cv-glyph-node > :is(.cv-glyph-label, .cv-node-links, .cv-glyph-addr, .cv-glyph-status, .cv-node-maint)`)];
    if (!lines.length) return null;
    const r = lines.map((l) => l.getBoundingClientRect());
    const x = Math.min(...r.map((q) => q.left)), y = Math.min(...r.map((q) => q.top));
    return { x, y, width: Math.max(...r.map((q) => q.right)) - x, height: Math.max(...r.map((q) => q.bottom)) - y };
  }, id);
  if (!b) return null;
  const v = await vp();
  return { x: (b.x - v.ox - v.tx) / v.k, y: (b.y - v.oy - v.ty) / v.k, width: b.width / v.k, height: b.height / v.k };
};
const box = async (sel) => {
  const b = await page.locator(sel).first().boundingBox();
  if (!b) return null;
  const v = await vp();
  return { x: (b.x - v.ox - v.tx) / v.k, y: (b.y - v.oy - v.ty) / v.k, width: b.width / v.k, height: b.height / v.k };
};
const pathEnds = async (edgeId) => {
  const d = await page.locator(`.react-flow__edge[data-id="${edgeId}"] path`).first().getAttribute("d");
  const nums = d.match(/-?\d+(\.\d+)?/g).map(Number);
  return { d, start: { x: nums[0], y: nums[1] }, end: { x: nums[nums.length - 2], y: nums[nums.length - 1] } };
};

// ------------------------------------------------------------- the link meets the drawing

{
  const e1 = await pathEnds("e1");
  // A link meets a glyph on the ring round it: the circle 6 outside its
  // 76-square box, so 44 from the centre — (338, 138) for the core switch.
  const onRing = (p, cx, cy) => Math.abs(Math.hypot(p.x - cx, p.y - cy) - 44) < 1.5;
  // The core switch has 48 ports named Gi1/0/{n}, so a link labelled
  // Gi1/0/24 leaves on the bearing of port 24 along the tile's bottom edge
  // (tile x 1.2..22.8 of 24 → 76 * (1.2 + 21.6 * 23.5 / 48) / 24 = 37.3:
  // a hair left of the middle), which is the bottom of the ring.
  check("a link leaving the bottom of a switch starts on its ring, on the bearing of its port",
    onRing(e1.start, 338, 138) && Math.abs(e1.start.y - (138 + 44)) < 2 && e1.start.x < 338 && e1.start.x > 333, JSON.stringify(e1.start));
  // The access switch is straight below: the top of its ring, 6 above its box.
  check("and arrives on the top of the access switch's ring",
    Math.abs(e1.end.x - 338) < 1 && Math.abs(e1.end.y - (320 - 6)) < 1, JSON.stringify(e1.end));
  const e2 = await pathEnds("e2");
  // The router's 4 ports face the core switch on its left side; Gi0/0/0 names
  // no port it has (ports are 1–4), so the link meets the ring in the middle
  // of the side facing the core switch.
  check("a link to a router meets its ring on the side facing the other device",
    Math.abs(e2.end.x - (700 - 6)) < 2 && Math.abs(e2.end.y - 138) < 2, JSON.stringify(e2.end));
  // Gi1/0/48 is port 48 of the core switch: the link from the firewall above lands on it, at the
  // right-hand end of the top edge (76 * (1.2 + 21.6 * 47.5 / 48) / 24 = 71.5), and still arrives from above.
  const e3 = await pathEnds("e3");
  const port48 = { x: 300 + 71.5, y: 100 + 76 * 4.2 / 24 };
  const reach = 44 / Math.hypot(port48.x - 338, port48.y - 138);
  check("a link labelled with a port the device has lands on the ring, on the bearing of that port",
    Math.abs(e3.end.x - (338 + (port48.x - 338) * reach)) < 2 && Math.abs(e3.end.y - (138 + (port48.y - 138) * reach)) < 2, JSON.stringify(e3.end));
  const nums = e3.d.match(/-?\d+(\.\d+)?/g).map(Number);
  check("and arrives on it from above, the side the port is on", nums[nums.length - 3] < e3.end.y - 5 && Math.abs(nums[nums.length - 4] - e3.end.x) < 1, e3.d);
}

// ------------------------------------------------------------- one label layer for every link
// Every link draws its labels and handles into one host inside React Flow's
// label layer, and its hit band into one shared SVG there, rather than each
// link reaching the layer by itself.

{
  const layer = await page.evaluate(() => {
    const renderers = [...document.querySelectorAll(".react-flow__edgelabel-renderer")];
    const r = renderers[0];
    const host = document.querySelectorAll(".cv-edge-labels");
    const labels = [...document.querySelectorAll(".cv-edge-label")];
    return {
      renderers: renderers.length,
      hosts: host.length,
      hits: document.querySelectorAll(".cv-edge-hit").length,
      children: r ? [...r.children].map((c) => c.getAttribute("class")) : [],
      labels: labels.length,
      // Every port name and centre label the page's links carry, each drawn as one label.
      expected: window.__cvStore.getState().doc.pages[0].edges
        .reduce((n, e) => n + [e.data?.sourcePortLabel, e.data?.targetPortLabel, e.data?.label].filter((v) => v).length, 0),
      outside: labels.filter((l) => !l.closest(".cv-edge-labels")).length,
      hostOwnBox: host[0] ? host[0].getClientRects().length : -1,
    };
  });
  // React Flow always mounts one label layer; what shows the links share it is
  // that nothing but the shared hit band and the one host is drawn into it.
  check("the label layer holds only the shared hit band and one host for every link's labels",
    layer.renderers === 1 && layer.hits === 1 && layer.hosts === 1 && JSON.stringify(layer.children) === JSON.stringify(["cv-edge-hit", "cv-edge-labels"]),
    JSON.stringify(layer.children));
  check("every port chip and centre label is in that host",
    layer.expected > 0 && layer.labels === layer.expected && layer.outside === 0, JSON.stringify(layer));
  check("and the host makes no box of its own, so the labels sit where they did", layer.hostOwnBox === 0, JSON.stringify(layer));
}

// ------------------------------------------------------------- port labels beside the line, clear of the name

{
  const name = await textUnder("core");
  const chip = await box('.cv-edge-port:has-text("Gi1/0/24")');
  const centre = await box(".cv-edge-center");
  const e1 = await pathEnds("e1");
  check("the source port chip does not sit on the core switch's name", !overlap(name, chip), JSON.stringify({ name, chip }));
  check("nor on the centre label", !overlap(centre, chip), JSON.stringify({ centre, chip }));
  // Beside the line: the chip's centre is off the vertical link by more than its half width.
  const lineX = e1.start.x; // the link is vertical: both ends are at x ≈ 338
  const cx = chip.x + chip.width / 2;
  check("and it is beside the line, not on it", Math.abs(cx - lineX) > chip.width / 2 + 3, `chip centre ${cx.toFixed(0)} line ${lineX.toFixed(0)} width ${chip.width.toFixed(0)}`);
  const tchip = await box('.cv-edge-port:has-text("Gi1/0/1")');
  const allChips = await page.locator(".cv-edge-port").evaluateAll((els) => els.map((e) => [e.textContent, e.style.transform]));
  check("the two ends' chips take opposite sides", (cx - lineX) * (tchip.x + tchip.width / 2 - lineX) < 0, JSON.stringify({ cx, t: tchip.x + tchip.width / 2, lineX, d: e1.d, allChips }));
  // The link arrives from above, so its chip sits a chip-length above the tile.
  check("and the target chip is near the access switch, not mid-link", Math.abs(tchip.y + tchip.height / 2 - 314) < 45 && tchip.y + tchip.height / 2 < 314, JSON.stringify(tchip));
}

// ------------------------------------------------------------- the centre label of a short link slides past the name

{
  const name = await textUnder("fw");
  const centre = await box('.react-flow__edge[data-id="e3"] ~ * .cv-edge-center, .cv-edge-center:has-text("10 Gb")');
  check("on a short link down from a device, the cable tag sits below the device's name, not on it", !overlap(name, centre) && centre.y > name.y + name.height - 2, JSON.stringify({ name, centre }));
  const pchip = await box('.cv-edge-port:has-text("port3")');
  check("and its port chip is clear of the name too", !overlap(name, pchip) && !overlap(centre, pchip), JSON.stringify({ name, pchip, centre }));
}

// ------------------------------------------------------------- ports as connection points

{
  // Select the core→router link and drag its router end to the router's third port on its left side.
  await page.locator('.cv-edge-hit path[data-id="e2"]').first().click({ force: true });
  await settle(page);
  const v = await vp();
  const toScreen = (fx, fy) => ({ x: v.ox + v.tx + fx * v.k, y: v.oy + v.ty + fy * v.k });
  const ends = page.locator(".cv-edge-endpoint");
  check("a selected link shows its two end handles", (await ends.count()) === 2);
  check("and they are drawn in the one label host",
    (await page.locator(".react-flow__viewport-portal .cv-edge-endpoint").count()) === 2);
  const handle = await ends.nth(1).boundingBox();
  // Port 3 of 4 on the router's left edge: y = 100 + 76 * (2.2 + 19.6 * 2.5 / 4) / 24.
  const port3 = toScreen(700 + 76 * 2.2 / 24, 100 + 76 * (2.2 + 19.6 * 2.5 / 4) / 24);
  await page.mouse.move(handle.x + handle.width / 2, handle.y + handle.height / 2);
  await page.mouse.down();
  await page.mouse.move(port3.x - 9, port3.y + 10, { steps: 8 });
  await settle(page);
  check("near a device with ports, its ports are shown as ticks on the side facing the pointer",
    (await page.locator('.cv-port-ticks[data-node="rtr"] circle').count()) === 4 && (await page.locator(".cv-port-ticks").getAttribute("data-side")) === "l", String(await page.locator(".cv-port-ticks circle").count()));
  await page.mouse.move(port3.x + 2, port3.y + 1, { steps: 6 });
  await settle(page);
  check("snapped to a port, the ring names it", (await page.locator(".cv-connection-snap-name").textContent()) === "Gi0/0/3", await page.locator(".cv-connection-snap-name").textContent().catch(() => "none"));
  await page.mouse.up();
  await settle(page);
  const e2 = await page.evaluate(() => window.__cvStore.getState().doc.pages[0].edges.find((e) => e.id === "e2").data);
  check("dropped on the port, the end is anchored there and takes the port's name", e2.targetPortLabel === "Gi0/0/3" && e2.targetAnchor && Math.abs(e2.targetAnchor.x - 2.2 / 24) < 0.01, JSON.stringify({ label: e2.targetPortLabel, anchor: e2.targetAnchor }));
  const path = await pathEnds("e2");
  // …which is the ring, on the bearing of port 3: below the middle of the left side.
  check("and the link now ends on the ring, on the bearing of that port",
    Math.abs(Math.hypot(path.end.x - 738, path.end.y - 138) - 44) < 1.5 && path.end.x < 700 && path.end.y > 142 && path.end.y < 160, JSON.stringify(path.end));
}

// ------------------------------------------------------------- auto routing round everything, in lanes

{
  // A note between the core switch and the access switch; e1 set to auto goes round it.
  await page.evaluate(() => {
    const s = window.__cvStore.getState();
    const doc = s.doc;
    const note = { id: "memo", type: "note", position: { x: 290, y: 215 }, width: 100, height: 70, data: { title: "", body: "memo", variant: "sticky", fontSize: 12 } };
    const pages = doc.pages.map((p) => (p.id === doc.activePageId ? { ...p, nodes: [...p.nodes, note] } : p));
    window.__cvStore.setState({ doc: { ...doc, pages } });
    s.updateEdgeData("e1", { pathType: "auto" });
  });
  await settle(page);
  const routed = await pathEnds("e1");
  const xs = routed.d.match(/-?\d+(\.\d+)?/g).map(Number).filter((_, i) => i % 2 === 0);
  check("set to auto, a link goes round a note in its way", Math.max(...xs) > 390 + 10 || Math.min(...xs) < 290 - 10, routed.d);
  check("and still starts and ends where it did", Math.abs(routed.start.y - 182) < 2 && Math.abs(routed.end.y - 314) < 2, JSON.stringify([routed.start, routed.end]));
  // A second auto link between the same pair takes its own lane.
  await page.evaluate(() => {
    const s = window.__cvStore.getState();
    const doc = s.doc;
    const twin = { id: "e1b", source: "core", target: "acc", type: "live", data: { sourcePortLabel: "Gi1/0/25", targetPortLabel: "Gi1/0/2", label: "", pathType: "auto", direction: "none", width: 2, enabled: true, maintenance: false, healthRule: { type: "manual", manualStatus: "healthy" } } };
    const pages = doc.pages.map((p) => (p.id === doc.activePageId ? { ...p, edges: [...p.edges, twin] } : p));
    window.__cvStore.setState({ doc: { ...doc, pages } });
  });
  await settle(page);
  const one = await pathEnds("e1");
  const two = await pathEnds("e1b");
  const midX = (d) => { const n = d.match(/-?\d+(\.\d+)?/g).map(Number); const xs = n.filter((_, i) => i % 2 === 0); return xs[Math.floor(xs.length / 2)]; };
  check("two auto links between one pair run in separate lanes", one.d !== two.d && Math.abs(one.end.x - two.end.x) >= 8, JSON.stringify({ a: one.end, b: two.end, mids: [midX(one.d), midX(two.d)] }));
  // While its device is dragged an auto link runs from end to end, through
  // the note (290 to 390 across); let go, it finds its way round again.
  {
    const round = (d) => { const xs = d.match(/-?\d+(\.\d+)?/g).map(Number).filter((_, i) => i % 2 === 0); return Math.max(...xs) > 390 + 4 || Math.min(...xs) < 290 - 4; };
    const corners = (d) => (d.match(/Q/g) ?? []).length;
    const before = await pathEnds("e1");
    const acc = await page.locator('.react-flow__node[data-id="acc"] .cv-glyph-hit, .react-flow__node[data-id="acc"] .cv-glyph-art').first().boundingBox();
    const from = { x: acc.x + acc.width / 2, y: acc.y + acc.height / 2 };
    await page.mouse.move(from.x, from.y);
    await page.mouse.down();
    // Sideways and a little: near the pane's edge a held device pans the page.
    await page.mouse.move(from.x + 12, from.y + 3, { steps: 4 });
    await page.mouse.move(from.x + 30, from.y + 6, { steps: 6 });
    await settle(page);
    const held = await pathEnds("e1");
    check("dragged, an auto link is drawn from end to end, not round what is in its way", round(before.d) && !round(held.d) && corners(held.d) < corners(before.d), JSON.stringify({ before: before.d, held: held.d }));
    check("and its end follows the device", held.end.x > before.end.x + 15, JSON.stringify([before.end, held.end]));
    await page.mouse.up();
    await settle(page);
    await page.waitForFunction(() => {
      const d = document.querySelector('.react-flow__edge[data-id="e1"] path')?.getAttribute("d") ?? "";
      const xs = (d.match(/-?\d+(\.\d+)?/g) ?? []).map(Number).filter((_, i) => i % 2 === 0);
      return Math.max(...xs) > 394 || Math.min(...xs) < 286;
    }, null, { timeout: 5000 }).catch(() => {});
    const dropped = await pathEnds("e1");
    check("let go, it goes round again", round(dropped.d) && Math.abs(dropped.end.x - held.end.x) < 2, dropped.d);
    await page.keyboard.press("Control+z");
    await settle(page);
    const undone = await pathEnds("e1");
    check("and the drag undone, it is where it was", undone.d === before.d, JSON.stringify({ before: before.d, undone: undone.d }));
  }
  // Re-route all: every link back on the page's default path, hand-drawn routes and pinned ends gone.
  await page.evaluate(() => window.__cvStore.getState().updateEdgeData("e2", { waypoints: [{ x: 500, y: 50 }] }));
  await settle(page);
  const n = await page.evaluate(() => window.__cvStore.getState().rerouteAll());
  await settle(page);
  const after = await page.evaluate(() => window.__cvStore.getState().doc.pages[0].edges.map((e) => [e.id, e.data.pathType, (e.data.waypoints ?? []).length, e.data.targetAnchor ?? null]));
  check("Re-route all puts every link on the page's default path with no hand-drawn route or pinned end", n === 4 && after.every(([, p, w, a]) => p === "bezier" && w === 0 && a === null), JSON.stringify(after));
  await page.keyboard.press("Control+z");
  await settle(page);
  check("and one undo brings them back", (await page.evaluate(() => window.__cvStore.getState().doc.pages[0].edges.find((e) => e.id === "e1").data.pathType)) === "auto");
}

// ------------------------------------------------------------- two links dropped on the same two points
{
  await page.evaluate(() => {
    const s = window.__cvStore.getState();
    const doc = s.doc;
    const held = { sourcePortLabel: "", targetPortLabel: "", label: "", pathType: "straight", direction: "none", width: 2, enabled: true, maintenance: false,
      healthRule: { type: "manual", manualStatus: "healthy" }, sourceAnchor: { x: 0.5, y: 1 }, targetAnchor: { x: 0.5, y: 0 }, pinnedSides: true };
    const twins = ["tw1", "tw2"].map((id) => ({ id, source: "core", target: "acc", type: "live", data: { ...held } }));
    const pages = doc.pages.map((p) => (p.id === doc.activePageId ? { ...p, edges: [...p.edges.filter((e) => !e.id.startsWith("tw")), ...twins] } : p));
    window.__cvStore.setState({ doc: { ...doc, pages } });
  });
  await settle(page);
  const a = await pathEnds("tw1");
  const b = await pathEnds("tw2");
  const apart = (p, q) => Math.hypot(p.x - q.x, p.y - q.y);
  check("two links placed on the same two points are drawn side by side, not as one line",
    a.d !== b.d && apart(a.start, b.start) >= 8 && apart(a.end, b.end) >= 8, JSON.stringify({ a: [a.start, a.end], b: [b.start, b.end] }));
}

// ------------------------------------------------------------- what a link and a device are made of
// Every element a link or a device brings is laid out, painted and sorted by
// the compositor on every frame a large page moves, so the count of them is
// held here: a link with no labels is React Flow's own element (its SVG, its
// group, the line and the wider path that takes the pointer), the glow of a
// live link, and its band in the label layer, and nothing more. The glow is
// translucent by its stroke and the hidden connection dots by being hidden,
// so neither becomes a layer of its own.
{
  // Nothing selected and the pointer off the canvas, so no device is asked
  // for its dots.
  await page.evaluate(() => window.__cvStore.getState().select(null, null));
  await page.mouse.move(5, 5);
  await settle(page);
  const made = await page.evaluate(() => {
    const g = document.querySelector('.react-flow__edge[data-id="tw1"]');
    const svg = g?.ownerSVGElement;
    const halo = g?.querySelector(".cv-edge-halo");
    const handles = [...document.querySelectorAll('.react-flow__node[data-id="rtr"] .react-flow__handle')];
    const node = document.querySelector('.react-flow__node[data-id="rtr"]').getBoundingClientRect();
    return {
      own: svg ? svg.getElementsByTagName("*").length + 1 : -1,
      bands: document.querySelectorAll('.cv-edge-hit path[data-id="tw1"]').length,
      labels: document.querySelectorAll('.cv-edge-labels [data-edge="tw1"]').length,
      halo: halo ? { opacity: getComputedStyle(halo).opacity, strokeOpacity: getComputedStyle(halo).strokeOpacity } : null,
      handles: handles.map((h) => ({ visibility: getComputedStyle(h).visibility, transform: getComputedStyle(h).transform })),
      node: { left: node.left, top: node.top, right: node.right, bottom: node.bottom },
    };
  });
  check("a live link with no labels is at most five elements of its own and one band",
    made.own > 0 && made.own <= 5 && made.bands === 1 && made.labels === 0, JSON.stringify(made));
  check("its glow is translucent by its stroke, not by an opacity of its own",
    made.halo !== null && made.halo.opacity === "1" && Math.abs(Number(made.halo.strokeOpacity) - 0.13) < 0.005, JSON.stringify(made.halo));
  check("a device has one connection dot, the one a link is drawn by, hidden, not only transparent, and placed without a transform",
    made.handles.length === 1 && made.handles.every((h) => h.visibility === "hidden" && h.transform === "none"), JSON.stringify(made.handles));
  // Pointed at, the dots stay hidden and untouchable, and the ring band
  // shows instead: centred on the device, its stroke reaching 8 px inside
  // the ring (6 out from the box) and 4 px outside it, on screen.
  const n = made.node;
  await page.mouse.move((n.left + n.right) / 2, (n.top + n.bottom) / 2);
  await settle(page);
  const pointed = await page.evaluate(() => ({
    dots: [...document.querySelectorAll('.react-flow__node[data-id="rtr"] .react-flow__handle')].map((h) => [getComputedStyle(h).visibility, getComputedStyle(h).pointerEvents]),
    band: (() => {
      const el = document.querySelector('.cv-link-band.is-live[data-node="rtr"]');
      if (!el) return null;
      const r = el.getBoundingClientRect();
      return { x: (r.left + r.right) / 2, y: (r.top + r.bottom) / 2, // On screen: the stroke is in the page's units, and the page is
      // drawn at the zoom.
      wide: parseFloat(getComputedStyle(el).strokeWidth) * new DOMMatrixReadOnly(getComputedStyle(document.querySelector(".react-flow__viewport")).transform).a };
    })(),
  }));
  const cx = (n.left + n.right) / 2, cy = (n.top + n.bottom) / 2;
  check("pointed at, a device's one dot stays hidden and untouchable",
    pointed.dots.length === 1 && pointed.dots.every(([v, pe]) => v === "hidden" && pe === "none"), JSON.stringify(pointed.dots));
  check("…and its ring band shows, centred on it, twelve pixels wide",
    pointed.band !== null && Math.abs(pointed.band.x - cx) < 1 && Math.abs(pointed.band.y - cy) < 1 && Math.abs(pointed.band.wide - 12) < 0.01,
    JSON.stringify({ band: pointed.band, cx, cy }));
  await page.mouse.move(5, 5);
  await settle(page);
}

// ------------------------------------------- what is written on a link
// A label's typed breaks are its lines, and two labels that would be written
// on one another are each given a line of space. Both used to be one long
// line, the second through the first.
{
  await page.evaluate(() => {
    const s = window.__cvStore.getState();
    const dev = (id, label, x, y) => ({ id, type: "device", position: { x, y }, width: 76, height: 76,
      data: { label, deviceType: "core-switch", tags: [], addresses: [], locked: false, maintenance: false, showDetails: true } });
    s.addNode(dev("la", "Label left", 300, 620));
    s.addNode(dev("lb", "Label right", 1000, 620));
    const link = (id, source, target, label) => ({ id, source, target, type: "live",
      data: { sourcePortLabel: "", targetPortLabel: "", label, pathType: "straight", direction: "forward", width: 2, enabled: true, maintenance: false, healthRule: { type: "manual", manualStatus: "healthy" } } });
    s.addEdge(link("there", "la", "lb", "Outbound list to the right\n10 the site prefixes\n30 everything else is denied"));
    s.addEdge(link("back", "lb", "la", "Inbound list from the right: deny all"));
    s.selectNone?.();
  });
  await settle(page);
  const label = (id) => page.locator(`.cv-edge-center[data-edge="${id}"], .cv-edge-center`).filter({ hasText: id === "there" ? "Outbound list" : "Inbound list" }).first();
  const lines = await label("there").locator(".cv-edge-lines > span").allInnerTexts();
  check("a label's typed breaks are its lines", JSON.stringify(lines) === JSON.stringify(["Outbound list to the right", "10 the site prefixes", "30 everything else is denied"]), JSON.stringify(lines));
  const [a, b] = [await label("there").boundingBox(), await label("back").boundingBox()];
  check("and they are drawn one under another", a && a.height >= 3 * 12 * (await vp()).k - 2, JSON.stringify(a));
  const meet = a && b && a.x < b.x + b.width && b.x < a.x + a.width && a.y < b.y + b.height - 1 && b.y < a.y + a.height - 1;
  check("two labels that would lie on one another are set apart", a && b && !meet, JSON.stringify({ a, b }));
  // One placed by hand stays where it was put, and the other keeps off it.
  await page.evaluate(() => window.__cvStore.getState().updateEdgeData("back", { labelAt: 0.5 }));
  await settle(page);
  const [a2, b2] = [await label("there").boundingBox(), await label("back").boundingBox()];
  const shifted = await page.evaluate(() => [...document.querySelectorAll(".cv-edge-center")].filter((e) => e.textContent.includes("Inbound list")).map((e) => e.getAttribute("data-shift")));
  const meet2 = a2 && b2 && a2.x < b2.x + b2.width && b2.x < a2.x + a2.width && a2.y < b2.y + b2.height - 1 && b2.y < a2.y + a2.height - 1;
  check("a label placed by hand is not moved, and the other keeps off it", shifted.every((v) => v === null) && !meet2, JSON.stringify({ shifted, a2, b2 }));

  // The inspector's field holds the breaks and keeps them.
  await page.evaluate(() => window.__cvStore.getState().select(null, "there"));
  await settle(page);
  const field = page.locator('textarea[data-field="centre-label"]').first();
  check("the inspector shows the label on its lines", (await field.count()) === 1 && (await field.inputValue()).split("\n").length === 3,
    (await field.count()) ? JSON.stringify(await field.inputValue()) : "no field");
  if (await field.count()) {
    await field.focus();
    await page.keyboard.press("Control+End");
    await page.keyboard.press("Enter");
    await page.keyboard.type("40 a line typed here");
    await settle(page);
    const kept = await page.evaluate(() => window.__cvStore.getState().doc.pages[0].edges.find((e) => e.id === "there").data.label);
    check("a line typed there is a line of the label, the others kept", kept.split("\n").length === 4 && kept.endsWith("40 a line typed here"), JSON.stringify(kept));
    check("and is drawn", (await label("there").locator(".cv-edge-lines > span").count()) === 4);
  }
  // A label of one line is written as it always was.
  check("a label of one line has no lines of its own", (await page.locator(".cv-edge-center", { hasText: "Trunk VLAN 10,20" }).first().locator(".cv-edge-lines").count()) === 0);
}

// ------------------------------------------------------------- the first moments after opening

// A fresh window on the same project, or on the package given, whose stubbed
// backend counts every save it is asked for and keeps the last.
const openFresh = async (served = null) => {
  const fresh = await browser.newPage({ viewport: { width: 1400, height: 900 } });
  const said = [];
  fresh.on("console", (m) => said.push(m.text()));
  fresh.on("pageerror", (e) => said.push(String(e)));
  await fresh.addInitScript(({ p, served }) => {
    localStorage.setItem("corelens.projects.v1", JSON.stringify({ [p.meta.id]: p }));
    let next = 1;
    window.__saves = 0;
    window.__lastSave = null;
    window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
    window.__TAURI_INTERNALS__ = {
      transformCallback() { return next++; },
      invoke(cmd, args) {
        if (cmd === "plugin:event|listen") return Promise.resolve(next++);
        const meta = { id: p.meta.id, name: p.meta.name, customer: "", site: "", ticket: "", engineer: "",
          description: "", created_at: p.meta.createdAt, updated_at: p.meta.updatedAt, archived: false };
        if (cmd === "list_projects") return Promise.resolve([meta]);
        if (cmd === "load_project") {
          return Promise.resolve(served
            ? { meta, document_version: served.document_version, document: served.document }
            : { meta, document_version: p.documentVersion, document: p.document });
        }
        if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1" });
        if (cmd === "save_project") { window.__saves++; window.__lastSave = args?.package ?? null; return Promise.resolve(null); }
        return Promise.resolve([]);
      },
    };
  }, { p: project, served });
  await fresh.goto(URL, { waitUntil: "networkidle" });
  await settle(fresh);
  return { fresh, said };
};

{
  // The project above is written in an older form. Opening it reads it
  // into today's and writes nothing: reading is not a change, and only a
  // save somebody causes writes it. Saved by hand, it is a project as this
  // version writes it.
  const first = await openFresh();
  await first.fresh.locator(".cv-project-open").first().click();
  await settle(first.fresh);
  // Past the delay an autosave would have waited.
  await first.fresh.waitForTimeout(3500);
  await settle(first.fresh);
  const opened = await first.fresh.evaluate(() => ({ dirty: window.__cvStore.getState().dirty, saves: window.__saves }));
  check("a project in an older form opened and left alone is not marked changed, and nothing is saved for it", opened.dirty === false && opened.saves === 0, JSON.stringify(opened));
  await first.fresh.evaluate(() => window.__cvStore.getState().saveProject());
  await first.fresh.waitForFunction(() => window.__lastSave !== null).catch(() => {});
  const current = await first.fresh.evaluate(() => window.__lastSave);
  await first.fresh.close();
  check("saved by hand, it is written in the current form", current !== null && Array.isArray(current.document.pages) && current.document.nodes === undefined, JSON.stringify(Object.keys(current?.document ?? {})));
  if (current) {
    // Without the sizes the canvas last measured, as a project written by
    // an import or an assistant is: nothing has drawn it yet.
    const unmeasured = JSON.parse(JSON.stringify(current));
    for (const pg of unmeasured.document.pages ?? []) for (const n of pg.nodes ?? []) delete n.measured;
    // Opened and left alone: the canvas measuring its devices is not an edit.
    const { fresh } = await openFresh(unmeasured);
    await fresh.locator(".cv-project-open").first().click();
    await settle(fresh);
    const state = await fresh.evaluate(() => ({ dirty: window.__cvStore.getState().dirty, saves: window.__saves }));
    check("a current project opened and left alone is not marked changed", state.dirty === false, JSON.stringify(state));
    check("and nothing is saved for it", state.saves === 0, JSON.stringify(state));
    await fresh.close();
  }
}

{
  // Opened and dragged at once, before anything has settled: every link stays
  // drawn on every frame of the drag.
  const { fresh, said } = await openFresh();
  await fresh.locator(".cv-project-open").first().click();
  await fresh.locator('.react-flow__node[data-id="acc"]').first().waitFor();
  await fresh.locator(".react-flow__edge").first().waitFor({ state: "attached" });
  await fresh.evaluate(() => {
    window.__edgeLow = Infinity;
    const count = () => {
      window.__edgeLow = Math.min(window.__edgeLow, document.querySelectorAll(".react-flow__edge").length);
      if (window.__edgeWatch) requestAnimationFrame(count);
    };
    window.__edgeWatch = true;
    requestAnimationFrame(count);
  });
  const acc = await fresh.locator('.react-flow__node[data-id="acc"]').first().boundingBox();
  await fresh.mouse.move(acc.x + acc.width / 2, acc.y + acc.height / 2);
  await fresh.mouse.down();
  const seen = [];
  for (let i = 1; i <= 12; i++) {
    await fresh.mouse.move(acc.x + acc.width / 2 + i * 12, acc.y + acc.height / 2 + i * 6);
    seen.push(await fresh.locator(".react-flow__edge").count());
  }
  await fresh.mouse.up();
  await settle(fresh);
  const watched = await fresh.evaluate(() => { window.__edgeWatch = false; return window.__edgeLow; });
  const moved = await fresh.evaluate(() => window.__cvStore.getState().doc.pages[0].nodes.find((n) => n.id === "acc").position);
  check("a device dragged straight after opening moves", moved.x > 300, JSON.stringify(moved));
  check("no link is lost from the canvas on any frame of that drag", watched === 3 && seen.every((n) => n === 3), JSON.stringify({ watched, seen }));
  const lost = said.filter((s) => /React Flow/.test(s) && /\b008\b/.test(s));
  check("and React Flow never says it could not draw a link", lost.length === 0, lost.slice(0, 2).join(" | "));
  await fresh.close();
}

// ------------------------------------------------------------- labels keep off things
// A dense page: two rows of switches, each top one wired to the two below it,
// every link labelled and its ends named. Every label, read back by its box
// on screen, lies on no device, no other label and no other link's line, and
// no port chip lies on a device.
{
  const node = (id, x, y) => device(id, `SW-${id}`, x, y, "access-switch", { showDetails: false, addresses: [] });
  const nodes = [...[0, 1, 2, 3].map((i) => node(`t${i}`, i * 240, 0)), ...[0, 1, 2, 3].map((i) => node(`b${i}`, i * 240 + 60, 320))];
  const wire = (id, s, t, label) => ({ id, source: s, target: t, type: "live",
    data: { sourcePortLabel: "Gi0/1", targetPortLabel: "Gi0/2", label, pathType: "straight", direction: "none", width: 2, enabled: true, maintenance: false, healthRule: { type: "manual", manualStatus: "healthy" } } });
  const edges = [0, 1, 2, 3].flatMap((i) => [wire(`d${i}a`, `t${i}`, `b${i}`, `Uplink ${i}a`), wire(`d${i}b`, `t${i}`, `b${(i + 1) % 4}`, `Uplink ${i}b`)]);
  const dense = { ...project, meta: { ...project.meta, id: "dense", name: "Dense" }, document: { ...project.document, nodes, edges } };
  const tab = await browser.newPage({ viewport: { width: 1400, height: 900 } });
  await tab.addInitScript(({ p }) => {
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
        if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1" });
        return Promise.resolve([]);
      },
    };
  }, { p: dense });
  await tab.goto(URL, { waitUntil: "networkidle" });
  await settle(tab);
  await tab.locator(".cv-project-open").first().click();
  await tab.waitForSelector(".react-flow__node");
  await settle(tab);
  const read = await tab.evaluate(() => {
    const box = (el) => { const r = el.getBoundingClientRect(); return { l: r.left, t: r.top, r: r.right, b: r.bottom }; };
    const devices = [...document.querySelectorAll(".react-flow__node .cv-glyph-art")].map(box);
    const names = [...document.querySelectorAll(".react-flow__node .cv-glyph-label")].map(box);
    const labels = [...document.querySelectorAll(".cv-edge-center")].map((el) => ({ id: el.closest("[data-edge]")?.getAttribute("data-edge") ?? el.getAttribute("data-edge"), ...box(el) }));
    const chips = [...document.querySelectorAll(".cv-edge-label:not(.cv-edge-center)")].map(box);
    const lines = [...document.querySelectorAll(".react-flow__edge")].map((g) => {
      const path = g.querySelector("path.react-flow__edge-path");
      const m = path.getScreenCTM();
      const len = path.getTotalLength();
      const pts = [];
      for (let i = 0; i <= 60; i++) { const p = path.getPointAtLength((len * i) / 60); pts.push([p.x * m.a + m.e, p.y * m.d + m.f]); }
      return { id: g.getAttribute("data-id"), pts };
    });
    return { devices, names, labels, chips, lines };
  });
  const meets = (a, b) => a.l < b.r - 0.5 && b.l < a.r - 0.5 && a.t < b.b - 0.5 && b.t < a.b - 0.5;
  check("(the dense page draws every label)", read.labels.length === 8, `${read.labels.length}`);
  const onDevice = read.labels.filter((l) => [...read.devices, ...read.names].some((d) => meets(l, d)));
  check("no centre label meets a device or a name", onDevice.length === 0, JSON.stringify(onDevice));
  const onLabel = read.labels.filter((l, i) => read.labels.some((o, j) => j !== i && meets(l, o)));
  check("no centre label meets another label", onLabel.length === 0, JSON.stringify(onLabel));
  const onLine = read.labels.filter((l) => read.lines.some((ln) => ln.id !== l.id && ln.pts.some(([x, y]) => x > l.l + 1 && x < l.r - 1 && y > l.t + 1 && y < l.b - 1)));
  check("no label sits on another link's line", onLine.length === 0, JSON.stringify(onLine.map((l) => l.id)));
  const chipOnDevice = read.chips.filter((c) => read.devices.some((d) => meets(c, d)));
  check("no port chip meets a device", chipOnDevice.length === 0, JSON.stringify(chipOnDevice));
  await tab.close();
}

// ------------------------------------------------------------- past what stands in the row
// Three devices level with each other and a link between the outer two: it
// runs over the one between while that is drawn, straight across once a
// filter has taken it off the page, and over it again when it is back.
{
  const node = (id, label, x) => device(id, label, x, 200, "access-switch", { showDetails: false, addresses: [] });
  const nodes = [node("a", "SW-A", 0), node("b", "MID", 200), node("c", "SW-C", 500)];
  const edges = [{ id: "ac", source: "a", target: "c", type: "live",
    data: { sourcePortLabel: "", targetPortLabel: "", label: "", pathType: "smoothstep", direction: "none", width: 2, enabled: true, maintenance: false, healthRule: { type: "manual", manualStatus: "healthy" } } }];
  await page.evaluate(({ nodes, edges }) => {
    const st = window.__cvStore.getState();
    st.addPage?.("Row");
    const now = window.__cvStore.getState();
    now.applyCrawlChanges([{ id: "row", kind: "added", subject: "device", title: "row", details: [], accept: true, addNodes: nodes, addEdges: edges }]);
  }, { nodes, edges });
  await settle(page);
  const at = await page.evaluate(() => {
    const s = window.__cvStore.getState();
    const pg = s.doc.pages.find((p) => p.id === s.doc.activePageId);
    const link = pg.edges.find((e) => { const n = (id) => pg.nodes.find((x) => x.id === id)?.data.label; return n(e.source) === "SW-A" && n(e.target) === "SW-C"; });
    return { link: link?.id, y: pg.nodes.find((n) => n.data.label === "SW-A")?.position.y };
  });
  const top = async () => {
    const d = await page.locator(`.react-flow__edge[data-id="${at.link}"] path`).first().getAttribute("d");
    const n = d.match(/-?\d+(\.\d+)?/g).map(Number);
    return Math.min(...n.filter((_, i) => i % 2 === 1)) - at.y;
  };
  const hide = async (filter) => {
    await page.evaluate((f) => window.__cvStore.getState().setCanvasFilter(f), filter);
    await settle(page);
  };
  check("a link along a row runs over the device between its two", (await top()) < -6, String(await top()));
  await hide({ text: "SW-", hide: true });
  check("with that device hidden by a filter it runs straight across", (await page.locator(".react-flow__node", { hasText: "MID" }).count()) === 0 && (await top()) > 0, String(await top()));
  await hide(null);
  check("and over it again when the filter is cleared", (await top()) < -6, String(await top()));
}

await browser.close();
if (failures) {
  console.log(`\n${failures} check(s) failed`);
  process.exit(1);
}
console.log("\nall link checks passed");
