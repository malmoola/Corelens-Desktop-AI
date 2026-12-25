// The Inventory screen and colouring the diagram by what the devices are:
// every device in one table, filtered and sorted, the software each model
// runs counted with the device that differs marked, the rows shown exported
// as CSV and Excel, the lifecycle table still below; and the canvas menu's
// colour by site, vendor, model and software version with its legend.
// Stubbed backend; invented names, documentation addresses.
//
//     npm run dev            # in another terminal
//     node e2e/inventory.mjs
import { chromium, settle } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;
const READ = Date.UTC(2026, 10, 30, 9, 0, 0);

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const device = (id, label, x, y, address, extra = {}) => ({
  id, type: "device", position: { x, y }, width: 76, height: 76,
  data: { label, deviceType: "access-switch", tags: [], addresses: [{ id: `${id}-a`, label: "Mgmt", address, isPrimary: true }], locked: false, maintenance: false, showDetails: true, ...extra },
});
const ios = (v) => `Contoso OS Software, Version ${v}, RELEASE SOFTWARE`;

const project = {
  meta: { id: "inventory", name: "Inventory lab", createdAt: NOW, updatedAt: NOW },
  documentVersion: 1,
  document: {
    activePageId: "p1",
    probes: [],
    lifecycle: [{ model: "CS-9000", endOfSale: "2020-01-01", endOfSupport: "2030-01-01", note: "" }],
    pages: [{
      id: "p1", name: "Core", canvas: { gridEnabled: true, snapEnabled: true, minimap: false, nodeStyle: "glyph" },
      nodes: [
        device("a", "SW-1", 0, 0, "192.0.2.11", { vendor: "Contoso", model: "CS-9000", serial: "FAKE0001", osVersion: ios("4.1(2)"), site: "Site A", rack: "R1", rackU: 12,
          inventory: { collectedAt: READ, ports: [], vlans: [], routes: [], spanningTree: [] } }),
        device("b", "SW-2", 200, 0, "192.0.2.12", { vendor: "Contoso", model: "CS-9000", serial: "FAKE0002", osVersion: ios("4.1(2)"), site: "Site A" }),
        device("c", "SW-10", 400, 0, "192.0.2.13", { vendor: "Contoso", model: "CS-9000", serial: "FAKE0003", osVersion: ios("4.0(9)"), site: "Site B" }),
        // A model whose name starts with another's: the other's button must not catch it.
        device("e", "SW-20", 600, 0, "192.0.2.20", { vendor: "Contoso", model: "CS-9000X", serial: "FAKE0005", osVersion: ios("4.1(2)"), site: "Site A" }),
        device("d", "FW-1", 200, 250, "192.0.2.1", { deviceType: "firewall", vendor: "Fabrikam", model: "FX-100", serial: "FAKE0004", osVersion: "7.2.5", site: "Site B" }),
        { id: "box", type: "device", position: { x: 600, y: 300 }, width: 120, height: 80, data: { label: "A drawn box", deviceType: "rectangle", tags: [], addresses: [], locked: false, maintenance: false, showDetails: true } },
      ],
      edges: [],
    }],
  },
};

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1500, height: 950 } });
await page.addInitScript(({ p }) => {
  localStorage.setItem("corelens.projects.v1", JSON.stringify({ [p.meta.id]: p }));
  localStorage.setItem("corelens.view.timeFormat", "dtg-zulu");
  let next = 1;
  window.__calls = [];
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__TAURI_INTERNALS__ = {
    transformCallback() { return next++; },
    invoke(cmd, args) {
      if (cmd === "plugin:event|listen") return Promise.resolve(next++);
      window.__calls.push({ cmd, args });
      const meta = { id: p.meta.id, name: p.meta.name, customer: "", site: "", ticket: "", engineer: "", description: "", created_at: p.meta.createdAt, updated_at: p.meta.updatedAt, archived: false };
      if (cmd === "list_projects") return Promise.resolve([meta]);
      if (cmd === "load_project") return Promise.resolve({ meta, document_version: p.documentVersion, document: p.document });
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1" });
      if (cmd === "pick_export_target") return Promise.resolve({ token: `t-${next++}`, path: `/tmp/${args.filename}` });
      if (cmd === "save_export") return Promise.resolve(null);
      return Promise.resolve([]);
    },
  };
}, { p: project });
page.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));
await page.goto(URL, { waitUntil: "networkidle" });
await settle(page);
await page.locator(".cv-project-open").first().click();
await settle(page);

const calls = (cmd) => page.evaluate((cmd) => window.__calls.filter((c) => c.cmd === cmd), cmd);
const saved = async () => {
  const last = (await calls("save_export")).at(-1);
  return last ? Buffer.from(last.args.contentsB64, "base64") : Buffer.alloc(0);
};
const screen = page.locator('[data-region="inventory"]');
const names = () => screen.locator(".cv-inventory-table tbody tr td:first-child").allInnerTexts();

// ------------------------------------------------------------- the table
await page.locator(".cv-nav-item", { hasText: /^Inventory$/ }).click();
await settle(page);
check("Inventory opens on the device table", (await screen.count()) === 1 && (await screen.locator(".cv-inventory-table").count()) === 1);
{
  // A device's name is on one line, not broken at its hyphens, while a model of many words may wrap.
  const broken = await screen.locator(".cv-inventory-table tbody tr td:first-child").evaluateAll((cells) => cells.filter((c) => {
    const range = document.createRange();
    range.selectNodeContents(document.createTreeWalker(c, NodeFilter.SHOW_TEXT).nextNode());
    return new Set([...range.getClientRects()].map((r) => Math.round(r.top))).size > 1;
  }).map((c) => c.textContent));
  await page.setViewportSize({ width: 1100, height: 950 });
  await settle(page);
  const narrow = await screen.locator(".cv-inventory-table tbody tr td:first-child").evaluateAll((cells) => cells.map((c) => getComputedStyle(c).whiteSpace));
  check("no device's name is broken over two lines", broken.length === 0 && narrow.every((w) => w === "nowrap"), JSON.stringify({ broken, narrow }));
  await page.setViewportSize({ width: 1500, height: 950 });
  await settle(page);
}
const heads = await screen.locator(".cv-inventory-table thead th").allInnerTexts();
check("with what a device is, where, what it runs, when it was read and its lifecycle",
  JSON.stringify(heads.map((h) => h.trim())) === JSON.stringify(["Device", "Address", "Vendor", "Model", "Serial", "Release", "Site", "Rack", "Last read", "Lifecycle", "Golden configuration"]), heads.join(" | "));
check("every device once, sorted by name the way a person reads it, and no drawn box",
  JSON.stringify(await names()) === JSON.stringify(["FW-1", "SW-1", "SW-2", "SW-10", "SW-20"]), (await names()).join(","));
check("the count says how many are shown", /5 of 5 devices shown/.test(await screen.locator('[data-region="inventory-count"]').innerText()));
const sw1 = screen.locator('tr[data-node="a"]');
const sw1Text = (await sw1.innerText()).replace(/\s+/g, " ");
check("a row carries the release read from the version line, the rack and U, the last read and the lifecycle",
  /4\.1\(2\)/.test(sw1Text) && /R1 U12/.test(sw1Text) && /300900Z NOV 26/.test(sw1Text) && /Past end of sale/.test(sw1Text), sw1Text);
check("the whole version line is on the release cell's title", (await sw1.locator("td").nth(5).getAttribute("title")) === "Contoso OS Software, Version 4.1(2), RELEASE SOFTWARE");
check("a device never read says so", /not read/.test(await screen.locator('tr[data-node="b"]').innerText()));

// ------------------------------------------------------ version drift
const drift = screen.locator('tr[data-drift="yes"]');
check("the one device off its model's most common release is marked", (await drift.count()) === 1 && (await drift.getAttribute("data-node")) === "c");
check("and the mark says which release most of the model run",
  (await drift.locator(".cv-inventory-drift").getAttribute("title")) === "Most devices of this model run 4.1(2).");
const models = screen.locator('[data-region="inventory-models"]');
const cs = (await models.locator('li[data-model="CS-9000"]').innerText()).replace(/\s+/g, " ");
check("the software per model is counted above the table", /Contoso CS-9000 3/.test(cs) && /4\.1\(2\) \(2\), 4\.0\(9\) \(1\)/.test(cs) && /1 differs from 4\.1\(2\)/.test(cs), cs);
const fx = (await models.locator('li[data-model="FX-100"]').innerText()).replace(/\s+/g, " ");
check("a model whose devices all agree marks nothing", !/differ/.test(fx), fx);

// ------------------------------------------------------------- filter
const filter = screen.getByRole("searchbox", { name: "Filter devices" });
await filter.fill("drift:yes");
await settle(page);
check("drift:yes shows only the device that differs", JSON.stringify(await names()) === JSON.stringify(["SW-10"]), (await names()).join(","));
await filter.fill('site:"site b" -vendor:fabrikam');
await settle(page);
check("a quoted value and an exclusion narrow as in the register", JSON.stringify(await names()) === JSON.stringify(["SW-10"]), (await names()).join(","));
await filter.fill("fake0002");
await settle(page);
check("a bare word finds a serial", JSON.stringify(await names()) === JSON.stringify(["SW-2"]), (await names()).join(","));
check("and the count follows the filter", /1 of 5 devices shown/.test(await screen.locator('[data-region="inventory-count"]').innerText()));
await filter.fill("nothing-like-this");
await settle(page);
check("a filter that matches nothing says so", (await screen.locator('[data-region="inventory-nomatch"]').count()) === 1);
await screen.getByRole("button", { name: "Clear the filter" }).click();
await settle(page);
check("Clear the filter shows every device again", (await names()).length === 5);
await models.locator('li[data-model="CS-9000"] button').click();
await settle(page);
const csButton = models.locator('li[data-model="CS-9000"] button');
check("a model's button shows that model alone, not one whose name merely starts the same",
  JSON.stringify(await names()) === JSON.stringify(["SW-1", "SW-2", "SW-10"]) && (await csButton.getAttribute("aria-pressed")) === "true", `${(await names()).join(",")} / ${await csButton.getAttribute("aria-pressed")}`);
check("and leaves the typed filter as it was", (await filter.inputValue()) === "");
check("the count follows the model chosen", /3 of 5 devices shown/.test(await screen.locator('[data-region="inventory-count"]').innerText()));

// ------------------------------------------------------------- sort
const sortBy = (col) => screen.locator(`.cv-inventory-table thead button[data-column="${col}"]`).click();
await sortBy("address");
await settle(page);
check("a heading sorts by its column", JSON.stringify(await names()) === JSON.stringify(["SW-1", "SW-2", "SW-10"]));
check("and says so to a screen reader", (await screen.locator('th[aria-sort="ascending"]').innerText()).trim() === "Address");
await sortBy("address");
await settle(page);
check("a second click reverses it", JSON.stringify(await names()) === JSON.stringify(["SW-10", "SW-2", "SW-1"]) && (await screen.locator('th[aria-sort="descending"]').count()) === 1);
await sortBy("lastRead");
await settle(page);
check("by last read, a device never read goes last", (await names())[0] === "SW-1");

// ------------------------------------------------------------- export
await screen.getByRole("button", { name: "Export CSV" }).first().click();
await settle(page);
check("Export CSV saves under the project's name", (await calls("pick_export_target")).at(-1)?.args.filename === "inventory-lab-inventory.csv", JSON.stringify((await calls("pick_export_target")).at(-1)?.args));
const csv = (await saved()).toString("utf8").trim().split(/\r?\n/);
check("the CSV is the rows shown, in the order shown", csv.length === 4 && csv[1].startsWith("SW-1,") && csv[2].startsWith("SW-2,") && csv[3].startsWith("SW-10,"), csv.join(" / "));
check("with the whole version line, the release and the most common one where it differs",
  csv[0].startsWith("Device,Address,Vendor,Model,Serial,Software,Release,Most common release of its model") && csv[3].includes(',4.0(9),4.1(2),'), csv[3]);
await screen.getByRole("button", { name: "Export Excel" }).click();
await settle(page);
const xlsx = await saved();
check("Export Excel saves a workbook of the same rows", (await calls("pick_export_target")).at(-1)?.args.filename === "inventory-lab-inventory.xlsx" && xlsx.subarray(0, 2).toString() === "PK" && xlsx.includes(Buffer.from("FAKE0003")) && !xlsx.includes(Buffer.from("FW-1")));

await csButton.click();
await settle(page);
check("the model's button pressed again shows every model", (await names()).length === 5 && (await csButton.getAttribute("aria-pressed")) === "false");

// ------------------------------------------------------------- lifecycle
const life = page.locator('[data-region="inventory-lifecycle"]');
check("the lifecycle table is still on the screen, below", (await life.count()) === 1 && /End of sale and end of support/.test(await life.innerText()));
check("and still reads the table kept in the project", /1 model in the table/.test(await life.innerText()));

// ------------------------------------------------- from a row to its device
// A device's name in the table is the way to it: the screen closes, the
// device is selected and the view moves to it. Finding the one switch on an
// odd release used to mean reading its name and searching the diagram.
{
  const link = screen.locator('tr[data-node="c"] td:first-child [data-action="show-on-diagram"]');
  check("a device's name in the table is a link to it on the diagram",
    (await link.count()) === 1 && (await link.getAttribute("title")) === "Select SW-10 on the diagram and zoom to it.", String(await link.getAttribute("title").catch(() => null)));
  await link.click();
  await settle(page);
  await page.waitForTimeout(500);
  const went = await page.evaluate(() => { const s = window.__cvStore.getState(); return { tools: s.toolsOpen, selected: s.selectedNodeId }; });
  check("following it closes Inventory and selects that device", went.tools === false && went.selected === "c" && (await screen.count()) === 0, JSON.stringify(went));
  const box = await page.locator('.react-flow__node[data-id="c"]').boundingBox();
  check("and the diagram has moved to it", !!box && box.x >= 0 && box.y >= 0 && box.x + box.width <= 1500 && box.y + box.height <= 950, JSON.stringify(box));
}

// ------------------------------------------------- colour by on the diagram
await page.keyboard.press("Escape");
await settle(page);
await page.locator(".cv-nav-item", { hasText: /^Diagram$/ }).click();
await settle(page);
const inkOf = (label) => page.locator(".react-flow__node", { hasText: label }).first().locator("svg.cv-glyph-art, .cv-node-icon svg").first().evaluate((el) => getComputedStyle(el).color);
// Colouring is the canvas strip's Colour menu.
const menuItem = async (text) => {
  await page.locator('[data-region="colour-menu"]').click();
  await settle(page);
  return page.locator(".cv-colour-menu .cv-dropdown-menu button", { hasText: text });
};
for (const [mode, label, heading, expect] of [
  ["site", "Colour devices by site", "Site", ["Site A", "Site B"]],
  ["vendor", "Colour devices by vendor", "Vendor", ["Contoso", "Fabrikam"]],
  ["model", "Colour devices by model", "Model", ["Contoso CS-9000", "Contoso CS-9000X", "Fabrikam FX-100"]],
  ["version", "Colour devices by software version", "Software version", ["Contoso CS-9000 4.0(9)", "Contoso CS-9000 4.1(2)", "Contoso CS-9000X 4.1(2)", "Fabrikam FX-100 7.2.5"]],
]) {
  const item = await menuItem(label);
  check(`the strip's Colour menu offers ${label.toLowerCase()}`, (await item.count()) === 1);
  if (!(await item.count())) { await page.locator('[data-region="colour-menu"]').click(); continue; }
  await item.click();
  await settle(page);
  const legend = page.locator(".cv-legend");
  check(`colouring by ${mode} puts up a legend headed ${heading}`, (await legend.getAttribute("data-colour-by")) === mode && (await legend.locator(".cv-legend-head span").first().textContent()) === heading);
  const keys = await legend.locator(".cv-legend-key").allInnerTexts();
  check(`which lists each ${mode} once`, JSON.stringify(keys) === JSON.stringify(expect), keys.join(" | "));
  if (mode === "version") {
    const [a, b, c] = [await inkOf("SW-1"), await inkOf("SW-2"), await inkOf("SW-10")];
    check("two devices on one release share a colour and the one that differs does not", a === b && a !== c, `${a} ${b} ${c}`);
  }
}
await page.locator(".cv-legend-off").click();
await settle(page);
check("the legend turns colouring back to health", (await page.locator(".cv-legend").count()) === 0);

await browser.close();
console.log(failures === 0 ? "\nall checks passed" : `\n${failures} check(s) failed`);
process.exit(failures === 0 ? 0 : 1);
