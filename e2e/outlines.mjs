// Links meet a drawn shape on the outline that is drawn, not on its box, and
// a curve leaves along the outline's normal.
//
// What is checked: links to a circle, a diamond, a rounded box and a cloud end
// on each one's drawn outline — the ellipse, the box turned a quarter of a
// right angle, the box with its corners rounded, and the cloud's own path as
// the page draws it — and a curved link leaves a glyph's ring and a circle at
// the angle of the outline's normal there.
// Invented names only.
//
//     npm run dev            # in another terminal
//     node e2e/outlines.mjs
import { chromium } from "playwright";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const shape = (id, label, x, y, deviceType) => ({
  id, type: "device", position: { x, y }, width: 168, height: 92,
  data: { label, deviceType, tags: [], addresses: [], locked: false, maintenance: false, showDetails: false },
});
const glyph = (id, label, x, y) => ({
  id, type: "device", position: { x, y }, width: 76, height: 76,
  data: { label, deviceType: "access-switch", tags: [], addresses: [], locked: false, maintenance: false, showDetails: false },
});
const link = (id, source, target, pathType, extra = {}) => ({
  id, source, target, sourceHandle: "b", targetHandle: "t", type: "live",
  data: { sourcePortLabel: "", targetPortLabel: "", label: "", pathType, direction: "none", width: 2, enabled: true,
    maintenance: false, healthRule: { type: "manual", manualStatus: "unknown" }, ...extra },
});

const project = {
  meta: { id: "outlines", name: "Outlines", customer: "", site: "", ticket: "", engineer: "", description: "",
    createdAt: NOW, updatedAt: NOW, archived: false },
  documentVersion: 1,
  document: {
    nodes: [
      shape("ci", "CIRCLE-A", 0, 0, "circle"),
      shape("di", "DIAMOND-A", 560, 0, "diamond"),
      shape("ro", "ROUNDED-A", 0, 420, "rounded"),
      shape("cl", "CLOUD-A", 560, 420, "cloud"),
      glyph("g", "SW-A", 300, 220),
      glyph("h", "SW-B", 300, 620),
    ],
    edges: [
      link("ci-g", "ci", "g", "straight"),
      link("di-g", "di", "g", "straight"),
      link("ro-g", "ro", "g", "straight"),
      link("cl-g", "cl", "g", "straight"),
      // Placed by hand towards the corner of the circle's box, where the
      // ellipse's normal is not the bearing.
      link("ci-h", "ci", "h", "bezier", { sourceAnchor: { x: 1, y: 1 }, pinnedSides: true }),
      // Placed by hand on the glyph's lower-right diagonal.
      link("g-h", "g", "h", "bezier", { sourceAnchor: { x: 1, y: 1 }, pinnedSides: true }),
      // A rounded box's corner, by hand.
      link("ro-h", "ro", "h", "straight", { sourceAnchor: { x: 1, y: 0 }, pinnedSides: true }),
    ],
    // No hops: a curve that hops is drawn as a run of straight pieces.
    probes: [], canvas: { nodeStyle: "glyph", lineJumps: false },
  },
};

const browser = await chromium.launch(process.env.CHROME ? { executablePath: process.env.CHROME } : {});
const page = await browser.newPage({ viewport: { width: 1500, height: 1000 } });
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
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1" });
      return Promise.resolve([]);
    },
  };
}, { p: project });
page.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));

await page.goto(URL, { waitUntil: "networkidle" });
await page.locator(".cv-project-open").first().click();
await page.waitForSelector('.react-flow__edge[data-id="g-h"] .react-flow__edge-path', { timeout: 15000 });
await page.waitForTimeout(800);

/** A link's drawn path: its two ends and, for a curve, its first control point. */
const drawn = (id) => page.evaluate((id) => {
  const d = document.querySelector(`.react-flow__edge[data-id="${id}"] .react-flow__edge-path`)?.getAttribute("d") ?? "";
  const n = (d.match(/-?\d*\.?\d+/g) ?? []).map(Number);
  return { d, start: { x: n[0], y: n[1] }, c1: d.includes("C") ? { x: n[2], y: n[3] } : null, end: { x: n[n.length - 2], y: n[n.length - 1] } };
}, id);
const node = (id) => project.document.nodes.find((n) => n.id === id);
const centreOf = (n) => ({ x: n.position.x + n.width / 2, y: n.position.y + n.height / 2 });
const deg = (v) => (Math.atan2(v.y, v.x) * 180) / Math.PI;

// ------------------------------------------------------------- the circle
{
  const n = node("ci");
  const c = centreOf(n);
  const { start } = await drawn("ci-g");
  const onEllipse = Math.hypot((start.x - c.x) / (n.width / 2), (start.y - c.y) / (n.height / 2));
  check("a link meets a circle on its ellipse", Math.abs(onEllipse - 1) < 0.01, JSON.stringify({ start, onEllipse }));
}

// ------------------------------------------------------------- the diamond
{
  const n = node("di");
  const c = centreOf(n);
  // As the page draws it: the box turned a quarter of a right angle. Its
  // drawn extent on screen says so.
  const reach = await page.evaluate(() => {
    const el = document.querySelector('.react-flow__node[data-id="di"] .cv-node');
    const m = new DOMMatrixReadOnly(getComputedStyle(document.querySelector(".react-flow__viewport")).transform);
    const r = el.getBoundingClientRect();
    return { w: r.width / m.a, h: r.height / m.a };
  });
  const turned = (n.width + n.height) / Math.SQRT2;
  check("the diamond is drawn as its box turned a quarter of a right angle", Math.abs(reach.w - turned) < 3 && Math.abs(reach.h - turned) < 3, JSON.stringify({ reach, turned }));
  const { start } = await drawn("di-g");
  const r = Math.SQRT1_2;
  const u = ((start.x - c.x) + (start.y - c.y)) * r;
  const v = ((start.y - c.y) - (start.x - c.x)) * r;
  const onEdge = Math.max(Math.abs(u) / (n.width / 2), Math.abs(v) / (n.height / 2));
  check("a link meets a diamond on its drawn edge", Math.abs(onEdge - 1) < 0.01, JSON.stringify({ start, onEdge }));
}

// ------------------------------------------------------------- the rounded box
{
  const n = node("ro");
  const c = centreOf(n);
  const rr = 16;
  /** How far a point is from the rounded box's outline. */
  const off = (p) => {
    const qx = Math.abs(p.x - c.x) - (n.width / 2 - rr);
    const qy = Math.abs(p.y - c.y) - (n.height / 2 - rr);
    return Math.hypot(Math.max(qx, 0), Math.max(qy, 0)) + Math.min(Math.max(qx, qy), 0) - rr;
  };
  const a = await drawn("ro-g");
  check("a link meets a rounded box on its outline", Math.abs(off(a.start)) < 0.05, JSON.stringify({ start: a.start, off: off(a.start) }));
  const corner = await drawn("ro-h");
  check("…and one placed on its corner meets the rounded corner, not the box's", Math.abs(off(corner.start)) < 0.05 && corner.start.x < n.position.x + n.width - 1, JSON.stringify({ start: corner.start, off: off(corner.start) }));
}

// ------------------------------------------------------------- the cloud
{
  const { start } = await drawn("cl-g");
  // The distance from the end to the cloud's path as the page draws it.
  const dist = await page.evaluate((p) => {
    const path = document.querySelector('.react-flow__node[data-id="cl"] .cv-node-outline path');
    const n = window.__cvStore.getState().doc.pages[0].nodes.find((x) => x.id === "cl");
    const sx = n.width / 200;
    const sy = n.height / 100;
    const total = path.getTotalLength();
    let best = Infinity;
    for (let i = 0; i <= 4000; i++) {
      const q = path.getPointAtLength((total * i) / 4000);
      best = Math.min(best, Math.hypot(n.position.x + q.x * sx - p.x, n.position.y + q.y * sy - p.y));
    }
    return best;
  }, start);
  check("a link meets a cloud on the path it is drawn with", dist < 0.5, JSON.stringify({ start, dist }));
}

// ------------------------------------------------------------- curves leave along the normal
{
  const g = node("g");
  const c = centreOf(g);
  const { start, c1 } = await drawn("g-h");
  const bearing = deg({ x: start.x - c.x, y: start.y - c.y });
  check("a hand-placed end on a glyph's diagonal is on the diagonal", Math.abs(bearing - 45) < 1, bearing.toFixed(2));
  const leaves = deg({ x: c1.x - start.x, y: c1.y - start.y });
  check("…and the curve leaves the ring at 45°, along its normal", Math.abs(leaves - 45) < 1, leaves.toFixed(2));

  const n = node("ci");
  const cc = centreOf(n);
  const e = await drawn("ci-h");
  if (!e.c1) { check("a curve leaves a circle as a curve", false, e.d); e.c1 = e.start; }
  const rx = n.width / 2;
  const ry = n.height / 2;
  const normal = deg({ x: (e.start.x - cc.x) / (rx * rx), y: (e.start.y - cc.y) / (ry * ry) });
  const out = deg({ x: e.c1.x - e.start.x, y: e.c1.y - e.start.y });
  check("a curve leaves a circle along the ellipse's normal", Math.abs(out - normal) < 1, `${out.toFixed(2)} vs ${normal.toFixed(2)}`);
  check("…from a point of the ellipse", Math.abs(Math.hypot((e.start.x - cc.x) / rx, (e.start.y - cc.y) / ry) - 1) < 0.01, JSON.stringify(e.start));
}

// ------------------------------------------------------------- nothing rewritten
{
  const saved = await page.evaluate(() => JSON.stringify(window.__cvStore.getState().doc.pages[0].edges.map((e) => [e.id, e.data.sourceAnchor ?? null, e.data.targetAnchor ?? null])));
  const want = JSON.stringify(project.document.edges.map((e) => [e.id, e.data.sourceAnchor ?? null, e.data.targetAnchor ?? null]));
  check("opening the page rewrites no link end", saved === want, saved);
}

await browser.close();
console.log(failures === 0 ? "\nall passed" : `\n${failures} failed`);
process.exit(failures === 0 ? 0 : 1);
