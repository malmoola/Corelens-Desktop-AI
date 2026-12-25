// What a discovery adds is all selected, also what comes to stand behind a
// chip far out, so that an arrangement after it takes all of it.
// Stubbed backend. Invented names only.
//
//     npm run dev            # in another terminal
//     node e2e/addedselected.mjs
import { chromium, settle } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const device = (id, label, deviceType, x, y, over = {}) => ({
  id, type: "device", position: { x, y }, width: 76, height: 76,
  data: { label, deviceType, tags: [], addresses: [], locked: false, maintenance: false, showDetails: false, ...over },
});
const link = (source, target) => ({
  id: `${source}-${target}`, source, target, type: "live",
  data: { sourcePortLabel: "", targetPortLabel: "", label: "", pathType: "straight", direction: "none", width: 2,
    enabled: true, maintenance: false, media: "sfp", drawnCheck: "met", healthRule: { type: "manual", manualStatus: "unknown" } },
});

// A branch router over a core with six below it, folded away behind a chip
// far out; and what a second run finds: more under the core, which comes to
// stand behind the chip, and the provider's router with the way out.
const there = [
  device("edge", "EDGE-1", "router", 500, 552), device("core", "CORE-1", "core-switch", 500, 788),
  ...Array.from({ length: 6 }, (_, i) => device(`a${i + 1}`, `ACC-${i + 1}`, "access-switch", i * 200, 1024)),
];
const joined = [link("edge", "core"), ...there.slice(2).map((n) => link("core", n.id))];
const added = [device("way", "198.51.100.1", "internet", 0, 1400), device("pe", "PE-1", "router", 0, 1640), device("a7", "ACC-7", "access-switch", 300, 1400), device("ap1", "AP-1", "access-point", 200, 1640), device("ap2", "AP-2", "access-point", 400, 1640)];
const cables = [link("pe", "way"), link("pe", "edge"), link("core", "a7"), link("a7", "ap1"), link("a7", "ap2")];

const project = {
  meta: { id: "added", name: "Added", customer: "", site: "", ticket: "", engineer: "", description: "", createdAt: NOW, updatedAt: NOW, archived: false },
  documentVersion: 1,
  document: { nodes: there, edges: joined, probes: [], canvas: {} },
};

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1500, height: 950 } });
await page.addInitScript(({ p }) => {
  localStorage.setItem("corelens.projects.v1", JSON.stringify({ [p.meta.id]: p }));
  localStorage.removeItem("corelens.view.foldFans");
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
}, { p: project });
page.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));
await page.goto(URL, { waitUntil: "networkidle" });
await settle(page);
await page.locator(".cv-project-open").first().click();
await settle(page);

const st = (fn, arg) => page.evaluate(fn, arg);
const marked = () => st(() => window.__cvStore.getState().doc.pages[0].nodes.filter((n) => n.selected).length);

const zoomTo = async (pc) => {
  await page.locator('[data-region="zoom-level"]').click();
  await settle(page);
  await page.locator(".cv-zoom-menu .cv-dropdown-menu button", { hasText: new RegExp(`^${pc} %`) }).click();
  await settle(page);
};
const chips = () => page.locator('[data-region="cluster-chip"]').count();

await zoomTo(25);
check("far out what is under the core is a chip", (await chips()) > 0);
// What the review does when its button is pressed.
await st(({ added, cables }) => {
  const s = window.__cvStore.getState();
  const done = s.applyCrawlChanges([{ id: "found", kind: "added", subject: "device", title: "found", details: [], accept: true, addNodes: added, addEdges: cables }]);
  s.showAdded(done.added.map((n) => n.id));
}, { added, cables });
await page.waitForTimeout(500);
await settle(page);
check("all that was added is selected", (await marked()) === added.length, `${await marked()} of ${added.length}`);
// The view that shows all of it may be a far one for a moment, as where a
// panel stands over most of the diagram: nothing is let go of for that.
await zoomTo(25);
const away = await chips();
await zoomTo(100);
check("and still is once some of it was behind a chip", away > 0 && (await marked()) === added.length, `${await marked()} of ${added.length}, ${away} chips`);
await st(() => window.__cvStore.getState().selectNone());
await page.locator('[data-region="layout-menu"]').click();
await page.locator('[data-region="layout-layers"]').click();
await settle(page);
const rows = await st(() => ["way", "pe", "edge", "core", "a7", "ap1"].map((id) => window.__cvStore.getState().doc.pages[0].nodes.find((n) => n.id === id).position.y));
check("Arrange by layer stands the provider's router between the way out and the branch's", rows.every((y, i) => i === 0 || y > rows[i - 1]), rows.join(" "));

await browser.close();
console.log(failures === 0 ? "\nall checks of what was added passed" : `\n${failures} failed`);
process.exit(failures === 0 ? 0 : 1);
