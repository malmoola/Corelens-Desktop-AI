// Blueprint Classic: the canvas as a printed network drawing.
//
// A two-data-centre sample (carriers, edge routers, firewall pairs, core
// pairs, a spine and leaf fabric, servers, a data-centre interconnect) is
// drawn in the standard theme, then in Blueprint Classic, then in the
// standard theme again. Checked: the theme's art per device class, names in
// bold capitals, each link in its role's colour and the colours apart from
// one another, bolts on the carrier circuits, a link that is down dashed in
// red, the legend and the title block, the choice kept on this machine,
// screenshots at 58 %, 100 % and 200 %, and nothing of the theme left once
// the standard theme is back.
//
//     npm run dev
//     node e2e/blueprint.mjs          # SHOTS=<folder> keeps the screenshots there
import { join } from "node:path";
import { chromium, settle, scratchDir } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const SHOTS = process.env.SHOTS ?? scratchDir("blueprint");
const NOW = 1756000000000;

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

// ------------------------------------------------------------ the sample
const node = (id, label, x, y, deviceType, over = {}) => ({
  id, type: "device", position: { x, y }, width: 76, height: 76,
  data: { label, deviceType, tags: [], addresses: [], ...over },
});
const zone = (id, label, x, y, w, h) => ({
  id, type: "device", position: { x, y }, width: w, height: h, style: { width: w, height: h }, zIndex: -1,
  data: { label, deviceType: "zone", tags: [], addresses: [] },
});
const link = (id, source, target, over = {}) => ({
  id, source, target, sourceHandle: "b", targetHandle: "t", type: "live",
  data: { sourcePortLabel: "", targetPortLabel: "", label: "", pathType: "straight", direction: "none", width: 2,
    color: "#888888", enabled: true, maintenance: false, healthRule: { type: "manual", manualStatus: "unknown" }, ...over },
});
const down = { healthRule: { type: "manual", manualStatus: "down" } };

const nodes = [];
const edges = [];
for (const [dc, ox] of [["DC1", 0], ["DC2", 1100]]) {
  const p = dc.toLowerCase();
  nodes.push(zone(`${p}-zone`, dc, ox - 40, -40, 1000, 1020));
  nodes.push(node(`${p}-carrier`, `Carrier ${dc === "DC1" ? "A" : "B"}`, ox + 380, -330, "mpls-cloud", { }));
  nodes.push(node(`${p}-rtr1`, `${dc}-RTR-01`, ox + 200, 20, "router"));
  nodes.push(node(`${p}-rtr2`, `${dc}-RTR-02`, ox + 600, 20, "router"));
  nodes.push(node(`${p}-fw1`, `${dc}-FW-01`, ox + 200, 180, "firewall"));
  nodes.push(node(`${p}-fw2`, `${dc}-FW-02`, ox + 600, 180, "firewall"));
  nodes.push(node(`${p}-core1`, `${dc}-CORE-01`, ox + 200, 340, "core-switch"));
  nodes.push(node(`${p}-core2`, `${dc}-CORE-02`, ox + 600, 340, "core-switch"));
  nodes.push(node(`${p}-sp1`, `${dc}-SPINE-01`, ox + 250, 500, "distribution-switch", { role: "spine" }));
  nodes.push(node(`${p}-sp2`, `${dc}-SPINE-02`, ox + 550, 500, "distribution-switch", { role: "spine" }));
  for (let i = 0; i < 4; i++) nodes.push(node(`${p}-lf${i + 1}`, `${dc}-LEAF-0${i + 1}`, ox + 60 + i * 230, 660, "access-switch", { role: "leaf" }));
  nodes.push(node(`${p}-srv`, `${dc}-ESX-01`, ox + 60, 820, "server"));
  nodes.push(node(`${p}-blade`, `${dc}-UCS-01`, ox + 290, 820, "blade-chassis"));
  nodes.push(node(`${p}-stor`, `${dc}-SAN-01`, ox + 520, 820, "storage"));
  nodes.push(node(`${p}-phone`, `${dc}-PHONE-01`, ox + 750, 820, "ip-phone"));

  edges.push(link(`${p}-wan1`, `${p}-carrier`, `${p}-rtr1`), link(`${p}-wan2`, `${p}-carrier`, `${p}-rtr2`));
  edges.push(link(`${p}-u1`, `${p}-rtr1`, `${p}-fw1`), link(`${p}-u2`, `${p}-rtr2`, `${p}-fw2`));
  edges.push(link(`${p}-t1`, `${p}-fw1`, `${p}-core1`), link(`${p}-t2`, `${p}-fw2`, `${p}-core2`));
  edges.push(link(`${p}-cc`, `${p}-core1`, `${p}-core2`, { sourceHandle: "r", targetHandle: "l" }));
  edges.push(link(`${p}-cs1`, `${p}-core1`, `${p}-sp1`), link(`${p}-cs2`, `${p}-core2`, `${p}-sp2`));
  // The fabric runs one way: the standard theme draws an arrowhead on it,
  // the drawing does not.
  for (const sp of [1, 2]) for (let i = 1; i <= 4; i++) edges.push(link(`${p}-f${sp}${i}`, `${p}-sp${sp}`, `${p}-lf${i}`, { direction: "forward" }));
  edges.push(link(`${p}-a1`, `${p}-lf1`, `${p}-srv`), link(`${p}-a2`, `${p}-lf2`, `${p}-blade`),
    link(`${p}-a3`, `${p}-lf3`, `${p}-stor`), link(`${p}-a4`, `${p}-lf4`, `${p}-phone`, p === "dc2" ? down : {}));
}
// The interconnect between the two data centres: a carrier circuit.
edges.push(link("dci", "dc1-core2", "dc2-core1", { cableType: "wan", sourceHandle: "r", targetHandle: "l" }));
nodes.push({ id: "note", type: "note", position: { x: 40, y: 940 }, width: 240, height: 60,
  data: { title: "Server VLAN", body: "VLAN 110 · 10.110.0.0/24", variant: "plain" } });

const project = {
  meta: { id: "bp", name: "Two data centres", customer: "Example Customer", site: "", ticket: "", engineer: "A. Engineer",
    description: "", createdAt: NOW, updatedAt: NOW, archived: false },
  documentVersion: 1,
  document: {
    activePageId: "p1", probes: [],
    pages: [{ id: "p1", name: "Overview",
      canvas: { gridEnabled: true, snapEnabled: true, minimap: false, nodeStyle: "glyph",
        viewpoints: [
          { id: "v58", name: "58", x: 40, y: 260, zoom: 0.58 },
          { id: "v100", name: "100", x: 40, y: 360, zoom: 1 },
          { id: "v200", name: "200", x: -260, y: 160, zoom: 2 },
        ] },
      nodes, edges }],
  },
};

// ------------------------------------------------------------ the window
const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1600, height: 1000 }, deviceScaleFactor: 2 });
await page.addInitScript(({ p }) => {
  const callbacks = {};
  let next = 1;
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__TAURI_INTERNALS__ = {
    transformCallback(cb) { const id = next++; callbacks[id] = cb; return id; },
    invoke(cmd) {
      if (cmd === "plugin:event|listen") return Promise.resolve(next++);
      const meta = { id: p.meta.id, name: p.meta.name, customer: p.meta.customer, site: "", ticket: "",
        engineer: p.meta.engineer, description: "", created_at: p.meta.createdAt, updated_at: p.meta.updatedAt, archived: false };
      if (cmd === "list_projects") return Promise.resolve([meta]);
      if (cmd === "load_project") return Promise.resolve({ meta, document_version: p.documentVersion, document: p.document });
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1" });
      if (cmd === "save_project") return Promise.resolve();
      return Promise.resolve([]);
    },
  };
}, { p: project });
page.on("pageerror", (e) => { failures++; console.log("PAGE EXCEPTION:", String(e).slice(0, 300)); });
await page.goto(URL, { waitUntil: "networkidle" });
await settle(page);
await page.locator(".cv-project-open").first().click();
await settle(page);

const canvas = page.locator(".cv-canvas");
const st = (fn) => page.evaluate(fn);
const view = async (n) => { await page.mouse.move(800, 600); await page.keyboard.press(`Alt+${n}`); await settle(page); };
const rgb = (hex) => `rgb(${parseInt(hex.slice(1, 3), 16)}, ${parseInt(hex.slice(3, 5), 16)}, ${parseInt(hex.slice(5, 7), 16)})`;

/** What the standard theme looks like, to compare with once it is back. */
const look = () => page.evaluate(() => {
  const css = (sel, props) => {
    const el = document.querySelector(sel);
    if (!el) return null;
    const s = getComputedStyle(el);
    return Object.fromEntries(props.map((p) => [p, s.getPropertyValue(p)]));
  };
  return {
    canvas: css(".cv-canvas", ["background-color", "font-family"]),
    page: css(".cv-page", ["background-color", "border-top-color", "box-shadow"]),
    label: css('.react-flow__node[data-id="dc1-fw1"] .cv-glyph-label', ["font-weight", "font-size", "text-transform", "color", "text-shadow"]),
    edge: css('.react-flow__edge[data-id="dc1-t1"] .react-flow__edge-path', ["stroke", "stroke-width", "stroke-dasharray", "vector-effect"]),
    zone: css('.react-flow__node[data-id="dc1-zone"] .cv-node', ["background-color", "border-top-style", "border-top-color"]),
    note: css(".cv-note", ["border-top-style", "font-size"]),
    art: document.querySelectorAll("[data-bp-kind]").length,
    themed: document.querySelectorAll("[data-theme], .cv-bp-legend, .cv-bp-title, .cv-bp-bolt").length,
  };
});

await view(2);
const before = await look();
check("the standard theme draws its own glyphs", before.art === 0 && before.themed === 0, JSON.stringify(before));
await page.screenshot({ path: join(SHOTS, "standard-100.png") });

// ------------------------------------------------------------ the theme
await page.locator('[data-region="theme-toggle"]').click();
await settle(page);
check("the theme button turns it on", (await canvas.getAttribute("data-theme")) === "blueprint-classic");
check("and it is kept on this machine", (await page.evaluate(() => localStorage.getItem("corelens.view.canvasTheme"))) === "blueprint-classic");
check("the ground toggle says the theme is drawn on white", await page.locator('[data-region="ground-toggle"]').isDisabled());

const kinds = await page.evaluate(() => [...document.querySelectorAll("[data-bp-kind]")].map((e) => e.getAttribute("data-bp-kind")));
for (const k of ["firewall", "router", "l3core", "spine", "leaf", "server", "bladeChassis", "storage", "cloud"]) {
  check(`the theme's art for ${k}`, kinds.includes(k), kinds.join(","));
}

const label = await page.evaluate(() => {
  const el = document.querySelector('.react-flow__node[data-id="dc1-fw1"] .cv-glyph-label');
  const s = getComputedStyle(el);
  return { weight: s.fontWeight, size: s.fontSize, transform: s.textTransform, lineHeight: s.lineHeight, colour: s.color, shown: el.innerText };
});
check("names in bold capitals at 10.5 px, tight", label.weight === "700" && label.transform === "uppercase" && label.size === "10.5px", JSON.stringify(label));
check("in the theme's ink", label.colour === rgb("#111111"), label.colour);

// The theme shows a device's four handles as small squares on the device
// under the pointer; the standard theme keeps the one a link is drawn by.
const squares = () => page.evaluate(() => [...document.querySelectorAll('.react-flow__node[data-id="dc1-fw1"] .react-flow__handle')].map((h) => getComputedStyle(h).visibility));
{
  const box = await page.locator('.react-flow__node[data-id="dc1-fw1"]').boundingBox();
  await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
  await settle(page);
  const shown = await squares();
  check("a device under the pointer shows a square at each of its four sides", shown.length === 4 && shown.every((v) => v === "visible"), JSON.stringify(shown));
  await page.mouse.move(5, 5);
  await settle(page);
}

const stroke = (id) => page.evaluate((id) => {
  const el = document.querySelector(`.react-flow__edge[data-id="${id}"] .react-flow__edge-path`);
  if (!el) return null;
  const s = getComputedStyle(el);
  return { stroke: s.stroke, width: s.strokeWidth, dash: s.strokeDasharray, effect: s.getPropertyValue("vector-effect") };
}, id);
const roles = {
  untrust: ["dc1-u1", "#D62828"],
  trust: ["dc1-t1", "#2B9348"],
  access: ["dc1-a1", "#5B5BD6"],
  fabric: ["dc1-f11", "#1A1A1A"],
};
const seen = {};
for (const [role, [id, hex]] of Object.entries(roles)) {
  const s = await stroke(id);
  seen[role] = s?.stroke;
  check(`a ${role} link in its colour`, s?.stroke === rgb(hex), JSON.stringify(s));
}
check("lines keep one width at every zoom", (await stroke("dc1-f11"))?.effect === "non-scaling-stroke");
check("the role colours are four different colours", new Set(Object.values(seen)).size === 4, JSON.stringify(seen));
const dn = await stroke("dc2-a4");
check("a link that is down is dashed in red", dn?.stroke === rgb("#D32F2F") && dn.dash !== "none", JSON.stringify(dn));
check("a bolt on each carrier circuit", (await page.locator(".cv-bp-bolt").count()) === 5, String(await page.locator(".cv-bp-bolt").count()));

// One legend, the diagram's own: what its links are, with how many, and
// nothing the drawing does not have.
check("no fixed legend of every role is drawn", (await page.locator('[data-region="bp-legend"], .cv-bp-legend').count()) === 0);
const legend = page.locator('[data-region="link-legend"]');
const entries = () => legend.locator(".cv-legend-item").evaluateAll((els) => els.map((e) => e.getAttribute("data-entry")));
check("the legend lists the roles, the WAN bolt and down this drawing has", JSON.stringify(await entries()) === JSON.stringify(["fabric", "access", "untrust", "trust", "boundary", "wan", "down"]), JSON.stringify(await entries()));
const wanCount = (await legend.locator('[data-entry="wan"] .cv-legend-count').textContent()).trim();
check("with how many: a WAN entry for each bolt", wanCount === "5", wanCount);
const legendUntrust = await legend.locator('[data-entry="untrust"] line').evaluate((l) => getComputedStyle(l).stroke);
check("in the colours the links are drawn in", legendUntrust === seen.untrust, `${legendUntrust} vs ${seen.untrust}`);
const legendBox = await page.locator('[data-region="legend"]').boundingBox();
const canvasBox = await canvas.boundingBox();
check("the legend sits inside the canvas", legendBox && canvasBox && legendBox.x >= canvasBox.x && legendBox.x + legendBox.width <= canvasBox.x + canvasBox.width && legendBox.y + legendBox.height <= canvasBox.y + canvasBox.height, JSON.stringify({ legendBox, canvasBox }));
await st(() => window.__cvStore.getState().updateEdgeData("dc2-a4", { healthRule: { type: "manual", manualStatus: "healthy" } }));
await settle(page);
check("a link no longer down takes Down out of the legend", !(await entries()).includes("down"), JSON.stringify(await entries()));
await st(() => window.__cvStore.getState().updateEdgeData("dc2-a4", { healthRule: { type: "manual", manualStatus: "down" } }));
await settle(page);
check("and puts it back when it is down again", (await entries()).includes("down"), JSON.stringify(await entries()));
await page.locator('[data-region="legend-toggle"]').click();
await settle(page);
check("the legend can be hidden", (await page.locator('[data-region="legend"]').count()) === 0);
check("and the page remembers it", await st(() => {
  const s = window.__cvStore.getState();
  return s.doc.pages.find((p) => p.id === s.doc.activePageId).canvas.legendHidden === true;
}));
await page.locator('[data-region="legend-toggle"]').click();
await settle(page);
check("and shown again", (await legend.count()) === 1);
const title = page.locator('[data-region="bp-title-block"]');
check("the title block names the customer and the drawing", (await title.textContent()).includes("Example Customer") && (await title.textContent()).includes("Two data centres"));
check("in the meta colour", (await title.locator("dd").first().evaluate((d) => getComputedStyle(d).color)) === rgb("#1F3FBF"));
await page.locator('[data-region="title-block-toggle"]').click();
await settle(page);
check("the title block can be hidden", (await title.count()) === 0);
await page.locator('[data-region="title-block-toggle"]').click();
await settle(page);

const z = await page.locator('.react-flow__node[data-id="dc1-zone"] .cv-node').evaluate((e) => {
  const s = getComputedStyle(e);
  return { bg: s.backgroundColor, style: s.borderTopStyle, colour: s.borderTopColor };
});
check("a data centre is a dashed green boundary with no fill", z.style === "dashed" && z.colour === rgb("#2BAE4A") && z.bg === "rgba(0, 0, 0, 0)", JSON.stringify(z));

for (const [n, pc] of [[1, 58], [2, 100], [3, 200]]) {
  await view(n);
  const zoom = await page.locator(".react-flow__viewport").evaluate((el) => new DOMMatrixReadOnly(getComputedStyle(el).transform).a);
  check(`the ${pc} % view`, Math.abs(zoom - pc / 100) < 0.005, String(zoom));
  await page.screenshot({ path: join(SHOTS, `blueprint-${pc}.png`) });
  const h = await page.locator('.react-flow__node[data-id="dc1-core1"] .cv-glyph-label').evaluate((e) => {
    const r = e.getBoundingClientRect();
    return { h: r.height, shown: getComputedStyle(e).display !== "none" && getComputedStyle(e).visibility !== "hidden" };
  });
  console.log(`     ${pc} %: a name is ${h.h.toFixed(1)} px tall on screen`);
  if (pc === 58) check("names are still drawn at 58 %", h.shown && h.h > 5, JSON.stringify(h));
}

// ------------------------------------------------- arrowheads, roles, star
await view(2);
const arrows = (id) => page.locator(`.react-flow__edge[data-id="${id}"] path[marker-end], .react-flow__edge[data-id="${id}"] path[marker-start]`).count();
check("a one-way link carries no arrowhead in the drawing", (await arrows("dc1-f11")) === 0, String(await arrows("dc1-f11")));

await st(() => window.__cvStore.getState().select(null, "dc1-f11"));
await settle(page);
const roleField = page.locator('[data-field="drawing-role"]');
check("the link inspector offers the legend's roles", (await roleField.locator("option").count()) === 7, String(await roleField.locator("option").count()));
for (const [role, hex] of [["untrust", "#D62828"], ["trust", "#2B9348"], ["access", "#5B5BD6"], ["boundary", "#2BAE4A"]]) {
  await roleField.selectOption(role);
  await settle(page);
  const s = await stroke("dc1-f11");
  check(`a link given ${role} by hand is drawn in its colour`, s?.stroke === rgb(hex), JSON.stringify(s));
}
check("boundary is dashed", (await stroke("dc1-f11"))?.dash !== "none");
const bolts = await page.locator(".cv-bp-bolt").count();
await roleField.selectOption("wan");
await settle(page);
check("WAN circuit gives the link a bolt", (await page.locator(".cv-bp-bolt").count()) === bolts + 1, `${bolts} -> ${await page.locator(".cv-bp-bolt").count()}`);
await roleField.selectOption("auto");
await settle(page);
check("Automatic puts it back", (await stroke("dc1-f11"))?.stroke === rgb("#1A1A1A") && (await page.locator(".cv-bp-bolt").count()) === bolts);

await st(() => window.__cvStore.getState().select("dc1-core1", null));
await settle(page);
await page.locator('[role="tablist"].cv-inspector-tabs button[role="tab"]', { hasText: "Identity" }).click();
const starBox = page.locator('[data-field="starred"]');
await starBox.check();
await settle(page);
const star = page.locator('.react-flow__node[data-id="dc1-core1"] .cv-glyph-star path');
check("a starred device carries a star", (await star.count()) === 1);
check("in the star's yellow", (await star.evaluate((p) => getComputedStyle(p).fill)) === rgb("#FFD43B"));
await page.screenshot({ path: join(SHOTS, "blueprint-star-100.png") });
const starSize = async () => (await page.locator('.react-flow__node[data-id="dc1-core1"] .cv-glyph-star').boundingBox())?.width ?? 0;
check("the star is large enough to see at 100 %", (await starSize()) >= 20, String(await starSize()));
check("with a dark outline", (await star.evaluate((p) => getComputedStyle(p).stroke)) === rgb("#5C4300"));
await page.locator('[data-region="zoom-level"]').click();
await settle(page);
await page.locator(".cv-zoom-menu .cv-dropdown-menu button", { hasText: /^25 %/ }).click();
await settle(page);
check("and keeps 14 px or more on screen zoomed out to 25 %", (await starSize()) >= 14, String(await starSize()));
await page.screenshot({ path: join(SHOTS, "blueprint-star-25.png") });
await view(2);
await starBox.uncheck();
await settle(page);
check("and loses it when unstarred", (await star.count()) === 0);
await st(() => window.__cvStore.getState().select(null, null));
await settle(page);

// ------------------------------------------------------------ and back
await view(2);
await page.locator('[data-region="theme-toggle"]').click();
await settle(page);
const after = await look();
check("the standard theme again leaves nothing of the theme", after.themed === 0 && after.art === 0, JSON.stringify(after));
for (const k of Object.keys(before)) {
  check(`and ${k} looks as it did`, JSON.stringify(after[k]) === JSON.stringify(before[k]), `${JSON.stringify(before[k])} -> ${JSON.stringify(after[k])}`);
}
{
  const dots = await squares();
  check("and a device has its one hidden handle again", dots.length === 1 && dots[0] === "hidden", JSON.stringify(dots));
}
await page.screenshot({ path: join(SHOTS, "standard-again-100.png") });
check("the standard theme still draws a one-way link's arrowhead", (await arrows("dc1-f11")) === 1, String(await arrows("dc1-f11")));

// ------------------------------------------- the start screen stays dark
// The theme draws the canvas on white; the screen outside a project is
// chrome, and stays dark with it on, as with the light ground.
await page.locator('[data-region="theme-toggle"]').click();
await settle(page);
await st(() => window.__cvStore.getState().closeProject());
await settle(page);
const ground = await page.locator(".cv-welcome").evaluate((e) => getComputedStyle(e).backgroundImage);
check("the start screen keeps its dark ground with the theme on", ground.includes("rgb(20, 24, 30)") && !ground.includes("rgb(229, 220, 203)"), ground);
await page.screenshot({ path: join(SHOTS, "start-with-theme.png") });
console.log(`     screenshots in ${SHOTS}`);

await browser.close();
if (failures) {
  console.log(`\n${failures} failed`);
  process.exit(1);
}
console.log("\nall passed");
