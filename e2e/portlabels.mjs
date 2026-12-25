// Port labels where links are close together: two firewalls wired to two
// cores and to each other, switches with short links straight down. A label
// shown stands on its own link's side of the page and on nobody else's line,
// the labels of a link's two ends show together or not at all, a link that
// has no room for them shows them when it is pointed at, and selecting a
// link moves no other's. Stubbed backend. Invented names only.
//
//     npm run dev            # in another terminal
//     node e2e/portlabels.mjs
import { chromium, settle } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const dev = (id, x, y, deviceType = "access-switch") => ({
  id, type: "device", position: { x, y }, width: 76, height: 76,
  data: { label: id, deviceType, tags: [], addresses: [], locked: false, maintenance: false, showDetails: true },
});
const link = (id, source, target, s, t) => ({
  id, source, target, sourceHandle: "b", targetHandle: "t", type: "live",
  data: {
    sourcePortLabel: s, targetPortLabel: t, label: "", pathType: "bezier", direction: "none",
    width: 2, color: "#7c8fa3", enabled: true, maintenance: false, lineStyle: "solid",
    healthRule: { type: "manual", manualStatus: "unknown" },
  },
});
const project = {
  meta: { id: "pl", name: "Port labels", customer: "", site: "", ticket: "", engineer: "", description: "", createdAt: NOW, updatedAt: NOW, archived: false },
  documentVersion: 1,
  document: {
    nodes: [
      dev("FW-1", 400, 0, "firewall"), dev("FW-2", 570, 0, "firewall"),
      dev("CORE-1", 400, 235, "core-switch"), dev("CORE-2", 570, 235, "core-switch"),
      dev("ACC-1", 250, 470), dev("ACC-2", 400, 470), dev("ACC-3", 570, 470), dev("ACC-4", 720, 470),
      ...[1, 2, 3, 4, 5, 6].map((i) => dev(`AP-${i}`, 130 + i * 110, 600, "access-point")),
    ],
    edges: [
      link("a", "FW-1", "CORE-1", "port3", "Te1/0/1"), link("b", "FW-1", "CORE-2", "port4", "Te1/0/1"),
      link("c", "FW-2", "CORE-1", "port3", "Te1/0/2"), link("d", "FW-2", "CORE-2", "port4", "Te1/0/2"),
      link("h1", "FW-1", "FW-2", "ha1", "ha1"), link("h2", "FW-1", "FW-2", "ha2", "ha2"),
      link("x1", "CORE-1", "CORE-2", "Te1/0/47", "Te1/0/47"), link("x2", "CORE-1", "CORE-2", "Te1/0/48", "Te1/0/48"),
      link("u1", "CORE-1", "ACC-1", "Te1/0/5", "Te1/1/1"), link("u2", "CORE-2", "ACC-1", "Te1/0/5", "Te1/1/2"),
      link("u3", "CORE-1", "ACC-2", "Te1/0/6", "Te1/1/1"), link("u4", "CORE-2", "ACC-3", "Te1/0/6", "Te1/1/1"),
      link("u5", "CORE-1", "ACC-4", "Te1/0/7", "Te1/1/1"), link("u6", "CORE-2", "ACC-4", "Te1/0/7", "Te1/1/2"),
      link("p1", "ACC-1", "AP-1", "Gi1/0/1", "eth0"), link("p2", "ACC-1", "AP-2", "Gi1/0/2", "eth0"),
      link("p3", "ACC-2", "AP-3", "Gi1/0/1", "eth0"), link("p4", "ACC-3", "AP-4", "Gi1/0/1", "eth0"),
      link("p5", "ACC-4", "AP-5", "Gi1/0/1", "eth0"), link("p6", "ACC-4", "AP-6", "Gi1/0/2", "eth0"),
    ],
    probes: [], canvas: {},
  },
};

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1500, height: 950 } });
await page.addInitScript(({ p }) => {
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
}, { p: project });
page.on("pageerror", (e) => { failures++; console.log("PAGE EXCEPTION:", String(e).slice(0, 300)); });
await page.goto(URL, { waitUntil: "networkidle" });
await settle(page);
await page.waitForFunction(() => Boolean(window.__cvStore), { timeout: 20000 });
await page.evaluate(() => window.__cvStore.getState().openProject("pl"));
await page.waitForSelector(".react-flow__node");
await settle(page);
await page.keyboard.press("f");
await settle(page);
await page.waitForTimeout(400);

/** Every port label: whether it shows, where it is on the page, and how far
 *  its letters are from its own line and from the nearest other. */
const labels = () => page.evaluate(() => {
  const lines = [...document.querySelectorAll(".react-flow__edge")].map((e) => {
    const p = e.querySelector(".react-flow__edge-path");
    const len = p.getTotalLength();
    const pts = [];
    for (let l = 0; l <= len; l += 1.5) { const q = p.getPointAtLength(l); pts.push([q.x, q.y]); }
    return { id: e.getAttribute("data-id"), pts };
  });
  return [...document.querySelectorAll(".cv-edge-port")].map((el) => {
    const m = /translate\(([-\d.]+)px, ([-\d.]+)px\)\s*$/.exec(el.style.transform);
    const [x, y] = [Number(m[1]), Number(m[2])];
    const size = parseFloat(getComputedStyle(el).fontSize);
    const hw = (el.textContent.length * size * 0.6) / 2;
    const hh = size / 2;
    const gap = (pts) => pts.reduce((g, [a, b]) => Math.min(g, Math.hypot(Math.max(0, Math.abs(a - x) - hw), Math.max(0, Math.abs(b - y) - hh))), Infinity);
    const edge = el.getAttribute("data-edge");
    const others = lines.filter((l) => l.id !== edge).map((l) => ({ id: l.id, gap: gap(l.pts) })).sort((a, b) => a.gap - b.gap);
    return { edge, end: el.getAttribute("data-end"), text: el.textContent, x, y, shown: getComputedStyle(el).visibility === "visible", own: gap(lines.find((l) => l.id === edge).pts), other: others[0] };
  });
});
const zoomTo = async (keys, times) => { for (let i = 0; i < times; i += 1) { await page.keyboard.press(keys); await settle(page); } await page.waitForTimeout(300); };

const reads = (all) => all.filter((l) => l.shown && (l.other.gap < 1 || l.other.gap < l.own - 1.5));
const pairs = (all) => {
  const by = new Map();
  for (const l of all) by.set(l.edge, [...(by.get(l.edge) ?? []), l.shown]);
  return [...by].filter(([, s]) => s.length === 2 && s[0] !== s[1]).map(([id]) => id);
};
const said = (l) => `${l.edge} ${l.text}: own ${l.own.toFixed(1)}, ${l.other.id} ${l.other.gap.toFixed(1)}`;

for (const [name, keys, times] of [["fitted", null, 0], ["zoomed out", "Control+-", 2], ["zoomed in past 120 %", "Control+=", 6]]) {
  if (keys) await zoomTo(keys, times);
  const all = await labels();
  const bad = reads(all);
  check(`${name}, every label shown reads with its own link`, all.length > 20 && bad.length === 0, bad.map(said).join("; "));
  check(`${name}, a link shows both its labels or neither`, pairs(all).length === 0, pairs(all).join(" "));
}
// At its own size, the page has the room it had when it was drawn.
await page.keyboard.press("Control+0");
await settle(page);
await page.waitForTimeout(400);
{
  const all = await labels();
  const shown = all.filter((l) => l.shown);
  const down = all.filter((l) => l.edge.startsWith("p"));
  const end = (id, e) => down.find((l) => l.edge === id && l.end === e);
  const turned = down.filter((l) => l.shown && l.end === "source" && l.y >= end(l.edge, "target").y);
  check("on a short link down, the port of the device above is the upper label", turned.length === 0, turned.map((l) => `${l.edge} ${l.text}`).join(" "));
  check("the short links down to the access points show their ports", down.filter((l) => l.shown).length >= 8, down.filter((l) => !l.shown).map((l) => `${l.edge} ${l.text}`).join(" "));
  check("and most links of the page do", shown.length >= all.length * 0.75, `${shown.length} of ${all.length}; hidden: ${[...new Set(all.filter((l) => !l.shown).map((l) => l.edge))].join(" ")}`);
  // What has no room is said where port labels are switched on, and shows
  // when its link is pointed at.
  const without = [...new Set(all.filter((l) => !l.shown).map((l) => l.edge))];
  await page.locator('[data-region="ports-menu"]').click();
  const saidHere = await page.locator('[data-region="ports-no-room"]').textContent().catch(() => "");
  check("the Ports menu says how many links have no room for theirs", without.length === 0 || saidHere.startsWith(`${without.length} `), `${without.length}: ${saidHere}`);
  await page.keyboard.press("Escape");
  await settle(page);
  // On paper no link can be pointed at: it is said with the key, whether or
  // not the page shows one, and only there.
  const onPaper = async (hidden) => {
    await page.evaluate((h) => { window.__cvStore.getState().setCanvas({ legendHidden: h }); window.__cvStore.getState().setPrinting(true); }, hidden);
    await settle(page);
    await page.waitForTimeout(300);
    const note = await page.locator('[data-region="ports-left-out"]').textContent({ timeout: 2000 }).catch(() => "");
    const count = await page.evaluate(async () => (await import("/src/components/edges/chipRegistry.ts")).crowdedLinks());
    await page.evaluate(() => { window.__cvStore.getState().setPrinting(false); window.__cvStore.getState().setCanvas({ legendHidden: false }); });
    await settle(page);
    return { note, count };
  };
  for (const hidden of [false, true]) {
    const got = await onPaper(hidden);
    check(`a printed page${hidden ? " with its legend hidden" : ""} says how many links are drawn without theirs`, got.count === 0 ? got.note === "" : got.note.startsWith(`${got.count} link`), JSON.stringify(got));
  }
  check("…and the screen does not", (await page.locator('[data-region="ports-left-out"]').count()) === 0);
  // Selecting a link moves no other's labels.
  const moved = [];
  const onAnother = [];
  for (const id of project.document.edges.map((e) => e.id)) {
    await page.evaluate((e) => window.__cvStore.getState().select(null, e), id);
    await settle(page);
    await page.waitForTimeout(120);
    const now = await labels();
    // Its own are shown for as long as that lasts, and on no other's line.
    for (const l of now) if (l.edge === id && (!l.shown || l.other.gap < 1)) onAnother.push(`${said(l)}${l.shown ? "" : ", not shown"}`);
    for (const l of now) {
      const was = all.find((o) => o.edge === l.edge && o.end === l.end);
      if (l.edge !== id && (Math.hypot(l.x - was.x, l.y - was.y) > 0.1 || l.shown !== was.shown)) moved.push(`${id} moved ${l.edge} ${l.text}`);
    }
  }
  await page.evaluate(() => window.__cvStore.getState().select(null, null));
  await settle(page);
  check("selecting a link moves no other link's labels", moved.length === 0, moved.slice(0, 6).join("; "));
  check("a selected link shows its two labels, on no other link's line", onAnother.length === 0, onAnother.join("; "));
  if (process.env.SHOT_DIR) await page.screenshot({ path: `${process.env.SHOT_DIR}/portlabels.png` });
}

await browser.close();
if (failures) { console.log(`\n${failures} failed`); process.exit(1); }
console.log("\nall ok");
