// What sits in the canvas's corners, at the window sizes a laptop has and
// one small, with the dock shut, along the bottom and on the right, the
// interface at its own size, its smallest and its largest, on either
// ground, on a page whose devices spread far past the drawn sheet and on
// one with a single device, and on a page drawn from far out.
//
// The diagram itself: never less than 12 times the interface's size high,
// or a third of what the window has for it and the dock where that is less;
// the strip above it gives up its rows for that, and what it folds away
// opens from the button at its end.
//
// The overview: wholly inside the canvas, clear of the page tabs, the
// dock and the window's edge, with the same room on its right and below
// it as the legend has on its left; nothing of it painted outside its
// frame; clear of the canvas strip, the page tabs, the legend and the
// credit; its window outline over what the canvas shows, which ends at
// the page tabs; a click on it centres the canvas there and a drag moves
// the view with it; named, and its tooltip, in the application's own
// words. The overview of a large page is one picture, and is read as one:
// where its devices and its window outline are is taken from its pixels
// and set against the page's own devices and the canvas's own view, so a
// picture drawn at another scale or for another view does not pass. The
// legend, the credit and the blueprint title block: inside the canvas and
// clear of the page tabs, the rulers and each other, and every word of the
// title block inside it, with the docks open and shut. Invented names only.
//
//     npm run dev            # in another terminal
//     node e2e/canvascorners.mjs [picture-directory]
import { mkdirSync, readFileSync } from "node:fs";
import { chromium, settle } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const SHOTS = process.argv[2] ?? process.env.CORNER_SHOTS ?? null;
if (SHOTS) mkdirSync(SHOTS, { recursive: true });
const NOW = 1756000000000;

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

// The overview's name, as the string catalogue has it.
const catalogue = readFileSync(new globalThis.URL("../src/i18n/en.ts", import.meta.url), "utf8");
const NAME = catalogue.match(/'canvas\.overview\.label': '([^']+)'/)?.[1] ?? null;
check("the catalogue names the overview", Boolean(NAME));

const device = (id, label, x, y, deviceType = "router") => ({
  id, type: "device", position: { x, y }, width: 76, height: 76,
  data: { label, deviceType, tags: [], addresses: [], locked: false, maintenance: false, showDetails: false },
});
const canvas = { gridEnabled: true, snapEnabled: false, nodeStyle: "glyph" };
// Spread far past an A4 sheet on every side.
const spread = [
  device("a", "LAB-A", -3200, -2400), device("b", "LAB-B", 9000, -1800), device("c", "LAB-C", 400, 300),
  device("d", "LAB-D", -2800, 6800), device("e", "LAB-E", 9400, 7200), device("f", "LAB-F", 3000, 2600),
];
const pkg = (id, name, pages) => ({
  meta: { id, name, customer: "Example Customer Holdings", site: "", ticket: "", engineer: "An Engineer", description: "", createdAt: NOW, updatedAt: NOW, archived: false },
  documentVersion: 1,
  document: { activePageId: pages[0].id, probes: [], pages },
});
const small = pkg("corners", "Corners of an invented campus network", [
  { id: "spread", name: "Spread", canvas, nodes: spread, edges: [] },
  { id: "single", name: "Single", canvas, nodes: [device("solo", "LAB-SOLO", 200, 160)], edges: [] },
  // A link, for the key Blueprint Classic has: of its links, and of nothing
  // the page colours its devices by.
  { id: "linked", name: "Linked", canvas, nodes: [device("up", "LAB-UP", 200, 60), device("down", "LAB-DOWN", 200, 320, "access-switch")], edges: [
    { id: "ln", source: "up", target: "down", sourceHandle: "b", targetHandle: "t", type: "live", data: { sourcePortLabel: "", targetPortLabel: "", label: "", pathType: "bezier", direction: "none", width: 2, color: "#7c8fa3", enabled: true, maintenance: false, lineStyle: "solid", healthRule: { type: "manual", manualStatus: "unknown" } } },
  ] },
]);
const many = [];
for (let i = 0; i < 640; i++) many.push(device(`n${i}`, `LAB-${i + 1}`, (i % 40) * 260 - 2000, Math.floor(i / 40) * 300 - 1200, "access-switch"));
const large = pkg("large", "Large", [{ id: "big", name: "Big", canvas, nodes: many, edges: [] }]);

const browser = await chromium.launch();
const open = async (p, viewport, deviceScaleFactor = 1) => {
  const page = await browser.newPage({ viewport, deviceScaleFactor });
  await page.addInitScript(({ p }) => {
    let next = 1;
    window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
    window.__TAURI_INTERNALS__ = {
      transformCallback() { return next++; },
      invoke(cmd) {
        if (cmd === "plugin:event|listen") return Promise.resolve(next++);
        const meta = { id: p.meta.id, name: p.meta.name, customer: p.meta.customer, site: "", ticket: "", engineer: p.meta.engineer,
          description: "", created_at: p.meta.createdAt, updated_at: p.meta.updatedAt, archived: false };
        if (cmd === "list_projects") return Promise.resolve([meta]);
        if (cmd === "load_project") return Promise.resolve({ meta, document_version: p.documentVersion, document: p.document });
        if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1", minimap: "true" });
        if (cmd === "vault_status") return Promise.resolve({ exists: true, unlocked: true, credentials: 0, minimumPassphrase: 12 });
        return Promise.resolve([]);
      },
    };
  }, { p });
  page.on("pageerror", (e) => { failures++; console.log("PAGE EXCEPTION:", String(e).slice(0, 300)); });
  await page.goto(URL, { waitUntil: "networkidle" });
  await settle(page);
  await page.locator(".cv-project-open").first().click();
  await page.waitForSelector(".react-flow__minimap");
  await settle(page);
  if (await page.locator(".cv-recovery").count()) {
    await page.locator(".cv-recovery button", { hasText: "Keep what was saved" }).click();
    await settle(page);
  }
  return page;
};

/** Everything measured in one go. */
const measure = (page) => page.evaluate(() => {
  const rect = (el) => {
    if (!el || getComputedStyle(el).display === "none") return null;
    const r = el.getBoundingClientRect();
    return r.width && r.height ? { x: r.left, y: r.top, r: r.right, b: r.bottom, w: r.width, h: r.height } : null;
  };
  const mmEl = document.querySelector(".react-flow__minimap");
  const content = mmEl?.querySelector("svg, canvas") ?? null;
  const flowEl = document.querySelector(".cv-canvas .react-flow");
  const vp = document.querySelector(".react-flow__viewport");
  const m = new DOMMatrixReadOnly(getComputedStyle(vp).transform);
  const pane = rect(flowEl);
  const tabs = rect(document.querySelector(".cv-page-tabs"));
  // What the canvas shows, in page units: the pane down to the page tabs,
  // which lie over anything that runs under them.
  const shown = { x: pane.x, y: pane.y, r: pane.r, b: tabs ? Math.min(pane.b, tabs.y) : pane.b };
  const shows = { x: -m.e / m.a, y: -m.f / m.a, w: (shown.r - shown.x) / m.a, h: (shown.b - shown.y) / m.a };
  // The overview's window outline, and its devices, on the screen.
  let hole = null;
  let marks = [];
  let name = null;
  let tip = null;
  let picture = null;
  if (content?.tagName === "svg") {
    const ctm = content.getScreenCTM();
    const d = content.querySelector(".react-flow__minimap-mask")?.getAttribute("d") ?? "";
    const parts = d.split("M").filter(Boolean).map((s) => s.trim());
    const hx = parts[1]?.match(/^(-?[\d.e-]+),(-?[\d.e-]+)h(-?[\d.e-]+)v(-?[\d.e-]+)/);
    if (hx && ctm) {
      const [x, y, w, h] = hx.slice(1).map(Number);
      const p1 = new DOMPoint(x, y).matrixTransform(ctm);
      const p2 = new DOMPoint(x + w, y + h).matrixTransform(ctm);
      hole = { page: { x, y, w, h }, x: p1.x, y: p1.y, r: p2.x, b: p2.y };
    }
    marks = [...content.querySelectorAll(".react-flow__minimap-node")].map((n) => rect(n)).filter(Boolean);
    const by = content.getAttribute("aria-labelledby");
    name = (by && document.getElementById(by)?.textContent) || content.getAttribute("aria-label");
    tip = content.querySelector(":scope > title")?.textContent ?? content.getAttribute("title") ?? mmEl.getAttribute("title");
  } else if (content) {
    name = content.getAttribute("aria-label");
    tip = content.getAttribute("title") ?? mmEl.getAttribute("title");
    // One picture: what it shows is read from its pixels and from nothing
    // the overview says about itself.
    const r = content.getBoundingClientRect();
    const W = content.width;
    const H = content.height;
    const px = content.getContext("2d").getImageData(0, 0, W, H).data;
    const ratio = W / r.width;
    // The wash that lies over everything but the window, alone: the
    // picture's corner, inside the margin kept round the page.
    const wash = [px[0], px[1], px[2], px[3]];
    const grow = (b, x, y) => (b ? { x: Math.min(b.x, x), y: Math.min(b.y, y), r: Math.max(b.r, x + 1), b: Math.max(b.b, y + 1) } : { x, y, r: x + 1, b: y + 1 });
    // A device, bare inside the window or under the wash outside it: a
    // colour that is not the wash's own.
    const device = (x, y) => {
      if (x < 0 || y < 0 || x >= W || y >= H) return false;
      const i = 4 * (y * W + x);
      return px[i + 3] >= 32 && Math.abs(px[i] - wash[0]) + Math.abs(px[i + 1] - wash[1]) + Math.abs(px[i + 2] - wash[2]) > 40;
    };
    let clear = null;
    let drawn = null;
    let devices = 0;
    for (let y = 0; y < H; y++) {
      for (let x = 0; x < W; x++) {
        // Nothing painted: inside the window outline, between devices.
        if (px[4 * (y * W + x) + 3] === 0) clear = grow(clear, x, y);
        else if (device(x, y)) { drawn = grow(drawn, x, y); devices++; }
      }
    }
    // The page's own devices, from the document.
    const st = window.__cvStore.getState();
    const nodes = st.doc.pages.find((p) => p.id === st.doc.activePageId)?.nodes ?? [];
    let own = null;
    for (const n of nodes) {
      const x = n.position.x;
      const y = n.position.y;
      const w = n.width ?? 76;
      const h = n.height ?? 76;
      own = own ? { x: Math.min(own.x, x), y: Math.min(own.y, y), r: Math.max(own.r, x + w), b: Math.max(own.b, y + h) } : { x, y, r: x + w, b: y + h };
    }
    if (clear && drawn && own) {
      // Page units to one pixel of the picture, and the page point at its
      // corner, from where the devices were painted.
      // Bare in the window, an edge that falls inside a pixel is as solid
      // as it covers of it: a page some sixty pixels wide is read a
      // twentieth too wide by whole ones, and the outline, worked out from
      // that, is as much too small. And no device is drawn under a pixel.
      const bare = drawn.x >= clear.x && drawn.y >= clear.y && drawn.r <= clear.r && drawn.b <= clear.b;
      const solid = (x1, y1, x2, y2) => { let a = 0; for (let y = y1; y < y2; y++) for (let x = x1; x < x2; x++) a = Math.max(a, px[4 * (y * W + x) + 3]); return a / 255; };
      const left = bare ? drawn.x + 1 - solid(drawn.x, drawn.y, drawn.x + 1, drawn.b) : drawn.x;
      const right = bare ? drawn.r - 1 + solid(drawn.r - 1, drawn.y, drawn.r, drawn.b) : drawn.r;
      const top = bare ? drawn.y + 1 - solid(drawn.x, drawn.y, drawn.r, drawn.y + 1) : drawn.y;
      const rough = (own.r - own.x) / (right - left);
      const scale = bare && 76 / rough < ratio ? (own.r - own.x - 76) / (right - left - ratio) : rough;
      const ox = own.x - left * scale;
      const oy = own.y - top * scale;
      const kx = W / r.width;
      const ky = H / r.height;
      // Devices the page has at known places, looked for where the
      // picture should have them.
      const known = [nodes[0], nodes[Math.floor(nodes.length / 2)], nodes[nodes.length - 1], nodes[39], nodes[nodes.length - 40]].filter(Boolean);
      const found = known.filter((n) => {
        const cx = Math.round((n.position.x + (n.width ?? 76) / 2 - ox) / scale);
        const cy = Math.round((n.position.y + (n.height ?? 76) / 2 - oy) / scale);
        for (let dy = -2; dy <= 2; dy++) for (let dx = -2; dx <= 2; dx++) if (device(cx + dx, cy + dy)) return true;
        return false;
      }).length;
      picture = {
        scale, ox, oy, kx, ky, left: r.left, top: r.top, W, H, drawn, clear, devices, of: nodes.length,
        tall: (own.b - own.y) / scale, known: known.length, found,
      };
      hole = {
        page: { x: ox + clear.x * scale, y: oy + clear.y * scale, w: (clear.r - clear.x) * scale, h: (clear.b - clear.y) * scale },
        x: r.left + clear.x / kx, y: r.top + clear.y / ky, r: r.left + clear.r / kx, b: r.top + clear.b / ky,
        // Read to the pixel: four of the picture's pixels either way.
        slack: 4 * scale,
        aspectSlack: 2 / (clear.r - clear.x) + 2 / (clear.b - clear.y),
      };
      marks = [{ x: r.left + drawn.x / kx, y: r.top + drawn.y / ky, r: r.left + drawn.r / kx, b: r.top + drawn.b / ky }];
    }
  }
  // The title block: whether anything of it is cut off, and every word of
  // it against its own box.
  const titleEl = document.querySelector('[data-region="bp-title-block"]');
  let titleText = null;
  if (titleEl) {
    const box = titleEl.getBoundingClientRect();
    const out = [];
    for (const cell of titleEl.querySelectorAll("dt, dd")) {
      if (!cell.textContent) continue;
      const range = document.createRange();
      range.selectNodeContents(cell);
      const own = cell.parentElement.getBoundingClientRect();
      if ([...range.getClientRects()].some((r) => r.left < Math.max(box.left, own.left) - 0.75 || r.right > Math.min(box.right, own.right) + 0.75 || r.top < box.top - 0.75 || r.bottom > box.bottom + 0.75)) out.push(cell.textContent);
    }
    titleText = { scrollW: titleEl.scrollWidth, clientW: titleEl.clientWidth, scrollH: titleEl.scrollHeight, clientH: titleEl.clientHeight, out, cells: titleEl.querySelectorAll("dd").length };
  }
  const mm = rect(mmEl);
  // What is painted at the overview's own corners, a few pixels in.
  // A few pixels in from each corner, past the rounding of the frame.
  const inset = 3 + 0.3 * (parseFloat(mmEl ? getComputedStyle(mmEl).borderTopLeftRadius : "0") || 0);
  const over = mm ? [[mm.x + inset, mm.y + inset], [mm.r - inset, mm.y + inset], [mm.x + inset, mm.b - inset], [mm.r - inset, mm.b - inset]]
    .map(([x, y]) => document.elementFromPoint(x, y))
    .filter((el) => el?.closest(".react-flow__minimap") !== mmEl)
    .map((el) => (el ? `${el.tagName.toLowerCase()}.${[...el.classList].join(".")}` : "nothing")) : ["no overview"];
  const onTop = over.length === 0;
  return {
    win: { w: innerWidth, h: innerHeight },
    rem: parseFloat(getComputedStyle(document.documentElement).fontSize),
    pane, shown, shows, mm, content: rect(content), hole, marks, name, tip, onTop, over, picture, titleText,
    tabs,
    rulerLeft: rect(document.querySelector(".cv-ruler.is-left")),
    rulerTop: rect(document.querySelector(".cv-ruler.is-top")),
    tools: rect(document.querySelector(".cv-canvas-tools")),
    zoom: rect(document.querySelector(".cv-canvas-tools .cv-zoom-level")),
    legend: rect(document.querySelector(".cv-legend")),
    credit: rect(document.querySelector(".react-flow__attribution")),
    // The title block where it is drawn; its box either way.
    title: titleEl && getComputedStyle(titleEl).visibility !== "hidden" ? rect(titleEl) : null,
    titleBox: rect(titleEl),
    handles: [rect(document.querySelector(".cv-rail-left")), rect(document.querySelector(".cv-rail-right"))].filter(Boolean),
    dock: rect(document.querySelector(".cv-panel")),
    body: rect(document.querySelector(".cv-body")),
    far: Boolean(document.querySelector('[data-region="far-view"][data-devices]')),
  };
});

const overlap = (a, b) => Boolean(a && b) && a.x < b.r - 0.5 && b.x < a.r - 0.5 && a.y < b.b - 0.5 && b.y < a.b - 0.5;
const inside = (a, b, slack = 0.75) => Boolean(a && b) && a.x >= b.x - slack && a.y >= b.y - slack && a.r <= b.r + slack && a.b <= b.b + slack;
const near = (a, b, by) => Math.abs(a - b) <= by;
const fmt = (o) => o && `${Math.round(o.x)},${Math.round(o.y)}-${Math.round(o.r)},${Math.round(o.b)}`;

/** Failures kept per kind of check, with the states each failed in. */
const faults = new Map();
const expect = (kind, ok, state, detail = "") => {
  if (ok) return;
  if (!faults.has(kind)) faults.set(kind, []);
  faults.get(kind).push(`${state}${detail ? ` (${detail})` : ""}`);
};
const KINDS = [];
const kind = (k) => { KINDS.push(k); return k; };
const K = {
  floor: kind("the diagram keeps a height it can be used at"),
  inPane: kind("the overview lies wholly inside the canvas"),
  inWindow: kind("inside the window"),
  clearTabs: kind("clear of the page tabs"),
  clearDock: kind("clear of the dock"),
  margin: kind("with the legend's room on its right and below it"),
  onTop: kind("nothing is painted over it"),
  frame: kind("its picture is no larger than its frame"),
  marks: kind("every device it draws is inside its frame"),
  furniture: kind("it covers neither the canvas strip, the zoom value, the legend nor the credit"),
  hole: kind("its window outline is over what the canvas shows, down to the page tabs and no further"),
  picture: kind("a large page's devices are painted at one scale, where the page has them, clear of the picture's edge"),
  name: kind("it is named in the application's words"),
  tip: kind("its tooltip is the application's words, not the library's"),
  corners: kind("the legend and the credit sit inside the canvas, clear of the page tabs"),
  title: kind("the title block sits inside the canvas, above the page tabs, clear of the overview"),
  titleText: kind("nothing of the title block is cut off: every word of it is inside it"),
  titleLegend: kind("the title block and the legend keep clear of each other"),
  titleRoom: kind("the title block is drawn wherever it leaves the legend its heading and a line, clear of the credit, and nowhere else"),
  titleRulers: kind("the title block keeps clear of the rulers"),
  handles: kind("no fold handle is over the overview, the legend or the title block"),
};

const assess = (b, state) => {
  const furnitureGap = 1.15384615 * b.rem;
  const tabsTop = b.shown.b;
  const room = b.shown;
  const least = Math.min(12 * b.rem, b.body.h / 3);
  expect(K.floor, b.shown.b - b.shown.y >= least - 2, state, `${Math.round(b.shown.b - b.shown.y)} px of ${Math.round(b.body.h)}, at least ${Math.round(least)}`);
  expect(K.inPane, inside(b.mm, room), state, `${fmt(b.mm)} in ${fmt(room)}`);
  expect(K.inWindow, inside(b.mm, { x: 0, y: 0, r: b.win.w, b: b.win.h }) && b.mm.r <= b.win.w - 4, state, fmt(b.mm));
  expect(K.clearTabs, !overlap(b.mm, b.tabs), state, `${fmt(b.mm)} / ${fmt(b.tabs)}`);
  expect(K.clearDock, !overlap(b.mm, b.dock), state, `${fmt(b.mm)} / ${fmt(b.dock)}`);
  const right = b.pane.r - b.mm.r;
  const below = tabsTop - b.mm.b;
  expect(K.margin, near(right, furnitureGap, 1.5) && near(below, furnitureGap, 1.5), state, `right ${right.toFixed(1)}, below ${below.toFixed(1)}, legend's ${furnitureGap.toFixed(1)}`);
  expect(K.onTop, b.onTop, state, b.over.join(", "));
  expect(K.frame, inside(b.content, b.mm), state, `${fmt(b.content)} in ${fmt(b.mm)}`);
  const out = b.marks.filter((r) => !inside(r, b.mm, 1));
  expect(K.marks, b.marks.length > 0 && out.length === 0, state, `${out.length} of ${b.marks.length} outside, e.g. ${fmt(out[0])}`);
  expect(K.furniture, !overlap(b.mm, b.tools) && !overlap(b.mm, b.zoom) && !overlap(b.mm, b.legend) && !overlap(b.mm, b.credit), state);
  // The outline's centre, in the overview, is the canvas's centre; its
  // shape is the canvas's.
  const h = b.hole;
  const by = (size) => Math.max(2, size * 0.01, h.slack ?? 0);
  const holeOk = h && near(h.page.x, b.shows.x, by(b.shows.w)) && near(h.page.y, b.shows.y, by(b.shows.h))
    && near(h.page.w, b.shows.w, by(b.shows.w)) && near(h.page.h, b.shows.h, by(b.shows.h))
    && (h.r + h.x) / 2 >= b.mm.x && (h.r + h.x) / 2 <= b.mm.r && (h.b + h.y) / 2 >= b.mm.y && (h.b + h.y) / 2 <= b.mm.b
    && near((h.r - h.x) / (h.b - h.y), b.shows.w / b.shows.h, Math.max(0.03, h.aspectSlack ?? 0) * (b.shows.w / b.shows.h));
  const round = (o) => `${Math.round(o.x)},${Math.round(o.y)} ${Math.round(o.w)}x${Math.round(o.h)}`;
  expect(K.hole, holeOk, state, h ? `outline ${round(h.page)}, canvas ${round(b.shows)}, ${(b.picture?.scale ?? 0).toFixed(1)} to a pixel, in the overview ${fmt(h)} of ${fmt(b.mm)}` : "no outline");
  // A picture's devices: as tall as the page's are at the scale they are
  // wide, none against the picture's edge (cut off there, they would be),
  // and the ones looked for found where the page has them.
  const p = b.picture;
  if (p) {
    const tall = p.drawn.b - p.drawn.y;
    expect(K.picture, near(tall, p.tall, Math.max(3, p.tall * 0.04)) && p.drawn.x >= 1 && p.drawn.y >= 1 && p.drawn.r <= p.W - 1 && p.drawn.b <= p.H - 1
      && p.found === p.known && p.devices >= p.of / 4, state,
      `devices ${p.drawn.x},${p.drawn.y}-${p.drawn.r},${p.drawn.b} of ${p.W}x${p.H}, ${tall} tall for ${p.tall.toFixed(1)}, ${p.found} of ${p.known} found, ${p.devices} pixels for ${p.of}`);
  } else if (b.far || b.large) expect(K.picture, false, state, "its picture could not be read");
  expect(K.name, b.name === NAME, state, JSON.stringify(b.name));
  expect(K.tip, b.tip === NAME, state, JSON.stringify(b.tip));
  for (const [what, r] of [["legend", b.legend], ["credit", b.credit]]) {
    if (r) expect(K.corners, inside(r, room) && !overlap(r, b.tabs), state, `${what} ${fmt(r)} in ${fmt(room)}`);
  }
  for (const handle of b.handles) {
    for (const [what, r] of [["overview", b.mm], ["legend", b.legend], ["title block", b.title]]) {
      expect(K.handles, !overlap(handle, r), state, `${what} ${fmt(r)} / handle ${fmt(handle)}`);
    }
  }
  if (b.titleBox) {
    // What the block leaves of the legend's column above it, or, with no
    // legend, above the credit: 4.5 times the interface's size is the
    // legend's heading and a line or two. A pixel either side of that is
    // either answer.
    const least = 4.5 * b.rem;
    const left = b.legend ? b.titleBox.y - furnitureGap - b.legend.y - least : b.credit ? b.titleBox.y - furnitureGap - b.credit.b : 1;
    expect(K.titleRoom, b.title ? left >= -1.5 && !overlap(b.title, b.credit) : left < 1.5, state,
      `${b.title ? "drawn" : "not drawn"} with ${left.toFixed(1)} to spare: ${fmt(b.titleBox)} under ${fmt(b.legend ?? b.credit)}`);
  }
  if (b.title) {
    expect(K.title, inside(b.title, room) && !overlap(b.title, b.tabs) && !overlap(b.title, b.mm), state, `${fmt(b.title)} / ${fmt(b.mm)}`);
    const t = b.titleText;
    expect(K.titleText, t && t.cells === 6 && t.scrollW <= t.clientW && t.scrollH <= t.clientH && t.out.length === 0, state,
      t ? `${t.scrollW} wide in ${t.clientW}, ${t.scrollH} tall in ${t.clientH}${t.out.length ? `, outside it: ${t.out.join(" | ")}` : ""}` : "not read");
    if (b.legend) expect(K.titleLegend, !overlap(b.title, b.legend), state, `${fmt(b.title)} / ${fmt(b.legend)}`);
    expect(K.titleRulers, !overlap(b.title, b.rulerLeft) && !overlap(b.title, b.rulerTop), state, `${fmt(b.title)} / ${fmt(b.rulerLeft)}`);
  }
};

const SIZES = [[1440, 900], [1512, 982], [1280, 800], [1024, 700]];
const DOCKS = ["shut", "bottom", "right"];
const SCALES = ["auto", 0.5, 2];

const setDock = (page, dock) => page.evaluate((dock) => {
  const s = window.__cvStore.getState();
  if (dock === "shut") s.setPanelOpen(false);
  else if (dock === "bottom") s.requestPanelTab("objects");
  else { s.setDockPlacement("crawl", "right"); s.requestPanelTab("crawl"); }
}, dock);

// --- a page drawn with elements --------------------------------------------
let n = 0;
let page = await open(small, { width: SIZES[0][0], height: SIZES[0][1] });
for (const [w, h] of SIZES) {
  await page.setViewportSize({ width: w, height: h });
  for (const dock of DOCKS) {
    await setDock(page, dock);
    for (const scale of SCALES) {
      for (const pg of ["spread", "single"]) {
        const ground = n++ % 2 ? "light" : "dark";
        await page.evaluate(({ scale, pg, ground }) => {
          const s = window.__cvStore.getState();
          s.setSettings({ uiScale: scale, ground });
          s.setActivePage(pg);
          s.setCanvas({ colourBy: "role" });
        }, { scale, pg, ground });
        await settle(page);
        const state = `${w}x${h} dock ${dock}, size ${scale}, ${pg}, ${ground}`;
        const b = await measure(page);
        if (!b.mm) { expect(K.inPane, false, state, "no overview"); continue; }
        assess(b, state);
        if (SHOTS && dock === "shut" && scale === "auto" && pg === "spread") await page.screenshot({ path: `${SHOTS}/corners-${w}x${h}.png` });
      }
    }
  }
}

// --- what the strip folds away ----------------------------------------------
{
  await page.setViewportSize({ width: 1024, height: 700 });
  await setDock(page, "bottom");
  await page.evaluate(() => window.__cvStore.getState().setSettings({ uiScale: 2 }));
  await settle(page);
  const controls = () => page.evaluate(() => {
    const out = { seen: 0, hidden: 0, blocked: [] };
    for (const el of document.querySelectorAll(".cv-canvas-tools .cv-icon-btn")) {
      const cs = getComputedStyle(el);
      if (el.closest("details:not([open]) > :not(summary)") || cs.display === "none") continue;
      if (cs.visibility === "hidden") { out.hidden++; continue; }
      out.seen++;
      const r = el.getBoundingClientRect();
      const at = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2);
      if (!at || !(el === at || el.contains(at) || (el.disabled && at.closest(".cv-canvas-tools")))) out.blocked.push(el.getAttribute("title") ?? el.textContent);
    }
    return out;
  });
  const more = page.locator('[data-region="strip-more"]');
  const height = () => page.evaluate(() => Math.round(document.querySelector(".cv-canvas .react-flow").getBoundingClientRect().height));
  const folded = await controls();
  const before = await height();
  check("where the diagram would have no height, the strip is one row and its last button opens the rest", (await more.isVisible()) && folded.hidden > 0 && folded.blocked.length === 0, JSON.stringify(folded));
  await more.click();
  await settle(page);
  const open = await controls();
  check("opened, every control of the strip is in sight and answers", open.hidden === 0 && open.blocked.length === 0 && open.seen === folded.seen + folded.hidden, JSON.stringify(open));
  check("and the diagram under it has not moved", (await height()) === before, `${before} and ${await height()}`);
  if (SHOTS) await page.screenshot({ path: `${SHOTS}/strip-open.png` });
  await page.locator('.cv-canvas-tools [data-region="colour-menu"]').click();
  await settle(page);
  check("a menu in it opens as it does on a wide strip", await page.locator('[data-region="colour-role"]').isVisible());
  await page.keyboard.press("Escape");
  await page.keyboard.press("Escape");
  await settle(page);
  check("Escape closes the menu, then the rows, with the focus on the button", (await controls()).hidden === folded.hidden && (await more.evaluate((el) => el === document.activeElement)));

  // Its words come after its rows: a strip that has not the room for one
  // row, kept to one or not, has none; and what it is does not depend on
  // what it was, a control that came or a window made larger.
  const words = [];
  const kept = new Map();
  const depends = [];
  const kinds = new Set();
  const look = async (w, h, dock, pen) => {
    await page.setViewportSize({ width: w, height: h });
    await setDock(page, dock);
    await page.evaluate((pen) => window.__cvStore.getState().setInkTool(pen ? { mode: "pen", color: "#c0392b", width: 3 } : null), pen);
    await settle(page);
    const got = await page.evaluate(() => {
      const strip = document.querySelector(".cv-canvas-tools");
      const rows = strip.dataset.rows === "one" ? "kept to one" : strip.getBoundingClientRect().height > 1.5 * parseFloat(getComputedStyle(strip).minHeight) ? "several" : "one";
      return { rows, fit: strip.dataset.fit ?? "whole", words: [...strip.querySelectorAll(".cv-icon-word")].filter((el) => el.getClientRects().length).length, out: strip.querySelectorAll("[data-over]").length };
    });
    const at = `${w}x${h}, dock ${dock}, pen ${pen ? "on" : "off"}`;
    kinds.add(got.rows);
    if (got.rows !== "one" && (got.words > 0 || got.fit !== "tight")) words.push(`${at}: ${JSON.stringify(got)}`);
    const was = kept.get(at);
    if (was && was !== JSON.stringify(got)) depends.push(`${at}: ${was} then ${JSON.stringify(got)}`);
    kept.set(at, JSON.stringify(got));
  };
  for (const [w, h] of [[1280, 800], [1280, 1100], [1280, 800], [2200, 1400], [1280, 800], [1024, 700], [1280, 1100]]) {
    for (const [dock, pen] of [["bottom", false], ["bottom", true], ["shut", true], ["bottom", true], ["bottom", false]]) await look(w, h, dock, pen);
  }
  check("a strip that is short of room has given up its words before any of its rows, kept to one row as well", words.length === 0 && kinds.size >= 2 && kinds.has("kept to one"), `${[...kinds].join(", ")}; ${words.slice(0, 3).join("; ")}`);
  check("and is drawn the same in the same window, whatever it was before", depends.length === 0, depends.slice(0, 3).join("; "));
  await page.evaluate(() => window.__cvStore.getState().setInkTool(null));
}

// --- a click and a drag on it ---------------------------------------------------
const centre = (page) => page.evaluate(() => {
  const m = new DOMMatrixReadOnly(getComputedStyle(document.querySelector(".react-flow__viewport")).transform);
  const pane = document.querySelector(".cv-canvas .react-flow").getBoundingClientRect();
  return { x: (pane.width / 2 - m.e) / m.a, y: (pane.height / 2 - m.f) / m.a, zoom: m.a };
});
/** The page point under a screen point of the overview. */
const pagePoint = (b, sx, sy) => page.evaluate(({ sx, sy, picture }) => {
  const svg = document.querySelector(".react-flow__minimap svg");
  if (svg) {
    const p = new DOMPoint(sx, sy).matrixTransform(svg.getScreenCTM().inverse());
    return { x: p.x, y: p.y };
  }
  // A picture: by where its devices were found painted.
  if (!picture) return null;
  return { x: picture.ox + (sx - picture.left) * picture.kx * picture.scale, y: picture.oy + (sy - picture.top) * picture.ky * picture.scale };
}, { sx, sy, picture: b.picture });
const clickAndDrag = async (label) => {
  const results = [];
  for (const [w, h] of SIZES) {
    await page.setViewportSize({ width: w, height: h });
    await setDock(page, "shut");
    await page.evaluate(() => window.__cvStore.getState().setSettings({ uiScale: "auto" }));
    await settle(page);
    let b = await measure(page);
    // A click a quarter of the way in from its top-left corner.
    const sx = b.mm.x + b.mm.w * 0.25;
    const sy = b.mm.y + b.mm.h * 0.3;
    const want = await pagePoint(b, sx, sy);
    if (!want || !b.hole) { results.push([`${label} ${w}x${h}: the overview says where its picture is`, false, ""]); continue; }
    const before = await centre(page);
    await page.mouse.click(sx, sy);
    await settle(page);
    const after = await centre(page);
    const tol = Math.max(8, (b.hole ? (b.hole.page.w / (b.hole.r - b.hole.x)) : 10) * 3) + (b.hole.slack ?? 0);
    results.push([`${label} ${w}x${h}: a click on the overview centres the canvas there`,
      near(after.x, want.x, tol) && near(after.y, want.y, tol) && near(after.zoom, before.zoom, 1e-3),
      `wanted ${Math.round(want.x)},${Math.round(want.y)}, centre ${Math.round(after.x)},${Math.round(after.y)} (was ${Math.round(before.x)},${Math.round(before.y)})`]);
    // A drag from the outline's centre moves the view with it.
    b = await measure(page);
    const hx = (b.hole.x + b.hole.r) / 2;
    const hy = (b.hole.y + b.hole.b) / 2;
    const from = await pagePoint(b, hx, hy);
    const to = await pagePoint(b, hx + 20, hy + 12);
    await page.mouse.move(hx, hy);
    await page.mouse.down();
    for (let i = 1; i <= 10; i++) await page.mouse.move(hx + 2 * i, hy + 1.2 * i);
    await page.mouse.up();
    await settle(page);
    const dragged = await centre(page);
    const dx = dragged.x - after.x;
    const dy = dragged.y - after.y;
    results.push([`${label} ${w}x${h}: a drag on it moves the view as far as it went on the overview`,
      near(dx, to.x - from.x, Math.abs(to.x - from.x) * 0.2 + 2) && near(dy, to.y - from.y, Math.abs(to.y - from.y) * 0.2 + 2),
      `moved ${Math.round(dx)},${Math.round(dy)}, wanted ${Math.round(to.x - from.x)},${Math.round(to.y - from.y)}`]);
  }
  return results;
};
await page.evaluate(() => { const s = window.__cvStore.getState(); s.setActivePage("spread"); s.setSettings({ ground: "dark" }); });
await settle(page);
const elementResults = await clickAndDrag("elements");

// --- the blueprint title block beside it -------------------------------------
// With the legend drawn, the docks open and shut, and the rulers on and off
// by turns: the title block stands at the left, where the legend and the
// left ruler are.
let blocks = 0;
let titles = 0;
let ordinary = 0;
let legends = 0;
let ruled = 0;
for (const [w, h] of SIZES) {
  await page.setViewportSize({ width: w, height: h });
  for (const dock of DOCKS) {
    await setDock(page, dock);
    for (const scale of SCALES) {
      const rulers = n++ % 2 === 0;
      await page.evaluate(({ scale, rulers }) => {
        const s = window.__cvStore.getState();
        s.setSettings({ canvasTheme: "blueprint-classic", blueprintTitleBlock: true, uiScale: scale });
        s.setActivePage("linked");
        s.setCanvas({ rulers });
      }, { scale, rulers });
      await settle(page);
      const b = await measure(page);
      const state = `blueprint ${w}x${h} dock ${dock}, size ${scale}${rulers ? ", rulers" : ""}`;
      if (!b.titleBox) expect(K.title, false, state, "no title block");
      else blocks++;
      if (b.title) titles++;
      if (b.title && scale !== 2) ordinary++;
      if (b.legend) legends++;
      if (b.rulerLeft) ruled++;
      if (b.mm) assess(b, state);
      if (SHOTS && scale === "auto" && (dock === "shut" || (w === 1024 && dock === "bottom"))) await page.screenshot({ path: `${SHOTS}/blueprint-${w}x${h}-${dock}.png` });
    }
  }
}
// At twice the interface's size a canvas under a dock is too short for the
// title block and the legend both, and the block gives way there: each such
// state is held to that by its own check.
const STATES = SIZES.length * DOCKS.length * SCALES.length;
check("the title block was looked at in every blueprint state, beside the legend, with the rulers in half of them", blocks === STATES && legends === STATES && ruled >= STATES / 3,
  `${blocks} title blocks, ${legends} legends, ${ruled} with rulers`);
check("it is drawn in every one at the interface's own size and at half of it, and in most at twice it", ordinary === SIZES.length * DOCKS.length * 2 && titles > STATES * 0.8,
  `${ordinary} of ${SIZES.length * DOCKS.length * 2}, ${titles} of ${STATES} in all`);
await page.evaluate(() => {
  const s = window.__cvStore.getState();
  s.setSettings({ canvasTheme: "classic", blueprintTitleBlock: false, uiScale: "auto" });
  s.setCanvas({ rulers: false });
});
await page.close();

// --- a page drawn from far out ----------------------------------------------
// At twice the pixel density, as a laptop's screen has: its picture is read
// to the pixel.
page = await open(large, { width: SIZES[0][0], height: SIZES[0][1] }, 2);
let farSeen = false;
let pictures = 0;
for (const [w, h] of SIZES) {
  await page.setViewportSize({ width: w, height: h });
  for (const dock of DOCKS) {
    await setDock(page, dock);
    for (const scale of SCALES) {
      const ground = n++ % 2 ? "light" : "dark";
      await page.evaluate(({ scale, ground }) => window.__cvStore.getState().setSettings({ uiScale: scale, ground }), { scale, ground });
      await settle(page);
      const b = await measure(page);
      farSeen ||= b.far;
      const state = `far ${w}x${h} dock ${dock}, size ${scale}, ${ground}`;
      if (!b.mm) { expect(K.inPane, false, state, "no overview"); continue; }
      b.large = true;
      if (b.picture) pictures++;
      assess(b, state);
      if (SHOTS && dock === "shut" && scale === "auto") await page.screenshot({ path: `${SHOTS}/far-${w}x${h}.png` });
    }
  }
}
check("the large page is drawn from far out", farSeen);
check("and its overview was read from its pixels in every state", pictures === SIZES.length * DOCKS.length * SCALES.length, `${pictures} pictures read`);
// Moved, zoomed in and resized, the picture is still the page's: the
// devices it keeps painted from one frame to the next are the ones under
// the outline it paints afresh.
const farResults = await clickAndDrag("far view");
const zoomNow = () => page.evaluate(() => new DOMMatrixReadOnly(getComputedStyle(document.querySelector(".react-flow__viewport")).transform).a);
/** Turns the wheel over a point of the canvas until the zoom has passed `to`. */
const wheelTo = async (fx, fy, to) => {
  const pane = await page.evaluate(() => { const r = document.querySelector(".cv-canvas .react-flow").getBoundingClientRect(); return { x: r.left, y: r.top, w: r.width, h: r.height }; });
  await page.mouse.move(pane.x + pane.w * fx, pane.y + pane.h * fy);
  const inwards = (await zoomNow()) < to;
  for (let i = 0; i < 60 && ((await zoomNow()) < to) === inwards; i++) { await page.mouse.wheel(0, inwards ? -120 : 120); await page.waitForTimeout(16); }
  await settle(page);
};
for (const [w, h] of [SIZES[3], SIZES[0]]) {
  await page.setViewportSize({ width: w, height: h });
  await settle(page);
  for (const [fx, fy, to] of [[0.3, 0.35, 0.55], [0.7, 0.6, 0.2]]) {
    await wheelTo(fx, fy, to);
    const b = await measure(page);
    b.large = true;
    assess(b, `far ${w}x${h} moved by the wheel to zoom ${(await zoomNow()).toFixed(2)}`);
  }
}

for (const k of KINDS) {
  const f = faults.get(k) ?? [];
  check(k, f.length === 0, f.length ? `${f.length} state(s): ${f.slice(0, 4).join("; ")}` : "");
}
for (const [name, ok, detail] of [...elementResults, ...farResults]) check(name, ok, detail);

await browser.close();
console.log(failures === 0 ? "\nall checks passed" : `\n${failures} check(s) failed`);
process.exit(failures === 0 ? 0 : 1);
