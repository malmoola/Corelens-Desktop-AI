// Racks that fill themselves after a crawl, driven through the real app:
// the location a device reports offered in the crawl's review, unticked, as
// its rack; heights filled from the imported templates its model names; and
// Build racks from devices placing what both gave.
// Invented names, documentation addresses, an obviously fake password.
//
//     npm run dev            # in another terminal
//     node e2e/rackfill.mjs
import { chromium, settle } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const LOCATION = "Lab row 2 rack B";
const device = (hostname, address, over = {}) => ({
  hostname, address, addresses: [{ ip: address, interface: null, isManagement: true }], probeTarget: address,
  class: "switch", platform: null, serial: null, version: null, neighbors: [], hops: 0, reachedBy: "ssh",
  attached: [], portChannels: [], defaultNextHop: null, stack: null, routes: [], dnsName: null, evidence: {}, ...over,
});
const crawlResult = {
  devices: [
    // Read over SNMP: it says where it is, and its model is a template's part number.
    device("LAB-ACC1", "192.0.2.21", { reachedBy: "snmp", platform: "EX-48P-R", location: LOCATION }),
    // Logged into: a model no template names, and no location.
    device("LAB-CORE1", "192.0.2.20", { platform: "ZZ-9000" }),
  ],
  notVisited: [], failures: [], cancelled: false,
};
// One NetBox device type the person imported, in the shape the app keeps it.
const template = {
  id: "nb-ex-48p", name: "Example Networks EX Series 48P", source: "netbox", manufacturer: "Example Networks",
  model: "EX Series 48P", partNumber: "EX-48P-R", deviceType: "access-switch", units: 2, depth: "full",
  powerW: 150, airflow: "front-to-back",
};
const canvas = { gridEnabled: true, snapEnabled: true, minimap: true, nodeStyle: "glyph" };
const project = {
  meta: { id: "rackfill", name: "Rack fill", createdAt: NOW, updatedAt: NOW },
  documentVersion: 1,
  document: { activePageId: "p1", probes: [], deviceTemplates: [template], pages: [{ id: "p1", name: "Physical", canvas, nodes: [], edges: [] }] },
};

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1600, height: 1000 } });
await page.addInitScript(({ p }) => {
  const listeners = {}, callbacks = {};
  let next = 1;
  window.__cvEmit = (event, payload) => {
    for (const id of listeners[event] ?? []) if (callbacks[id]) callbacks[id]({ event, id, payload });
  };
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__TAURI_INTERNALS__ = {
    transformCallback(cb) { const id = next++; callbacks[id] = cb; return id; },
    invoke(cmd, args) {
      if (cmd === "plugin:event|listen") { (listeners[args.event] ??= []).push(args.handler); return Promise.resolve(next++); }
      const meta = { id: p.meta.id, name: p.meta.name, customer: "", site: "", ticket: "", engineer: "",
        description: "", created_at: p.meta.createdAt, updated_at: p.meta.updatedAt, archived: false };
      if (cmd === "list_projects") return Promise.resolve([meta]);
      if (cmd === "load_project") return Promise.resolve({ meta, document_version: p.documentVersion, document: p.document });
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1" });
      if (cmd === "start_crawl") return Promise.resolve(null);
      if (cmd === "vault_status") return Promise.resolve({ exists: true, unlocked: true, credentials: 0, minimumPassphrase: 12 });
      return Promise.resolve([]);
    },
  };
}, { p: project });
let pageErrors = 0;
page.on("pageerror", (e) => { pageErrors += 1; console.log("PAGE EXCEPTION:", String(e).slice(0, 300)); });
await page.goto(URL, { waitUntil: "networkidle" });
await settle(page);
await page.locator(".cv-project-open").first().click();
await settle(page);

const nodeData = (label) => page.evaluate((label) => window.__cvStore.getState().doc.pages[0].nodes.find((n) => n.data.label === label)?.data, label);

// ------------------------------------------------------------ the crawl
await page.locator("button", { hasText: "Discover devices" }).first().click();
await settle(page);
const advanced = page.locator("details.cv-discover-advanced");
if (!(await advanced.evaluate((el) => el.open))) { await advanced.locator("summary").click(); await settle(page); }
await page.locator('[data-field="discover-engine"]').selectOption("classic");
const panel = page.locator(".cv-discover");
await panel.locator("label", { hasText: "Seed devices" }).locator("input").first().fill("192.0.2.20");
await panel.locator("label", { hasText: "Username" }).first().locator("input").fill("reader");
await panel.locator("label", { hasText: "Password" }).first().locator("input").fill("not-a-real-password");
await panel.locator("button", { hasText: /^Discover$/ }).click();
await settle(page);
await page.evaluate((r) => {
  window.__cvEmit("corelens://crawl", { kind: "started", seed: "192.0.2.20" });
  window.__cvEmit("corelens://crawl-result", r);
  window.__cvEmit("corelens://crawl", { kind: "finished", reached: 2, failed: 0, cancelled: false });
}, crawlResult);
await settle(page);
await page.locator("button").filter({ hasText: /^Add .* to diagram$/ }).last().click();
await settle(page);

// ------------------------------------------------------------ the review
const review = page.locator(".cv-reconcile");
check("(the crawl's changes are up for review)", (await review.count()) === 1);
const rows = await review.locator("li").evaluateAll((lis) => lis.map((li) => [li.querySelector("input").checked, li.querySelector(".cv-reconcile-title").textContent, li.querySelector(".cv-reconcile-detail")?.textContent ?? ""]));
const offered = rows.filter((r) => /its location as its rack/.test(r[1]));
check("the location a device reports is offered as its rack", offered.length === 1 && offered[0][1] === "LAB-ACC1: its location as its rack", JSON.stringify(rows));
check("unticked", offered.length === 1 && offered[0][0] === false, JSON.stringify(offered));
check("saying what the device said and where it came from", offered.length === 1 && offered[0][2].includes(`“${LOCATION}”`) && offered[0][2].includes("SNMP sysLocation"), JSON.stringify(offered));
check("and a device that says nothing about where it is is offered nothing", !rows.some((r) => /^LAB-CORE1: its location/.test(r[1])), JSON.stringify(rows));

// Applied as offered, nothing is put in a rack.
const undoBefore = await page.evaluate(() => window.__cvStore.getState().past.length);
await review.locator("li", { hasText: "LAB-ACC1: its location as its rack" }).locator("input").check();
await settle(page);
await review.locator("button", { hasText: /^Apply \d+ changes?$/ }).click();
await settle(page);
check("ticked, the location becomes the device's rack", (await nodeData("LAB-ACC1"))?.rack === LOCATION, JSON.stringify(await nodeData("LAB-ACC1")));
check("and the device without one has none", (await nodeData("LAB-CORE1")) !== undefined && (await nodeData("LAB-CORE1")).rack === undefined);
check("in the same single step as the rest of the crawl", await page.evaluate((d) => window.__cvStore.getState().past.length === d + 1, undoBefore));
check("no height is guessed for a crawled device", (await nodeData("LAB-ACC1")).rackUnits === undefined);

// ------------------------------------------------------------ the racks
await page.locator(".cv-nav-item", { hasText: /^Racks$/ }).click();
await settle(page);
const fill = page.locator('.cv-racks button[data-action="fill-heights"]');
check("the racks offer to fill heights, counting what a template matches", (await fill.innerText()).trim() === "Fill heights from templates (1 matched)", await fill.innerText());
const stepsBefore = await page.evaluate(() => window.__cvStore.getState().past.length);
await fill.click();
await settle(page);
const message = await page.locator(".cv-racks-message").textContent();
check("filling says how many it gave a height and lists what matched nothing",
  message === "1 device given a height from a template. No template for LAB-CORE1 (ZZ-9000).", message);
const acc = await nodeData("LAB-ACC1");
check("the matched device takes the template's height, depth, airflow and power",
  acc.rackUnits === 2 && acc.rackDepth === "full" && acc.airflow === "front-to-back" && acc.powerW === 150, JSON.stringify(acc));
check("and keeps the model it reported", acc.model === "EX-48P-R", acc.model);
check("as one undo step", await page.evaluate((d) => window.__cvStore.getState().past.length === d + 1, stepsBefore));
check("then there is nothing left to match", (await fill.innerText()).trim() === "Fill heights from templates (0 matched)", await fill.innerText());

await page.locator(".cv-racks button", { hasText: "Build racks from devices" }).click();
await settle(page);
check("building racks makes the rack the location named", (await page.locator(".cv-rack-name").evaluateAll((els) => els.map((e) => e.value))).includes(LOCATION));
const placed = await nodeData("LAB-ACC1");
check("and places the device in it, two U tall", placed.rackU === 41 &&
  Math.round((await page.locator(`.cv-rack-item[data-device]`, { hasText: "LAB-ACC1" }).boundingBox())?.height ?? 0) === 28, JSON.stringify(placed));

// Undo takes the placing, then the filling, back.
await page.evaluate(() => { window.__cvStore.getState().undo(); window.__cvStore.getState().undo(); });
await settle(page);
const undone = await nodeData("LAB-ACC1");
check("undone, the device has no height again and its rack text stays", undone.rackUnits === undefined && undone.rackU === undefined && undone.rack === LOCATION, JSON.stringify(undone));
check("and the button counts it again", (await fill.innerText()).trim() === "Fill heights from templates (1 matched)", await fill.innerText());

// A device a sheet already put at a U, with no height: the template's 2U
// would reach past the top of its 4U rack, so it is left as it is and named.
await page.evaluate(() => {
  const s = window.__cvStore;
  const st = s.getState();
  s.setState({
    doc: {
      ...st.doc,
      racks: [...(st.doc.racks ?? []), { id: "r-tight", name: "Tight rack", units: 4 }],
      pages: st.doc.pages.map((p, i) => (i === 0 ? { ...p, nodes: [...p.nodes, { id: "tight", type: "device", position: { x: 0, y: 400 },
        data: { label: "LAB-TIGHT", deviceType: "switch", tags: [], addresses: [], model: "EX-48P-R", rack: "Tight rack", rackU: 4 } }] } : p)),
    },
  });
});
await settle(page);
await fill.click();
await settle(page);
const tightMessage = await page.locator(".cv-racks-message").textContent();
check("a placed device the template's height would not fit is named, not grown",
  tightMessage.includes("Left as they are, because the template's height would not fit where they are placed: LAB-TIGHT"), tightMessage);
check("and keeps having no height", (await nodeData("LAB-TIGHT")).rackUnits === undefined, JSON.stringify(await nodeData("LAB-TIGHT")));
check("while the device with room is filled", (await nodeData("LAB-ACC1")).rackUnits === 2, JSON.stringify(await nodeData("LAB-ACC1")));

check("no page errors", pageErrors === 0, String(pageErrors));
await browser.close();
console.log(failures === 0 ? "\nall checks passed" : `\n${failures} check(s) failed`);
process.exit(failures === 0 ? 0 : 1);
