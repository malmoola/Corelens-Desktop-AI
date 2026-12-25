// Pictures of the four automatic layouts, and the counts each is held to,
// run by hand. Not one of the checked harnesses: it writes pictures and
// numbers for a person to look at, before a change to a layout and after.
//
// The pages are the nine invented topologies the layouts' tests read
// (src/lib/layoutFixtures.ts). Each is loaded as it starts, a layout is
// pressed in the list beside Arrange by layer, and the page is pictured as
// the press leaves the view and at 100 % where it is fullest. What is
// printed for each is the size, what sits on what, the links that cross and
// the links through a device that is not one of their ends
// (src/lib/layoutRules.ts), how far out the view went, what a second press
// and a Tidy after it moved, and how far a name as drawn is over the room
// kept for it.
//
//     npm run dev            # in another terminal
//     OUT=/some/folder node e2e/layoutshots.mjs   # by default, corelens-layout-shots
//                                                 # in the system temporary folder
//
//   TOPO     a regular expression over the topologies' keys (default: all
//            but the page of a thousand devices)
//   LAYOUT   a regular expression over start, layers, hub, mesh, tidy
//            (default: the four layouts; start is the page as it opens)
//   PAGES    a JSON file of further topologies to picture, each as the
//            tests' are: { key, title, nodes, edges, facts }
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { chromium, settle } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
// Outside the repository unless told otherwise, so the pictures are never
// swept into a commit.
const OUT = process.env.OUT ?? join(tmpdir(), "corelens-layout-shots");
const TOPO = new RegExp(process.env.TOPO ?? "^[1-8]-");
const LAYOUT = new RegExp(process.env.LAYOUT ?? "layers|hub|mesh|tidy");
const PAGES = process.env.PAGES ? JSON.parse(readFileSync(process.env.PAGES, "utf8")) : [];
mkdirSync(OUT, { recursive: true });
const NOW = 1756000000000;
const PANE = { width: 1600, height: 1000 };

// The list beside Arrange by layer, in its order.
const LAYOUTS = [
  { key: "layers", region: "layout-layers" },
  { key: "hub", region: "layout-radial" },
  { key: "mesh", region: "layout-force" },
  { key: "tidy", region: "layout-tidy" },
];

const browser = await chromium.launch();

/** The topologies, from the application's own module. */
async function fixtures() {
  const page = await browser.newPage();
  await page.goto(URL, { waitUntil: "domcontentloaded" });
  const all = await page.evaluate(async () => (await import("/src/lib/layoutFixtures.ts")).LAYOUT_FIXTURES.map((build) => build()));
  await page.close();
  return [...all, ...PAGES];
}

/** A page of the application with one project in it: the topology. */
async function open(fixture) {
  const project = {
    meta: { id: `layouts-${fixture.key}`, name: fixture.title, createdAt: NOW, updatedAt: NOW },
    documentVersion: 1,
    document: { nodes: fixture.nodes, edges: fixture.edges, probes: [], canvas: { legendHidden: true } },
  };
  const page = await browser.newPage({ viewport: { width: 1600, height: 1000 } });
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
        if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1", minimap: "0" });
        return Promise.resolve([]);
      },
    };
  }, { p: project });
  page.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));
  await page.goto(URL, { waitUntil: "networkidle" });
  await settle(page);
  await page.locator(".cv-project-open").first().click();
  await page.waitForSelector(".react-flow");
  await settle(page);
  // Every device drawn, none folded behind a chip, and no overview box
  // over a corner of the picture.
  await page.evaluate(() => window.__cvStore.getState().setSettings({ minimap: false, foldFans: false }));
  await settle(page);
  // The diagram's own window is what is pictured, at 1600 x 1000.
  for (let i = 0; i < 3; i++) {
    const pane = await page.locator(".react-flow").boundingBox();
    if (Math.round(pane.width) === PANE.width && Math.round(pane.height) === PANE.height) break;
    const now = page.viewportSize();
    await page.setViewportSize({ width: Math.round(now.width + PANE.width - pane.width), height: Math.round(now.height + PANE.height - pane.height) });
    await settle(page);
  }
  return page;
}

const places = (page) => page.evaluate(() => {
  const s = window.__cvStore.getState();
  const pg = s.doc.pages.find((p) => p.id === s.doc.activePageId) ?? s.doc.pages[0];
  return { at: Object.fromEntries(pg.nodes.map((n) => [n.id, [n.position.x, n.position.y]])), steps: s.past.length, said: s.statusMessage ?? "" };
});
const movedBetween = (a, b) => Object.keys(b.at).filter((id) => !a.at[id] || Math.abs(a.at[id][0] - b.at[id][0]) >= 0.5 || Math.abs(a.at[id][1] - b.at[id][1]) >= 0.5).length;

async function press(page, region) {
  await page.locator('[data-region="layout-menu"]').click();
  await page.locator(`[data-region="${region}"]`).click();
  await settle(page);
}

/** The counts the layouts are held to, of the page as it stands, by the
 *  application's own modules. The pairs, grids and blocks are those the
 *  layout draws of the page as it started. */
const measured = (page, fixture, key) => page.evaluate(async ({ fixture, key }) => {
  const [{ layoutReport, reportLine }, { arrangePage, footprintsOf }, { tierLayout }, { hubLayout }] = await Promise.all([
    import("/src/lib/layoutRules.ts"), import("/src/lib/layoutScope.ts"), import("/src/lib/tierLayout.ts"), import("/src/lib/hubLayout.ts"),
  ]);
  const s = window.__cvStore.getState();
  const pg = s.doc.pages.find((p) => p.id === s.doc.activePageId) ?? s.doc.pages[0];
  // What a layout places: the devices, not a section drawn round them.
  const asStarted = arrangePage(fixture.nodes, fixture.edges, key === "hub" ? hubLayout : tierLayout);
  const laidOut = new Set(asStarted.devices.map((d) => d.id));
  const drawn = asStarted.result;
  const feet = footprintsOf(pg.nodes, pg.edges);
  const devices = pg.nodes.filter((n) => laidOut.has(n.id) && feet.has(n.id)).map((n) => ({ id: n.id, x: n.position.x, y: n.position.y, foot: feet.get(n.id) }));
  const report = layoutReport({
    devices, links: pg.edges, unitOf: drawn.unitOf, owner: drawn.owner, blockOf: drawn.blockOf,
    pairs: fixture.facts.pairs, level: key === "layers" ? fixture.facts.level : undefined,
    before: new Map(fixture.nodes.map((n) => [n.id, n.position])), fixed: fixture.facts.locked,
  });
  // The window of the diagram's size that holds the most devices.
  let best = { count: -1, x: 0, y: 0 };
  for (const d of devices) {
    const x = d.x - 120, y = d.y - 80;
    const count = devices.filter((o) => o.x >= x && o.x + o.foot.width <= x + 1600 && o.y >= y && o.y + o.foot.height <= y + 1000).length;
    if (count > best.count) best = { count, x, y };
  }
  return { line: reportLine(report), report, fullest: best, feet: Object.fromEntries(devices.map((d) => [d.id, { w: d.foot.labelW, h: d.foot.labelH }])) };
}, { fixture, key });

const zoomNow = (page) => page.evaluate(() => new DOMMatrixReadOnly(getComputedStyle(document.querySelector(".react-flow__viewport")).transform).a);

/** Goes to a place at 100 % the way a saved view does. */
async function goTo(page, x, y) {
  await page.evaluate(({ x, y }) => window.__cvStore.getState().setCanvas({ viewpoints: [{ id: "shot", name: "Shot", x, y, zoom: 1 }] }), { x, y });
  await settle(page);
  await page.evaluate(() => document.activeElement?.blur());
  await page.keyboard.press("Alt+Digit1");
  await page.waitForTimeout(400);
  await settle(page);
}

/** The furthest a name as drawn is over the room kept for it, over the
 *  devices in the window, in pixels of the page. Only a name wider or
 *  taller than its room can sit on a neighbour. */
const nameRoom = (page, feet) => page.evaluate((feet) => {
  const zoom = new DOMMatrixReadOnly(getComputedStyle(document.querySelector(".react-flow__viewport")).transform).a;
  let worst = -Infinity, seen = 0;
  for (const el of document.querySelectorAll(".react-flow__node")) {
    const kept = feet[el.getAttribute("data-id")];
    if (!kept) continue;
    let x1 = Infinity, y1 = Infinity, x2 = -Infinity, y2 = -Infinity;
    for (const part of el.querySelectorAll(".cv-glyph-label, .cv-glyph-addr, .cv-node-links, .cv-node-maint")) {
      const r = part.getBoundingClientRect();
      if (r.width === 0 || r.height === 0) continue;
      x1 = Math.min(x1, r.left); y1 = Math.min(y1, r.top); x2 = Math.max(x2, r.right); y2 = Math.max(y2, r.bottom);
    }
    if (x2 < x1) continue;
    seen++;
    worst = Math.max(worst, (x2 - x1) / zoom - kept.w, (y2 - y1) / zoom - kept.h);
  }
  return { seen, over: seen ? Math.round(worst * 10) / 10 : 0 };
}, feet);

const results = {};
for (const fixture of await fixtures()) {
  if (!TOPO.test(fixture.key) && !(PAGES.includes(fixture) && !process.env.TOPO)) continue;
  const dir = join(OUT, fixture.key);
  mkdirSync(dir, { recursive: true });
  console.log(`\n== ${fixture.key}: ${fixture.title} (${fixture.nodes.length} objects, ${fixture.edges.length} links)`);
  results[fixture.key] = {};
  if (LAYOUT.test("start")) {
    const page = await open(fixture);
    await page.locator('[data-region="fit-view"]').click();
    await page.waitForTimeout(400);
    await settle(page);
    await page.locator(".react-flow").screenshot({ path: join(dir, "start-fit.png") });
    await page.close();
  }
  for (const layout of LAYOUTS) {
    if (!LAYOUT.test(layout.key)) continue;
    const page = await open(fixture);
    const start = await places(page);
    await press(page, layout.region);
    const first = await places(page);
    const m = await measured(page, fixture, layout.key);
    // The view as the press left it, before anything else moves it.
    await page.waitForTimeout(300);
    await settle(page);
    const shown = await zoomNow(page);
    await page.locator(".react-flow").screenshot({ path: join(dir, `${layout.key}-fit.png`) });
    await goTo(page, Math.round(-m.fullest.x), Math.round(-m.fullest.y));
    const room = await nameRoom(page, m.feet);
    await page.locator(".react-flow").screenshot({ path: join(dir, `${layout.key}-100.png`) });
    // Pressed again, and Tidy after it.
    await press(page, layout.region);
    const second = await places(page);
    await press(page, "layout-tidy");
    const tidied = await places(page);
    const out = {
      ...m.report, sample: undefined, said: first.said, fitZoom: Math.round(shown * 1000) / 1000,
      moved: movedBetween(start, first), undoSteps: first.steps - start.steps,
      again: { moved: movedBetween(first, second), undoSteps: second.steps - first.steps, said: second.said },
      tidyAfter: { moved: movedBetween(second, tidied), said: tidied.said },
      nameOverRoom: room,
    };
    results[fixture.key][layout.key] = out;
    console.log(`  ${layout.key.padEnd(6)} ${m.line}  view at ${Math.round(shown * 100)} %  moved ${out.moved} in ${out.undoSteps} step(s); again ${out.again.moved} in ${out.again.undoSteps}; Tidy after ${out.tidyAfter.moved}; names over their room by ${room.over} px (${room.seen} seen)`);
    if (m.report.sample.length) console.log(`         ${m.report.sample.slice(0, 4).join(" | ")}`);
    await page.close();
  }
  writeFileSync(join(OUT, "counts.json"), JSON.stringify(results, null, 1));
}

await browser.close();
console.log(`\npictures and counts.json in ${OUT}`);
