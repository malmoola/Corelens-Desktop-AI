// Drives the icon library through the real path.
//
// The library only exists in the desktop build, so the Tauri bridge is stubbed
// and a small set of shapes handed back the way the backend hands one back.
// Everything above the stub is the real application.
//
//     npm run dev            # in another terminal
//     node e2e/library.mjs
import { chromium, settle, until } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;

const svg = (body) =>
  `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor">${body}</svg>`;

// Two families and a loose one, which is the shape a real set arrives in.
const icons = [
  { id: "router", name: "Router", category: "Network", svg: svg('<rect x="3" y="9" width="18" height="8"/>') },
  { id: "switch", name: "Switch", category: "Network", svg: svg('<rect x="2" y="10" width="20" height="6"/>') },
  { id: "firewall", name: "Firewall", category: "Security", svg: svg('<path d="M12 3l8 4v6l-8 8-8-8V7z"/>') },
  { id: "shield-lock", name: "Shield Lock", category: "Security", svg: svg('<path d="M12 3l8 4v6"/>') },
  { id: "cisco", name: "Cisco", category: "Vendors", svg: svg('<circle cx="12" cy="12" r="8"/>') },
  // A PNG in the folder arrives wrapped as an SVG holding the picture, the
  // way the backend wraps one: here an invented 4 by 4 block of one colour.
  { id: "block-picture", name: "Block Picture", category: "Pictures",
    svg: '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 4 4" width="4" height="4"><image width="4" height="4" preserveAspectRatio="xMidYMid meet" href="data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAQAAAAECAYAAACp8Z5+AAAAEklEQVR4nGNwaDjwHxkzkC4AADqHJ/Gxa48KAAAAAElFTkSuQmCC"/></svg>' },
];

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const project = {
  meta: { id: "lib", name: "Library", customer: "", site: "", ticket: "", engineer: "",
    description: "", createdAt: NOW, updatedAt: NOW, archived: false },
  documentVersion: 1,
  document: {
    // Three access switches and a router a crawl might have drawn, for
    // using one icon for every device of a kind.
    nodes: ["acc-1", "acc-2", "acc-3"].map((id, i) => ({
      id, type: "device", position: { x: 100 + i * 160, y: 650 }, width: 76, height: 76,
      data: { label: id, deviceType: "access-switch", tags: [], addresses: [], locked: false, maintenance: false },
    })).concat([{ id: "rtr-1", type: "device", position: { x: 900, y: 650 }, width: 76, height: 76,
      data: { label: "rtr-1", deviceType: "router", tags: [], addresses: [], locked: false, maintenance: false } }]),
    edges: [], probes: [], canvas: {},
  },
};

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1500, height: 1000 } });
await page.addInitScript(({ p, lib }) => {
  localStorage.setItem("corelens.projects.v1", JSON.stringify({ [p.meta.id]: p }));
  const listeners = {}, callbacks = {};
  let next = 1;
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__settingsWritten = [];
  window.__TAURI_INTERNALS__ = {
    transformCallback(cb) { const id = next++; callbacks[id] = cb; return id; },
    invoke(cmd, args) {
      if (cmd === "set_setting") { window.__settingsWritten.push([args.key, args.value]); return Promise.resolve(null); }
      if (cmd === "plugin:event|listen") { listeners[args.event] = args.handler; return Promise.resolve(next++); }
      const meta = { id: p.meta.id, name: p.meta.name, customer: "", site: "", ticket: "",
        engineer: "", description: "", created_at: p.meta.createdAt, updated_at: p.meta.updatedAt,
        archived: false };
      if (cmd === "list_projects") return Promise.resolve([meta]);
      if (cmd === "load_project")
        return Promise.resolve({ meta, document_version: p.documentVersion, document: p.document });
      // A folder of stencils takes a while: the answer comes when the
      // harness says the scan is done, with what the scan has to say about
      // the folder.
      if (cmd === "list_icon_library")
        return new Promise((resolve) => { window.__finishScan = () => resolve({
          dir: "/shapes", icons: lib, skipped: ["Pack.zip › broken.vss: vss2xhtml: bad header"],
          notes: [
            { kind: "zipsOpened", zips: 2, files: 140 },
            { kind: "visioConverted", files: 140, icons: 3120 },
            { kind: "notShapes", files: 35, extensions: [".ai", ".cdr", ".pdf", ".pptx", ".xls"] },
          ],
          problems: [{ file: "Pack.zip › broken.vss", why: "conversionFailed", detail: "vss2xhtml: bad header" }],
        }); });
      if (cmd === "job_cancel") { window.__cancelled = args.id; return Promise.resolve(true); }
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1", welcomeSeen: "1" });
      return Promise.resolve([]);
    },
  };
}, { p: project, lib: icons });

await page.goto(URL, { waitUntil: "networkidle" });
await settle(page);
await page.locator(".cv-project-open").first().click();
await settle(page);

check("the library is offered when the desktop backend is there",
  (await page.locator("button", { hasText: "Load folder" }).count()) === 1);

// Your own icons are one folded row at the palette's foot until a folder is loaded.
await page.locator('[data-region="icon-library"] > summary').click();
await settle(page);
await page.getByPlaceholder("/path/to/icons").fill("/shapes");
await page.locator("button", { hasText: "Load folder" }).first().click();
await page.waitForFunction(() => typeof window.__finishScan === "function");

// While the folder is read, the section says where the scan is and offers Stop.
await page.evaluate(() => window.__cvStore.getState().setJobs([
  { id: 7, kind: "icon-scan", state: "running", phase: "Converting Catalyst 9300.vss", done: 3, total: 140, startedMs: Date.now() },
]));
// The scan's answer is still held back, so the page is not at rest: wait
// for the progress line instead.
await page.locator('[data-region="icon-library-progress"]').waitFor();
const progress = page.locator('[data-region="icon-library-progress"]');
const progressText = (await progress.count()) ? await progress.innerText() : "";
check("the panel shows the scan's progress while it converts",
  /Converting Catalyst 9300\.vss · 3 of 140/.test(progressText), progressText);
await progress.locator("button", { hasText: "Stop" }).click();
const cancelled = await until(() => page.evaluate(() => window.__cancelled), (id) => id !== undefined);
check("Stop asks the scan to stop", cancelled === 7, String(cancelled));
await page.evaluate(() => { window.__cvStore.getState().setJobs([]); window.__finishScan(); });
await settle(page);

const note = await page.locator(".cv-palette-note").first().innerText();
check("it says how many it loaded and from where", /6 icons from/.test(note), note.replace(/\n/g, " "));

// What the scan made of the folder: short lines, one thing each, and the
// file it could not use named with why, never a developer's script.
const report = page.locator('[data-region="icon-library-report"]');
const lines = await report.locator(".cv-palette-report > li").allTextContents();
check("the report is a list of short lines",
  lines.includes("140 Visio stencils converted into 3,120 icons")
    && lines.includes("2 zip files opened: 140 shape files inside")
    && lines.some((l) => l.startsWith("35 files skipped (Illustrator, CorelDRAW, PDF, PowerPoint, Excel): not shape formats")),
  JSON.stringify(lines));
check("no line tells a person to run a script", !(await report.innerText()).match(/scripts\/|\.mjs/));
await report.locator("summary", { hasText: "1 file could not be used" }).click();
check("a stencil that failed names itself and why",
  (await report.innerText()).includes("Pack.zip › broken.vss: could not be converted (vss2xhtml: bad header)"));

// Grouped, because a real set is hundreds across a dozen families and one
// alphabetical list of them is not something anyone finds anything in.
const groups = await page.locator(".cv-palette-sub").allTextContents();
check("the shapes are grouped by family",
  groups.some((g) => /Network/.test(g)) && groups.some((g) => /Security/.test(g)),
  JSON.stringify(groups));

const counted = groups.find((g) => /Network/.test(g)) ?? "";
check("each group says how many it holds", /2/.test(counted), counted);
// A closed group draws nothing, so the picture's group is opened first.
await page.locator('[data-region="icon-library"] details', { hasText: "Pictures" }).first().evaluate((d) => { d.open = true; });
await settle(page);
check("a PNG from the folder is listed as an icon",
  (await page.locator('[data-region="icon-library"] .cv-palette-item', { hasText: "Block Picture" }).count()) === 1);

// Searching has to reach inside a collapsed group, or the search is useless
// on exactly the libraries it exists for.
await page.locator(".cv-palette input").first().fill("cisco");
await settle(page);
const shown = await page.locator(".cv-palette-item").allTextContents();
check("searching finds a shape in a group that was closed",
  shown.some((t) => /Cisco/.test(t)), JSON.stringify(shown));

await page.locator(".cv-palette input").first().fill("");
await settle(page);

// And a library shape has to reach the canvas.
const before = await page.locator(".react-flow__node").count();
// The library's own Router, not the built-in one, which now comes first in the palette.
await page.locator('[data-region="icon-library"] .cv-palette-item', { hasText: "Router" }).first()
  .dragTo(page.locator(".react-flow__pane"), { targetPosition: { x: 400, y: 300 } });
await settle(page);
check("a library shape can be dropped on the canvas",
  (await page.locator(".react-flow__node").count()) === before + 1,
  `${before} -> ${await page.locator(".react-flow__node").count()}`);
check("it arrives carrying its artwork",
  (await page.locator(".react-flow__node img").count()) >= 1);

// ------------------------------------------------------------- an imported icon is a device like any other

// The icon just dropped is given four ports and set where the numbers below
// can be worked out, with a built-in router under it and a link between them
// labelled with the icon's first port.
const vp = async () => {
  const origin = await page.locator(".react-flow").first().boundingBox();
  const m = await page.evaluate(() => getComputedStyle(document.querySelector(".react-flow__viewport")).transform);
  const n = (m.match(/-?\d+(\.\d+)?/g) ?? ["1", "0", "0", "1", "0", "0"]).map(Number);
  return { k: n[0], tx: n[4], ty: n[5], ox: origin.x, oy: origin.y };
};
const pathEnds = async (edgeId) => {
  const d = await page.locator(`.react-flow__edge[data-id="${edgeId}"] path`).first().getAttribute("d");
  const nums = d.match(/-?\d+(\.\d+)?/g).map(Number);
  return { d, start: { x: nums[0], y: nums[1] }, end: { x: nums[nums.length - 2], y: nums[nums.length - 1] } };
};
const iconId = await page.evaluate(() => {
  const s = window.__cvStore.getState();
  s.setCanvas({ nodeStyle: "glyph" });
  const doc = window.__cvStore.getState().doc;
  const page0 = doc.pages.find((p) => p.id === doc.activePageId);
  const icon = page0.nodes.find((n) => n.type === "device" && n.data.imageDataUrl);
  const peer = { id: "peer", type: "device", position: { x: 600, y: 500 }, width: 76, height: 76,
    data: { label: "Peer", deviceType: "router", tags: [], addresses: [], locked: false, maintenance: false } };
  const link = { id: "art-link", source: "peer", target: icon.id, type: "live",
    data: { targetPortLabel: "Gi0/0/1", label: "", pathType: "straight", direction: "none", width: 2,
      enabled: true, maintenance: false, healthRule: { type: "manual", manualStatus: "healthy" } } };
  const nodes = page0.nodes.map((n) => n.id === icon.id
    ? { ...n, position: { x: 600, y: 200 }, width: 76, height: 76, data: { ...n.data, portCount: 4, portNaming: "Gi0/0/{n}" } }
    : n);
  const pages = doc.pages.map((p) => (p.id === doc.activePageId ? { ...p, nodes: [...nodes, peer], edges: [...p.edges, link] } : p));
  window.__cvStore.setState({ doc: { ...doc, pages } });
  window.__cvStore.getState().requestFit();
  return icon.id;
});
await settle(page);
{
  // The icon fills its 76 square at (600, 200): port 1 of 4 along the bottom
  // is at (609.5, 276), and the link meets the ring round the icon, 44 from
  // its centre (638, 238), on that port's bearing. A built-in glyph's ports
  // would sit on its own smaller tile; an icon left out of the ports would
  // be met straight below its centre.
  const end = (await pathEnds("art-link")).end;
  const dx = 609.5 - 638, dy = 276 - 238, len = Math.hypot(dx, dy);
  const want = { x: 638 + (dx / len) * 44, y: 238 + (dy / len) * 44 };
  check("a link labelled with an imported icon's port lands on that port",
    Math.hypot(end.x - want.x, end.y - want.y) < 2, JSON.stringify({ end, want }));

  // Its other end is moved by hand towards the icon's bottom edge: the
  // icon's ports show as ticks along its square, and the end snaps to one.
  await page.locator('.cv-edge-hit path[data-id="art-link"]').first().click({ force: true });
  await settle(page);
  const ends = page.locator(".cv-edge-endpoint");
  check("the link is selected, with a handle at each end", (await ends.count()) === 2, String(await ends.count()));
  const v = await vp();
  const toScreen = (fx, fy) => ({ x: v.ox + v.tx + fx * v.k, y: v.oy + v.ty + fy * v.k });
  const handle = await ends.nth(1).boundingBox();
  const port3 = toScreen(600 + 76 * 2.5 / 4, 276);
  await page.mouse.move(handle.x + handle.width / 2, handle.y + handle.height / 2);
  await page.mouse.down();
  await page.mouse.move(port3.x + 12, port3.y + 10, { steps: 8 });
  await settle(page);
  const ticks = await page.locator(`.cv-port-ticks[data-node="${iconId}"] circle`).evaluateAll((cs) => cs.map((c) => ({ x: Number(c.getAttribute("cx")), y: Number(c.getAttribute("cy")) })));
  check("during an end drag the imported icon shows its four ports as ticks",
    ticks.length === 4 && (await page.locator(".cv-port-ticks").getAttribute("data-side")) === "b", JSON.stringify(ticks));
  check("and they lie along the bottom of the square the icon fills",
    ticks.length === 4 && ticks.every((p) => Math.abs(p.y - 276) < 0.5) && Math.abs(ticks[0].x - 609.5) < 0.5 && Math.abs(ticks[3].x - 666.5) < 0.5, JSON.stringify(ticks));
  await page.mouse.move(port3.x + 1, port3.y + 2, { steps: 6 });
  await settle(page);
  check("snapped to one of its ports, the ring names it",
    (await page.locator(".cv-connection-snap-name").textContent().catch(() => "none")) === "Gi0/0/3",
    await page.locator(".cv-connection-snap-name").textContent().catch(() => "none"));
  await page.mouse.up();
  await settle(page);
  const data = await page.evaluate(() => window.__cvStore.getState().doc.pages[0].edges.find((e) => e.id === "art-link").data);
  check("dropped there, the end takes the port's name and its place on the square",
    data.targetPortLabel === "Gi0/0/3" && data.targetAnchor && Math.abs(data.targetAnchor.x - 0.625) < 0.01 && Math.abs(data.targetAnchor.y - 1) < 0.01,
    JSON.stringify({ label: data.targetPortLabel, anchor: data.targetAnchor }));
}

// ------------------------------------------------------------- a vendor set brought in: pictures, classes, one icon for a kind

{
  // A PNG icon reaches the canvas and its picture is drawn there.
  await page.locator('[data-region="icon-library"] details', { hasText: "Pictures" }).first().evaluate((d) => { d.open = true; });
  await page.locator('[data-region="icon-library"] .cv-palette-item', { hasText: "Block Picture" }).first()
    .dragTo(page.locator(".react-flow__pane"), { targetPosition: { x: 300, y: 120 } });
  await settle(page);
  const pic = await page.evaluate(() => {
    const n = window.__cvStore.getState().doc.pages[0].nodes.find((x) => x.data.iconRef === "block-picture");
    if (!n) return null;
    const img = document.querySelector(`.react-flow__node[data-id="${n.id}"] img`);
    return { type: n.data.deviceType, src: n.data.imageDataUrl?.slice(0, 26), loaded: img ? img.complete && img.naturalWidth > 0 : false };
  });
  check("a PNG icon dropped on the canvas is drawn there", pic && pic.loaded && pic.src === "data:image/svg+xml;base64,", JSON.stringify(pic));

  // The library's Switch is said to stand for an access switch.
  const sw = page.locator('[data-region="icon-library"] .cv-palette-item-wrap', { hasText: "Switch" }).first();
  await sw.locator(".cv-palette-item-set").click();
  await settle(page);
  const setup = page.locator(".cv-icon-setup");
  check("an imported icon opens its setup", (await setup.count()) === 1);
  const before = await setup.locator("button").innerText();
  check("with nothing chosen, it cannot yet be used for a kind of device", await setup.locator("button").isDisabled(), before);
  await setup.locator("select").selectOption("access-switch");
  await settle(page);
  const written = await page.evaluate(() => window.__settingsWritten.filter(([k]) => k === "iconClasses").pop());
  check("the class is kept in this computer's settings",
    written && JSON.parse(written[1])["switch"] === "access-switch", JSON.stringify(written));
  const label = await setup.locator("button").innerText();
  check("it offers to draw every access switch on the page with it, and says how many", /every Access switch on this page \(3\)/i.test(label), label);

  // Dropped from now on as an access switch.
  await page.locator('[data-region="icon-library"] .cv-palette-item', { hasText: "Switch" }).first()
    .dragTo(page.locator(".react-flow__pane"), { targetPosition: { x: 520, y: 120 } });
  await settle(page);
  const droppedType = await page.evaluate(() => {
    const n = window.__cvStore.getState().doc.pages[0].nodes.filter((x) => x.data.iconRef === "switch").pop();
    return n?.data.deviceType;
  });
  check("a classed icon drops as that class", droppedType === "access-switch", String(droppedType));

  // Every access switch on the page, now four with the one just dropped.
  const art = (ids) => page.evaluate((ids) => window.__cvStore.getState().doc.pages[0].nodes
    .filter((n) => ids.includes(n.id)).map((n) => n.data.iconRef ?? null), ids);
  await setup.locator("button").click();
  await settle(page);
  const after = await art(["acc-1", "acc-2", "acc-3", "rtr-1"]);
  check("use for every access switch draws all three of them with the icon, and not the router",
    JSON.stringify(after) === JSON.stringify(["switch", "switch", "switch", null]), JSON.stringify(after));
  const drawn = await page.locator('.react-flow__node[data-id="acc-2"] img').count();
  check("and the canvas draws them with it", drawn === 1, String(drawn));
  await page.locator('[data-region="undo"]').click();
  await settle(page);
  const undone = await art(["acc-1", "acc-2", "acc-3", "rtr-1"]);
  check("one Undo puts all three back", JSON.stringify(undone) === JSON.stringify([null, null, null, null]), JSON.stringify(undone));
  const keptDrop = await page.evaluate(() => window.__cvStore.getState().doc.pages[0].nodes.filter((x) => x.data.iconRef === "switch").length);
  check("and leaves the step before it alone", keptDrop === 1, String(keptDrop));
}

// A My Shapes folder of vendor stencils is thousands of masters. A closed
// group draws nothing and a search draws its first matches, so the palette
// stays a few hundred pictures however large the library.
{
  const started = await page.evaluate(() => {
    const body = (i) => `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><rect x="${i % 20}" y="2" width="3" height="20"/></svg>`;
    const many = Array.from({ length: 6000 }, (_, i) => ({ id: `m${i}`, name: `Master ${i}`, category: `Stencil ${String(i % 140).padStart(3, "0")}`, svg: body(i) }));
    const t0 = performance.now();
    window.__cvStore.setState({ iconLibrary: many });
    return t0;
  });
  await settle(page);
  const drawnClosed = await page.locator('[data-region="icon-library"] .cv-palette-item').count();
  const groups = await page.locator('[data-region="icon-library"] details > summary.cv-palette-sub').count();
  check("6,000 icons in 140 groups draw only the open group", groups === 140 && drawnClosed <= 60, `${groups} groups, ${drawnClosed} drawn`);
  const typed = await page.evaluate(async () => {
    const input = document.querySelector(".cv-palette input");
    const set = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value").set;
    const t0 = performance.now();
    set.call(input, "master 1");
    input.dispatchEvent(new Event("input", { bubbles: true }));
    await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
    return performance.now() - t0;
  });
  const drawnSearch = await page.locator('[data-region="icon-library"] .cv-palette-item').count();
  const capped = await page.locator('[data-region="icon-library"]', { hasText: "Showing the first 240 of" }).count();
  check("a search across them draws its first matches and says so", drawnSearch <= 240 && capped === 1, `${drawnSearch} drawn`);
  console.log(`     6,000 icons: loaded and drawn in ${Math.round(await page.evaluate((t0) => performance.now() - t0, started) - 400)} ms; a search keystroke took ${Math.round(typed)} ms`);
  await page.locator(".cv-palette input").first().fill("");
}

// The empty state says how a vendor's set comes in, before a folder is chosen.
await page.locator('[data-region="icon-library"] button', { hasText: "clear" }).click();
await settle(page);
if (!(await page.locator('[data-region="icon-library"]').evaluate((d) => d.open))) {
  await page.locator('[data-region="icon-library"] > summary').click();
  await settle(page);
}
const vendor = await page.locator('[data-region="vendor-icon-sets"]').innerText().catch(() => "");
check("with no folder loaded, the library says a vendor set such as Cisco's comes from your own folder as SVG, PNG or JPG, and where Visio stencils convert",
  /Cisco/.test(vendor) && /SVG, PNG or JPG/.test(vendor) && /Visio/.test(vendor) && /Windows, macOS and Linux/.test(vendor) && /not in the App Store edition/.test(vendor), vendor);


if (process.argv[2]) await page.screenshot({ path: `${process.argv[2]}/library.png` });
await browser.close();
console.log(failures === 0 ? "\nall icon library checks passed" : `\n${failures} failed`);
process.exit(failures === 0 ? 0 : 1);
