// The page as paper: rulers along the top and left at the zoom,
// page presets that fix the sheet's size, the print margin, the 1:1
// print scale that sets the viewport for the print job, and the files of a
// page given a size, which come out at that size.
import { chromium, settle as idle } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const device = (id, label, x, y) => ({
  id, type: "device", position: { x, y }, width: 76, height: 76,
  data: { label, deviceType: "router", tags: [], addresses: [], locked: false, maintenance: false, showDetails: true },
});

const project = {
  meta: { id: "pagesetup", name: "Page setup", customer: "", site: "", ticket: "", engineer: "",
    description: "", createdAt: NOW, updatedAt: NOW, archived: false },
  documentVersion: 1,
  document: { nodes: [device("a", "R-A", 300, 300)], edges: [], probes: [], canvas: {} },
};

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1400, height: 900 } });
await page.addInitScript(({ p }) => {
  localStorage.setItem("corelens.projects.v1", JSON.stringify({ [p.meta.id]: p }));
  localStorage.removeItem("corelens.view.printScale");
  // Every section of the Export menu open, and what it saves kept.
  window.__cvExportGroupsOpen = true;
  window.__calls = [];
  let next = 1;
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__TAURI_INTERNALS__ = {
    transformCallback() { return next++; },
    invoke(cmd, args = {}) {
      window.__calls.push({ cmd, args });
      if (cmd === "plugin:event|listen") return Promise.resolve(next++);
      if (cmd === "pick_export_target") return Promise.resolve({ token: `t-${args.filename}`, path: `/nowhere/${args.filename}` });
      // The folder the files of several pages go into, asked for once.
      if (cmd === "pick_export_folder") return Promise.resolve({ token: "f-pages", path: "/nowhere" });
      if (cmd === "save_export") return Promise.resolve();
      const meta = { id: p.meta.id, name: p.meta.name, customer: "", site: "", ticket: "", engineer: "",
        description: "", created_at: p.meta.createdAt, updated_at: p.meta.updatedAt, archived: false };
      if (cmd === "list_projects") return Promise.resolve([meta]);
      if (cmd === "load_project") return Promise.resolve({ meta, document_version: p.documentVersion, document: p.document });
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1", welcomeSeen: "1" });
      return Promise.resolve([]);
    },
  };
}, { p: project });
page.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));
await page.goto(URL, { waitUntil: "networkidle" });
await idle(page);
await page.locator(".cv-project-open").first().click();
await idle(page);

const st = (fn, arg) => page.evaluate(fn, arg);
const canvas = () => st(() => window.__cvStore.getState().doc.pages[0].canvas);
const viewport = () => page.evaluate(() => {
  const m = new DOMMatrixReadOnly(getComputedStyle(document.querySelector(".react-flow__viewport")).transform);
  return { x: Math.round(m.e), y: Math.round(m.f), zoom: +m.a.toFixed(3) };
});
const openPage = () => page.locator(".cv-page-menu").evaluate((d) => { d.open = true; });
const settle = () => idle(page);

// ------------------------------------------------------------- rulers

{
  check("no rulers until asked", (await page.locator(".cv-rulers").count()) === 0);
  await openPage();
  await page.locator(".cv-page-menu .cv-check", { hasText: "Rulers" }).locator("input").check();
  await settle();
  check("rulers appear along the top and left", (await page.locator(".cv-ruler.is-top").count()) === 1 && (await page.locator(".cv-ruler.is-left").count()) === 1 && (await canvas()).rulers === true);
  // At 100 % a labelled tick every 10 mm.
  await page.locator('[data-region="zoom-level"]').click();
  await page.locator(".cv-zoom-menu button", { hasText: /^100 %/ }).click();
  await settle();
  const labels = await page.locator(".cv-ruler.is-top text").evaluateAll((els) => els.map((e) => e.textContent));
  check("labelled every 10 mm at 100 %, counted from the page's corner", labels.includes("0") && labels.includes("10") && labels.includes("50") && !labels.includes("5"), JSON.stringify(labels.slice(0, 8)));
  check("and the rulers say their step", (await page.locator(".cv-rulers").getAttribute("data-major")) === String(Math.round((10 * 144 / 25.4) * 100) / 100), await page.locator(".cv-rulers").getAttribute("data-major"));
  await openPage();
  await page.locator(".cv-page-menu .cv-seg button", { hasText: /^inches$/ }).click();
  await settle();
  const inchLabels = await page.locator(".cv-ruler.is-top text").evaluateAll((els) => els.map((e) => e.textContent));
  check("inches label in inches, every half inch at 100 %", inchLabels.includes("0″") && inchLabels.includes("0.5″") && inchLabels.includes("1″"), JSON.stringify(inchLabels.slice(0, 6)));
  await page.locator('[data-region="zoom-level"]').click();
  await page.locator(".cv-zoom-menu button", { hasText: /^25 %/ }).click();
  await settle();
  const far = await page.locator(".cv-ruler.is-top text").evaluateAll((els) => els.map((e) => e.textContent));
  check("zoomed out the step opens up: every 2 inches at a quarter", far.includes("0″") && far.includes("2″") && !far.includes("1″"), JSON.stringify(far.slice(0, 6)));
  await page.locator('[data-region="zoom-level"]').click();
  await page.locator(".cv-zoom-menu button", { hasText: /^100 %/ }).click();
  await settle();
}

// ------------------------------------------------------------- page sizes and margins

{
  await openPage();
  await page.locator(".cv-page-menu button", { hasText: /^A4$/ }).click();
  await settle();
  let c = await canvas();
  check("A4 fixes the sheet to 1684 by 1191 units, landscape, and stops it growing", c.pageSize?.id === "a4" && c.pageSize?.orientation === "landscape" && c.sheetRect.w === 1684 && c.sheetRect.h === 1191 && c.growPage === false, JSON.stringify({ pageSize: c.pageSize, sheet: c.sheetRect, grow: c.growPage }));
  const said = () => st(() => window.__cvStore.getState().statusMessage);
  check("and the line says so, everything standing on it", /^The page is A4 landscape; it no longer grows/.test(await said()), await said());
  check("the toolbar says so", /Page: A4 landscape/.test(await page.locator('[data-region="page-menu"]').innerText()), await page.locator('[data-region="page-menu"]').innerText());
  await openPage();
  await page.locator(".cv-page-menu .cv-seg button", { hasText: /^portrait$/ }).click();
  await settle();
  c = await canvas();
  check("portrait turns it round", c.sheetRect.w === 1191 && c.sheetRect.h === 1684 && c.pageSize.orientation === "portrait");
  const drawn = await page.locator(".cv-page").evaluate((e) => ({ w: parseFloat(e.style.width), h: parseFloat(e.style.height) }));
  check("and the sheet is drawn that size", drawn.w === 1191 && drawn.h === 1684, JSON.stringify(drawn));
  await openPage();
  await page.locator(".cv-page-menu .cv-check", { hasText: "Show the print margin" }).locator("input").check();
  await settle();
  const m = await page.locator('[data-region="page-margins"]').evaluate((e) => ({ left: parseFloat(e.style.left), width: parseFloat(e.style.width) }));
  check("the print margin is drawn 10 mm in", Math.abs(m.left - 56.69) < 0.1 && Math.abs(m.width - (1191 - 2 * 56.69)) < 0.2, JSON.stringify(m));
  await openPage();
  await page.locator(".cv-page-menu button", { hasText: /^fits the diagram$/ }).click();
  await settle();
  c = await canvas();
  await st(() => { const s = window.__cvStore.getState(); s.addNode({ ...s.doc.pages[0].nodes[0], id: "far-off", selected: false, position: { x: 2400, y: 300 } }); });
  await settle();
  await openPage();
  await page.locator(".cv-page-menu button", { hasText: /^A4$/ }).click();
  await settle();
  check("a drawing larger than the sheet is said to be", /the drawing is larger than that: 1 object is off the sheet/.test(await said()), await said());
  await st(() => window.__cvStore.getState().undo());
  await openPage();
  await page.locator(".cv-page-menu button", { hasText: /^fits the diagram$/ }).click();
  await st(() => { const s = window.__cvStore.getState(); s.onNodesChange([{ type: "remove", id: "far-off" }]); });
  await settle();
  await openPage();
  await page.locator(".cv-page-menu button", { hasText: /^fits the diagram$/ }).click();
  await settle();
  c = await canvas();
  check("fits the diagram lets it grow again, at the default sheet", c.pageSize === undefined && c.growPage === true && c.sheetRect.w === 1584, JSON.stringify({ pageSize: c.pageSize, grow: c.growPage, sheet: c.sheetRect }));
}

// ------------------------------------------------------------- the 1:1 print scale

{
  await st(() => window.__cvStore.getState().setSettings({ printScale: "actual" }));
  const before = await viewport();
  await st(() => window.__cvStore.getState().setPrinting(true));
  await settle();
  const printing = await viewport();
  check("printing at 1:1 puts the sheet's corner at the paper's at 96/144", printing.zoom === 0.667 && printing.x === 0 && printing.y === 0, JSON.stringify(printing));
  await st(() => window.__cvStore.getState().setPrinting(false));
  await settle();
  const after = await viewport();
  check("and puts the view back afterwards", after.zoom === before.zoom && after.x === before.x && after.y === before.y, JSON.stringify({ before, after }));
  check("the choice is remembered for this machine", (await st(() => localStorage.getItem("corelens.view.printScale"))) === "actual");
  await st(() => window.__cvStore.getState().setSettings({ printScale: "fit" }));
  await st(() => window.__cvStore.getState().setPrinting(true));
  await settle();
  check("scaled to fit, printing leaves the view alone", (await viewport()).zoom === before.zoom);
  await st(() => window.__cvStore.getState().setPrinting(false));
}

// ------------------------------------------------------------- a page's files follow its size
// A page given a size above the canvas is exported at that size, as it is
// printed on it. The Export menu asks for a paper only for a page with none.
{
  const exportMenu = page.locator("details.cv-dropdown", { has: page.locator("summary", { hasText: /^Export$/ }) }).first();
  const openExport = async () => {
    await exportMenu.evaluate((d) => { d.open = true; });
    await settle();
  };
  const closeExport = async () => {
    await exportMenu.evaluate((d) => { d.open = false; });
    await settle();
  };
  const paper = page.locator('[data-field="export-paper"]');
  const wayRound = page.locator('[data-field="export-way-round"]');
  const note = () => page.locator('[data-hint="export-page"]').innerText();
  /** The SVG files the next "Diagram as SVG" saves, in the order written.
   *  Waits for as many as are expected: a file is written a few steps
   *  after the click, not with it. */
  const saveSvg = async (expected = 1) => {
    const from = await st(() => window.__calls.length);
    await page.locator(".cv-dropdown-menu button", { hasText: "Diagram as SVG" }).click();
    await page.waitForFunction(({ n, want }) => window.__calls.slice(n).filter((c) => c.cmd === "save_export").length >= want, { n: from, want: expected }, { timeout: 10000 }).catch(() => {});
    await settle();
    const calls = await st((n) => window.__calls.slice(n).filter((c) => c.cmd === "pick_export_target" || c.cmd === "save_export").map((c) => ({ cmd: c.cmd, ...c.args })), from);
    const files = [];
    for (const [i, c] of calls.entries()) {
      if (c.cmd !== "pick_export_target") continue;
      const written = calls.slice(i + 1).find((x) => x.cmd === "save_export" && x.token === `t-${c.filename}`);
      const svg = written ? Buffer.from(written.contentsB64, "base64").toString("utf8") : "";
      const open = svg.slice(svg.indexOf("<svg"), svg.indexOf(">", svg.indexOf("<svg")));
      files.push({ name: c.filename, w: Number(/ width="([\d.]+)"/.exec(open)?.[1]), h: Number(/ height="([\d.]+)"/.exec(open)?.[1]) });
    }
    return files;
  };

  // A page with no size: the menu asks, and "fit" is the diagram's own size.
  await openExport();
  check("for a page with no size, the Export menu asks for a paper, and starts at the diagram's own size",
    (await paper.count()) === 1 && (await paper.inputValue()) === "fit" && (await wayRound.count()) === 0 && /sized to the diagram/.test(await note()), await note());
  check("it offers the sizes a page can be given, and no others",
    JSON.stringify(await paper.locator("option").evaluateAll((os) => os.map((o) => [o.value, o.textContent]))) === JSON.stringify([["fit", "Fit the diagram"], ["a4", "A4"], ["a3", "A3"], ["letter", "Letter"], ["tabloid", "Tabloid"]]),
    JSON.stringify(await paper.locator("option").allInnerTexts()));
  let files = await saveSvg();
  check("its file is sized to the diagram, not to a paper", files.length === 1 && !(files[0].w === 1587 && files[0].h === 1123) && !(files[0].w === 1123 && files[0].h === 794), JSON.stringify(files));

  // Given A3 above the canvas, with the Export menu left alone.
  await openPage();
  await page.locator(".cv-page-menu button", { hasText: /^A3$/ }).click();
  await settle();
  await openExport();
  check("a page given a size is not asked about in the Export menu", (await paper.count()) === 0 && (await wayRound.count()) === 0);
  check("the menu says the size the page has and where it is set", /^This page is A3 landscape, set under Page above the canvas/.test(await note()), await note());
  check("the print scale is still offered", (await page.locator('select[aria-label="Print scale"]').count()) === 1);
  files = await saveSvg();
  // A3 landscape at 96 dpi.
  check("its file comes out at the page's size, with the Export menu left alone", files.length === 1 && files[0].w === 1587 && files[0].h === 1123, JSON.stringify(files));
  await openPage();
  await page.locator(".cv-page-menu .cv-seg button", { hasText: /^portrait$/ }).click();
  await settle();
  await openExport();
  files = await saveSvg();
  check("and the way round the page was turned", files.length === 1 && files[0].w === 1123 && files[0].h === 1587, JSON.stringify(files));

  // Every page at once: each at its own size, and the paper asked for is
  // for the page that has none.
  const first = await st(() => window.__cvStore.getState().doc.pages[0].id);
  await st((id) => { const s = window.__cvStore.getState(); s.addPage("Second"); s.setActivePage(id); }, first);
  await settle();
  await openExport();
  check("with only the sized page in the export, still nothing is asked", (await paper.count()) === 0);
  await page.locator('select[aria-label="Pages to export"]').selectOption("all");
  await settle();
  check("with every page in it, the paper is asked for the pages with no size of their own",
    (await paper.count()) === 1 && /Page, for pages with no size of their own/.test(await paper.locator("xpath=..").innerText()), await paper.locator("xpath=..").innerText().catch(() => ""));
  await paper.selectOption("a4");
  await settle();
  check("a paper chosen there can be turned", (await wayRound.count()) === 1 && (await wayRound.inputValue()) === "landscape");
  check("the note is still about the open page's own size", /^This page is A3 portrait/.test(await note()), await note());
  const foldersAsked = await st(() => window.__calls.filter((c) => c.cmd === "pick_export_folder").length);
  const targetsFrom = await st(() => window.__calls.length);
  files = await saveSvg(2);
  check("each page's file is at its own size: the sized page's, and the chosen paper for the other",
    files.length === 2 && files[0].w === 1123 && files[0].h === 1587 && files[1].w === 1123 && files[1].h === 794, JSON.stringify(files));
  const pageTargets = await st((n) => window.__calls.slice(n).filter((c) => c.cmd === "pick_export_target").map((c) => c.args.folder), targetsFrom);
  check("the two files go into one folder, asked for once, with no dialog of their own",
    (await st(() => window.__calls.filter((c) => c.cmd === "pick_export_folder").length)) === foldersAsked + 1 && pageTargets.length === 2 && pageTargets.every((f) => f === "/nowhere"),
    JSON.stringify(pageTargets));
  check("and one line says how many and where", (await st(() => window.__cvStore.getState().statusMessage)) === "Saved 2 files in /nowhere", String(await st(() => window.__cvStore.getState().statusMessage)));

  // Left as it was found.
  await openExport();
  await paper.selectOption("fit");
  await page.locator('select[aria-label="Pages to export"]').selectOption("page");
  await closeExport();
  await openPage();
  await page.locator(".cv-page-menu button", { hasText: /^fits the diagram$/ }).click();
  await settle();
  await openExport();
  check("back to fitting the diagram, the page is asked about again", (await paper.count()) === 1 && (await paper.inputValue()) === "fit" && /sized to the diagram/.test(await note()), await note());
  await closeExport();
}

await browser.close();
if (failures) {
  console.log(`\n${failures} check(s) failed`);
  process.exit(1);
}
console.log("\nall page setup checks passed");
