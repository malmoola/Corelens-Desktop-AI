// Drives the icon library through the real path.
//
// The library only exists in the desktop build, so the Tauri bridge is stubbed
// and a small set of shapes handed back the way the backend hands one back.
// Everything above the stub is the real application.
//
//     npm run dev            # in another terminal
//     node e2e/library.mjs
import { chromium } from "playwright";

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
  document: { nodes: [], edges: [], probes: [], canvas: {} },
};

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1500, height: 1000 } });
await page.addInitScript(({ p, lib }) => {
  localStorage.setItem("corelens.projects.v1", JSON.stringify({ [p.meta.id]: p }));
  const listeners = {}, callbacks = {};
  let next = 1;
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__TAURI_INTERNALS__ = {
    transformCallback(cb) { const id = next++; callbacks[id] = cb; return id; },
    invoke(cmd, args) {
      if (cmd === "plugin:event|listen") { listeners[args.event] = args.handler; return Promise.resolve(next++); }
      const meta = { id: p.meta.id, name: p.meta.name, customer: "", site: "", ticket: "",
        engineer: "", description: "", created_at: p.meta.createdAt, updated_at: p.meta.updatedAt,
        archived: false };
      if (cmd === "list_projects") return Promise.resolve([meta]);
      if (cmd === "load_project")
        return Promise.resolve({ meta, document_version: p.documentVersion, document: p.document });
      // A folder of stencils takes a while: the answer comes after a pause,
      // with what the scan has to say about the folder.
      if (cmd === "list_icon_library")
        return new Promise((resolve) => setTimeout(() => resolve({
          dir: "/shapes", icons: lib, skipped: ["Pack.zip › broken.vss: vss2xhtml: bad header"],
          notes: [
            { kind: "zipsOpened", zips: 2, files: 140 },
            { kind: "visioConverted", files: 140, icons: 3120 },
            { kind: "notShapes", files: 35, extensions: [".ai", ".cdr", ".pdf", ".pptx", ".xls"] },
          ],
          problems: [{ file: "Pack.zip › broken.vss", why: "conversionFailed", detail: "vss2xhtml: bad header" }],
        }), 1500));
      if (cmd === "job_cancel") { window.__cancelled = args.id; return Promise.resolve(true); }
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1", welcomeSeen: "1" });
      return Promise.resolve([]);
    },
  };
}, { p: project, lib: icons });

await page.goto(URL, { waitUntil: "networkidle" });
await page.locator(".cv-project-open").first().click();
await page.waitForTimeout(800);

check("the library is offered when the desktop backend is there",
  (await page.locator("button", { hasText: "Load folder" }).count()) === 1);

// Your own icons are one folded row at the palette's foot until a folder is loaded.
await page.locator('[data-region="icon-library"] > summary').click();
await page.waitForTimeout(200);
await page.getByPlaceholder("/path/to/icons").fill("/shapes");
await page.locator("button", { hasText: "Load folder" }).first().click();
await page.waitForTimeout(200);

// While the folder is read, the section says where the scan is and offers Stop.
await page.evaluate(() => window.__cvStore.getState().setJobs([
  { id: 7, kind: "icon-scan", state: "running", phase: "Converting Catalyst 9300.vss", done: 3, total: 140, startedMs: Date.now() },
]));
await page.waitForTimeout(150);
const progress = page.locator('[data-region="icon-library-progress"]');
const progressText = (await progress.count()) ? await progress.innerText() : "";
check("the panel shows the scan's progress while it converts",
  /Converting Catalyst 9300\.vss · 3 of 140/.test(progressText), progressText);
await progress.locator("button", { hasText: "Stop" }).click();
await page.waitForTimeout(200);
check("Stop asks the scan to stop", (await page.evaluate(() => window.__cancelled)) === 7);
await page.evaluate(() => window.__cvStore.getState().setJobs([]));
await page.waitForTimeout(1600);

const note = await page.locator(".cv-palette-note").first().innerText();
check("it says how many it loaded and from where", /5 icons from/.test(note), note.replace(/\n/g, " "));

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

// Searching has to reach inside a collapsed group, or the search is useless
// on exactly the libraries it exists for.
await page.locator(".cv-palette input").first().fill("cisco");
await page.waitForTimeout(400);
const shown = await page.locator(".cv-palette-item").allTextContents();
check("searching finds a shape in a group that was closed",
  shown.some((t) => /Cisco/.test(t)), JSON.stringify(shown));

await page.locator(".cv-palette input").first().fill("");
await page.waitForTimeout(300);

// And a library shape has to reach the canvas.
const before = await page.locator(".react-flow__node").count();
// The library's own Router, not the built-in one, which now comes first in the palette.
await page.locator('[data-region="icon-library"] .cv-palette-item', { hasText: "Router" }).first()
  .dragTo(page.locator(".react-flow__pane"), { targetPosition: { x: 400, y: 300 } });
await page.waitForTimeout(600);
check("a library shape can be dropped on the canvas",
  (await page.locator(".react-flow__node").count()) === before + 1,
  `${before} -> ${await page.locator(".react-flow__node").count()}`);
check("it arrives carrying its artwork",
  (await page.locator(".react-flow__node img").count()) >= 1);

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
  await page.waitForTimeout(400);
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

if (process.argv[2]) await page.screenshot({ path: `${process.argv[2]}/library.png` });
await browser.close();
console.log(failures === 0 ? "\nall icon library checks passed" : `\n${failures} failed`);
process.exit(failures === 0 ? 0 : 1);
