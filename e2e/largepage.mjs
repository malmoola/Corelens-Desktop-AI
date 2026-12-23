// A page large enough to be drawn only where it is in sight (500 objects
// and more), driven through the real app. What is held: zoomed in on one
// part, such a page keeps elements only for what the window shows; a link
// bent by hand through a point far from its two devices is still drawn when
// that stretch of it is in the window and its devices are not, as on a
// smaller page; and a print at 1:1 from a zoomed-in corner goes to paper
// with every link and every hop, the ones that were out of sight included.
// The page is held as elements here; drawn as an overview from far out it is
// farview.mjs's. Invented names only.
//
//     npm run dev            # in another terminal
//     node e2e/largepage.mjs
import { chromium, settle } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const SIZE = 76;
const device = (id, label, x, y, deviceType = "access-switch") => ({
  id, type: "device", position: { x, y }, width: SIZE, height: SIZE,
  data: { label, deviceType, tags: [], addresses: [], locked: false, maintenance: false, showDetails: false },
});
const link = (id, source, target, ends = {}, more = {}) => ({
  id, source, target, type: "live", ...ends,
  data: { sourcePortLabel: "", targetPortLabel: "", label: "", pathType: "straight", direction: "none", width: 2,
    color: "#2fbf6b", enabled: true, maintenance: false, healthRule: { type: "manual", manualStatus: "unknown" }, ...more },
});
const packageOf = (id, name, nodes, edges) => ({
  meta: { id, name, customer: "", site: "", ticket: "", engineer: "", description: "", createdAt: NOW, updatedAt: NOW, archived: false },
  documentVersion: 1,
  document: { nodes, edges, probes: [], canvas: { nodeStyle: "glyph" } },
});

const browser = await chromium.launch();
/** A page with one project behind a stubbed backend, opened and fitted. */
const open = async (p) => {
  const page = await browser.newPage({ viewport: { width: 1500, height: 950 } });
  await page.addInitScript(({ p }) => {
    localStorage.setItem("corelens.view.farView", "0");
    let next = 1;
    window.__cvExportGroupsOpen = true;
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
  }, { p });
  page.on("pageerror", (e) => { failures++; console.log("PAGE EXCEPTION:", String(e).slice(0, 300)); });
  await page.goto(URL, { waitUntil: "networkidle" });
  await settle(page);
  await page.locator(".cv-project-open").first().click();
  await page.waitForSelector(".react-flow__node");
  await settle(page);
  const st = (fn, arg) => page.evaluate(fn, arg);
  await st(() => window.__cvStore.getState().requestFit());
  await settle(page);
  const viewport = () => st(() => {
    const m = /translate\(([-\d.]+)px, ([-\d.]+)px\) scale\(([-\d.]+)\)/.exec(document.querySelector(".react-flow__viewport").style.transform);
    return { x: +m[1], y: +m[2], zoom: +m[3] };
  });
  const pane = await page.locator(".react-flow__pane").boundingBox();
  /** Zooms in with the wheel on a point of the page until the zoom is at least `to`; says what part of the page the window then shows. */
  const zoomOn = async (x, y, to) => {
    let v = await viewport();
    await page.mouse.move(pane.x + v.x + x * v.zoom, pane.y + v.y + y * v.zoom);
    for (let i = 0; i < 80 && (await viewport()).zoom < to; i++) { await page.mouse.wheel(0, -240); await settle(page); }
    v = await viewport();
    return { zoom: v.zoom, x1: -v.x / v.zoom, y1: -v.y / v.zoom, x2: (pane.width - v.x) / v.zoom, y2: (pane.height - v.y) / v.zoom };
  };
  const drawn = () => st(() => {
    const paths = [...document.querySelectorAll(".react-flow__edge-path")].map((e) => e.getAttribute("d") ?? "");
    return { devices: document.querySelectorAll(".react-flow__node").length, links: paths.length, hops: paths.reduce((n, d) => n + (d.match(/A/g) ?? []).length, 0), paths };
  });
  return { page, st, zoomOn, drawn };
};

// ---- a link bent by hand through a point far from its two devices --------
{
  // Two devices on one line and their link taken up and over through a point
  // well above both; the rest of the page far below.
  const bent = (spare) => {
    const nodes = [device("a", "EDGE-A", 0, 0), device("b", "EDGE-B", 600, 0), device("top", "SPARE-TOP", 300, -900)];
    for (let i = 0; i < spare; i++) nodes.push(device(`f${i}`, `SPARE-${i}`, (i % 30) * 120, 400 + Math.floor(i / 30) * 120, "workstation"));
    return packageOf("bent", "Bent", nodes, [link("ab", "a", "b", { sourceHandle: "t", targetHandle: "t" }, { waypoints: [{ x: 300, y: -250 }] })]);
  };
  for (const [what, spare] of [["a large page", 520], ["a page under the size", 480]]) {
    const p = bent(spare);
    const a = await open(p);
    const win = await a.zoomOn(300, -250, 6);
    const now = await a.drawn();
    const inWindow = win.x1 < 300 && 300 < win.x2 && win.y1 < -250 && -250 < win.y2;
    check(`${what}: the window shows the bend and neither device`, inWindow && win.y2 < 0, JSON.stringify(win));
    if (spare === 520) check(`${what}: only what is in sight is an element there`, now.devices < 100, JSON.stringify({ devices: now.devices, of: p.document.nodes.length }));
    check(`${what}: the link is drawn, through its bend`, now.links === 1 && now.paths[0].includes("300,-250"), JSON.stringify({ links: now.links, path: (now.paths[0] ?? "").slice(0, 80) }));
    await a.page.close();
  }
  // The same page without the bend is drawn only where it is in sight.
  const p = bent(520);
  p.document.edges = [link("ab", "a", "b", { sourceHandle: "r", targetHandle: "l" })];
  const a = await open(p);
  await a.zoomOn(300, 38, 2);
  const now = await a.drawn();
  check("a large page with no such link keeps elements only for what is in sight", now.devices < 100 && now.links === 1, JSON.stringify({ devices: now.devices, of: p.document.nodes.length, links: now.links }));
  // Bent by hand while it is open, the link stays drawn and the page is
  // still drawn only where it is in sight.
  await a.st(() => window.__cvStore.getState().updateEdgeData("ab", { waypoints: [{ x: 300, y: -250 }] }));
  await settle(a.page);
  const whole = await a.drawn();
  check("and still does once a link on it is bent far from its devices, that link drawn once", whole.devices < 100 && whole.links === 1 && whole.paths[0].includes("300,-250"), JSON.stringify({ devices: whole.devices, of: p.document.nodes.length, links: whole.links }));
  await a.st(() => window.__cvStore.getState().updateEdgeData("ab", { waypoints: [] }));
  await settle(a.page);
  const back = await a.drawn();
  check("and only where it is in sight again once the bend is taken out", back.devices < 100 && back.links === 1, JSON.stringify({ devices: back.devices, links: back.links }));
  await a.page.close();
}

// ---- a print at 1:1 from a zoomed-in corner ------------------------------
{
  // Thirty rows crossing thirty columns: nine hundred hops.
  const N = 30, FIRST = 600, STEP = 120, END = FIRST + N * STEP + 400;
  const grid = (spare) => {
    const nodes = [], edges = [];
    for (let i = 0; i < N; i++) {
      const at = FIRST + i * STEP;
      nodes.push(device(`rw${i}`, `ROW-W${i}`, 0, at), device(`re${i}`, `ROW-E${i}`, END, at));
      edges.push(link(`row${i}`, `rw${i}`, `re${i}`, { sourceHandle: "r", targetHandle: "l" }));
      nodes.push(device(`cn${i}`, `COL-N${i}`, at, 0), device(`cs${i}`, `COL-S${i}`, at, END));
      edges.push(link(`col${i}`, `cn${i}`, `cs${i}`, { sourceHandle: "b", targetHandle: "t" }));
    }
    for (let i = 0; i < spare; i++) nodes.push(device(`f${i}`, `SPARE-${i}`, END + 400 + (i % 20) * 120, Math.floor(i / 20) * 120, "workstation"));
    return packageOf("grid", "Grid", nodes, edges);
  };
  for (const [what, spare] of [["a large page", 400], ["a page under the size", 370]]) {
    const p = grid(spare);
    const a = await open(p);
    const fitted = await a.drawn();
    check(`${what}: fitted, every link is drawn with its hops`, fitted.links === 2 * N && fitted.hops === N * N, JSON.stringify({ links: fitted.links, hops: fitted.hops }));
    await a.zoomOn(900, 900, 1);
    const zoomed = await a.drawn();
    if (spare === 400) check(`${what}: zoomed in on a corner, only the links in sight are drawn`, zoomed.links < 2 * N && zoomed.devices < 100, JSON.stringify({ devices: zoomed.devices, links: zoomed.links }));
    await a.st(() => window.__cvStore.getState().setSettings({ printScale: "actual" }));
    await settle(a.page);
    // The print is taken as the browser takes it: the page as it stands
    // when print is called, which holds the page until it returns.
    await a.st(() => {
      window.print = () => {
        const paths = [...document.querySelectorAll(".react-flow__edge-path")].map((e) => e.getAttribute("d") ?? "");
        window.__printed = { devices: document.querySelectorAll(".react-flow__node").length, links: paths.length, hops: paths.reduce((n, d) => n + (d.match(/A/g) ?? []).length, 0) };
      };
    });
    const menu = a.page.locator("details.cv-dropdown", { has: a.page.locator("summary", { hasText: "Export" }) });
    if (!(await menu.evaluate((d) => d.open))) await menu.locator("summary").click();
    await settle(a.page);
    await a.page.locator(".cv-dropdown-menu button", { hasText: "Print / save as PDF" }).click();
    await a.page.waitForFunction(() => window.__printed);
    const paper = await a.st(() => window.__printed);
    await settle(a.page);
    check(`${what}: on paper at 1:1, every device and link`, paper.devices === p.document.nodes.length && paper.links === 2 * N, JSON.stringify(paper));
    check(`${what}: on paper at 1:1, every hop`, paper.hops === N * N, JSON.stringify({ hops: paper.hops, of: N * N }));
    await a.page.close();
  }
}

await browser.close();
console.log(failures === 0 ? "\nall checks passed" : `\n${failures} check(s) failed`);
process.exit(failures === 0 ? 0 : 1);
