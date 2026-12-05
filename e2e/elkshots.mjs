// Before and after pictures of the layered (ELK) layout, and its timings,
// run by hand. Not one of the checked harnesses: it writes pictures and
// numbers for a person to look at.
//
// The same page is arranged by Arrange by layer and by Layered (ELK), each
// is pictured, and the links that cross are counted in each (each link as
// the straight line between its devices' middles, src/lib/linkCrossings.ts).
// Pages: the simulator's campus (crates/corelens-sim/networks/campus,
// built from its truth file: every cable, with its ports), and a larger
// invented campus of three buildings. Then ELK is timed on invented
// campuses of 50, 300 and 1,000 devices, from the click to the page moved.
//
//     npm run dev            # in another terminal
//     OUT=/some/folder node e2e/elkshots.mjs   # by default, corelens-elk-shots
//                                              # in the system temporary folder
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { chromium } from "playwright";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
// Outside the repository unless told otherwise, so the pictures are never
// swept into a commit.
const OUT = process.env.OUT ?? join(tmpdir(), "corelens-elk-shots");
mkdirSync(OUT, { recursive: true });
const NOW = 1756000000000;

const device = (id, label, deviceType, over = {}) => ({
  id, type: "device", position: { x: 0, y: 0 }, width: 76, height: 76,
  data: { label, deviceType, tags: [], addresses: [], locked: false, maintenance: false, showDetails: false, ...over },
});
const link = (id, source, target, sourcePort = "", targetPort = "") => ({
  id, source, target, type: "live",
  data: { sourcePortLabel: sourcePort, targetPortLabel: targetPort, label: "", pathType: "straight", direction: "none", width: 2,
    color: "#2fbf6b", enabled: true, maintenance: false, healthRule: { type: "manual", manualStatus: "unknown" } },
});
/** On a grid in the order given, the way nothing has arranged them yet. */
const scatter = (nodes) => nodes.forEach((n, i) => { n.position = { x: (i % 8) * 180, y: Math.floor(i / 8) * 160 }; });

/** The simulator's campus, from its truth file. */
function simCampus() {
  const truth = readFileSync(new globalThis.URL("../crates/corelens-sim/networks/campus/truth.yaml", import.meta.url), "utf8");
  const cables = [...truth.matchAll(/^\s*- \[([^,]+), ([^,]+), ([^,]+), ([^\]]+)\]/gm)].map((m) => m.slice(1).map((s) => s.trim()));
  const kind = (name) => (/^CORE/.test(name) ? "core-switch" : /^DIST/.test(name) ? "distribution-switch" : "access-switch");
  const names = [...new Set(cables.flatMap((c) => [c[0], c[2]]))].sort();
  const nodes = names.map((n) => device(n.toLowerCase(), n, kind(n)));
  scatter(nodes);
  const edges = cables.map((c, i) => link(`c${i}`, c[0].toLowerCase(), c[2].toLowerCase(), c[1], c[3]));
  return { nodes, edges };
}

/** An invented campus: a firewall pair, a core pair, a data centre, and
 *  buildings of a distribution pair over dual-homed access switches with
 *  access points. */
function bigCampus(buildings = 3, accessPerBuilding = 6, apsPerAccess = 2) {
  const nodes = [device("fw1", "FW-1", "firewall"), device("fw2", "FW-2", "firewall"), device("core1", "CORE-1", "core-switch"), device("core2", "CORE-2", "core-switch")];
  const edges = [link("f1", "fw1", "core1"), link("f2", "fw2", "core2"), link("f3", "fw1", "core2"), link("f4", "fw2", "core1"), link("cc", "core1", "core2")];
  let e = 0;
  const L = (a, b) => edges.push(link(`l${e++}`, a, b));
  nodes.push(device("dc1", "DC-SW-1", "access-switch"), device("dc2", "DC-SW-2", "access-switch"));
  L("core1", "dc1"); L("core2", "dc2"); L("core1", "dc2"); L("core2", "dc1");
  for (let s = 1; s <= 4; s += 1) { nodes.push(device(`srv${s}`, `SRV-${s}`, "server")); L("dc1", `srv${s}`); L("dc2", `srv${s}`); }
  for (let b = 1; b <= buildings; b += 1) {
    const d1 = `b${b}d1`, d2 = `b${b}d2`;
    nodes.push(device(d1, `B${b}-DIST-1`, "distribution-switch"), device(d2, `B${b}-DIST-2`, "distribution-switch"));
    L("core1", d1); L("core2", d1); L("core1", d2); L("core2", d2); L(d1, d2);
    for (let a = 1; a <= accessPerBuilding; a += 1) {
      const acc = `b${b}a${a}`;
      nodes.push(device(acc, `B${b}-ACC-${a}`, "access-switch"));
      L(d1, acc); L(d2, acc);
      for (let p = 1; p <= apsPerAccess; p += 1) { nodes.push(device(`${acc}p${p}`, `B${b}-AP-${a}${p}`, "access-point")); L(acc, `${acc}p${p}`); }
    }
  }
  scatter(nodes);
  return { nodes, edges };
}

/** About `n` devices of the invented campus, for timing. */
function sized(n) {
  const perBuilding = 2 + 8 * 4; // a distribution pair, 8 access, 3 APs each
  const buildings = Math.max(1, Math.round((n - 10) / perBuilding));
  return bigCampus(buildings, 8, 3);
}

const browser = await chromium.launch();

async function open(document) {
  const page = await browser.newPage({ viewport: { width: 2400, height: 1400 } });
  await page.addInitScript(({ document }) => {
    let next = 1;
    window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
    window.__TAURI_INTERNALS__ = {
      transformCallback() { return next++; },
      invoke(cmd) {
        if (cmd === "plugin:event|listen") return Promise.resolve(next++);
        const meta = { id: "shots", name: "Layouts", customer: "", site: "", ticket: "", engineer: "", description: "", created_at: 1756000000000, updated_at: 1756000000000, archived: false };
        if (cmd === "list_projects") return Promise.resolve([meta]);
        if (cmd === "load_project") return Promise.resolve({ meta, document_version: 1, document });
        if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1", minimap: "0" });
        return Promise.resolve([]);
      },
    };
  }, { document: { ...document, probes: [], canvas: {} } });
  page.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));
  await page.goto(URL, { waitUntil: "networkidle" });
  await page.locator(".cv-project-open").first().click();
  await page.waitForTimeout(1500);
  await page.evaluate(() => window.__cvStore.getState().setSettings({ minimap: false }));
  return page;
}

const crossings = (page) => page.evaluate(async () => {
  const { countCrossings } = await import("/src/lib/linkCrossings.ts");
  const pg = window.__cvStore.getState().doc.pages[0];
  return countCrossings(pg.nodes.map((n) => ({ id: n.id, x: n.position.x, y: n.position.y, width: n.width ?? 76, height: n.height ?? 76 })), pg.edges);
});
const picture = async (page, file) => {
  await page.locator('[data-region="fit-view"]').click();
  await page.waitForTimeout(800);
  await page.locator(".react-flow").screenshot({ path: file });
};

const lines = [];
const say = (s) => { console.log(s); lines.push(s); };

for (const [name, build, before, after] of [
  ["the simulator's campus (7 devices, 19 cables)", simCampus, "elk-before.png", "elk-after.png"],
  ["an invented three-building campus", () => bigCampus(), "elk-before-large.png", "elk-after-large.png"],
]) {
  const doc = build();
  const page = await open(doc);
  const start = await crossings(page);
  await page.evaluate(() => window.__cvStore.getState().flowLayout());
  await page.waitForTimeout(300);
  const byLayer = await crossings(page);
  await picture(page, join(OUT, before));
  await page.evaluate(() => window.__cvStore.getState().undo());
  const r = await page.evaluate(() => window.__cvStore.getState().elkLayout());
  await page.waitForTimeout(300);
  const byElk = await crossings(page);
  await picture(page, join(OUT, after));
  say(`${name}: ${doc.nodes.length} devices, ${doc.edges.length} links`);
  say(`  link crossings — unarranged: ${start}, Arrange by layer: ${byLayer}, Layered (ELK): ${byElk} (${r.outcome}, ${r.tiers} tiers)`);
  say(`  pictures: ${before} (Arrange by layer), ${after} (Layered (ELK))`);
  await page.close();
}

say("");
say("Time for Layered (ELK), from the start to the page moved, in the browser's worker:");
for (const n of [50, 300, 1000]) {
  const doc = sized(n);
  const page = await open(doc);
  const ms = await page.evaluate(async () => {
    const t0 = performance.now();
    const r = await window.__cvStore.getState().elkLayout();
    return { ms: Math.round(performance.now() - t0), outcome: r.outcome, moved: r.moved };
  });
  const flow = await page.evaluate(() => {
    window.__cvStore.getState().undo();
    const t0 = performance.now();
    window.__cvStore.getState().flowLayout();
    return Math.round(performance.now() - t0);
  });
  say(`  ${doc.nodes.length} devices, ${doc.edges.length} links: ELK ${ms.ms} ms (${ms.outcome}, ${ms.moved} moved); Arrange by layer ${flow} ms`);
  await page.close();
}

writeFileSync(join(OUT, "elk-numbers.txt"), lines.join("\n") + "\n");
await browser.close();
