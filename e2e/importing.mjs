// Import and export, driven through the real app with the Tauri bridge stubbed
// (Phase 5): Visio bends and label formatting, draw.io, a
// spreadsheet with its columns matched by hand, saved SNMP walks,
// NetBox and Nmap; Visio and draw.io files of every
// page, PDF of every page, the table CSVs,
// the report with its drawings, the interactive HTML page and
// a project as a folder.
// Invented names, documentation addresses.
//
//     npm run dev            # in another terminal
//     node e2e/importing.mjs
import { chromium, settle } from "./harness.mjs";
import { walkKeyboard, stayedInside } from "./kept-keyboard.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const dev = (id, label, x, address, extra = {}) => ({
  id, type: "device", position: { x, y: 0 }, width: 76, height: 76,
  data: { label, deviceType: "access-switch", tags: [], locked: false, maintenance: false, showDetails: true,
    addresses: address ? [{ id: `${id}-a`, label: "Management", address, isPrimary: true }] : [], ...extra },
});
const canvas = { gridEnabled: true, snapEnabled: true, minimap: false, nodeStyle: "glyph" };
const project = {
  meta: { id: "importing", name: "Import lab", createdAt: NOW, updatedAt: NOW },
  documentVersion: 1,
  document: {
    activePageId: "p1",
    probes: [{ id: "pr1", projectId: "importing", objectKind: "node", objectId: "a", name: "Ping", kind: "icmp", target: "192.0.2.10", intervalSeconds: 5, timeoutMs: 1000, failureThreshold: 3, recoveryThreshold: 2, enabled: true, maintenance: false, isPrimary: true }],
    pages: [
      { id: "p1", name: "Core", canvas, nodes: [
          dev("a", "CORE-SW1", 0, "192.0.2.10", { serial: "FOC0000X0AA", inventory: { collectedAt: NOW, routes: [], spanningTree: [], vlans: [{ id: 10, name: "STAFF" }], ports: [{ port: "Gi0/1", status: "connected", mode: "access", vlan: 10 }] } }),
          // Drawn from an imported stencil: the exports that carry a drawing say so.
          dev("b", "EDGE-RTR1", 300, "192.0.2.1", { imageDataUrl: "data:image/svg+xml;base64,PHN2Zy8+" }),
        ],
        edges: [{ id: "ab", source: "a", target: "b", type: "live", data: { sourcePortLabel: "Gi0/1", targetPortLabel: "Gi0/0", label: "", enabled: true, maintenance: false, waypoints: [{ x: 40, y: 150 }, { x: 340, y: 150 }], healthRule: { type: "manual", manualStatus: "healthy" } } }] },
      { id: "p2", name: "Branch", canvas, nodes: [dev("c", "BR-SW1", 0, "198.51.100.2")], edges: [] },
    ],
  },
};

const walkDevice = {
  hostname: "ACCESS-SW7", address: "192.0.2.7", addresses: [{ ip: "192.0.2.7", interface: "Vl1", isManagement: true }], probeTarget: "192.0.2.7",
  class: "switch", platform: "WS-C2960CX-8PC-L", serial: "FOC0000X0BB", version: "Cisco IOS Software", hops: 0, reachedBy: "snmp",
  neighbors: [{ deviceId: "EDGE-SW2", shortName: "EDGE-SW2", addresses: [{ ip: "192.0.2.112", interface: null, isManagement: true }], localInterface: "Gi0/1", remoteInterface: "Port 4", platform: null, capabilities: ["Bridge"], version: "USW-Lite-8", class: "switch", discoveredBy: "lldp", serial: null, chassisId: "00:00:5e:00:53:a8", vendor: null }],
  attached: [], portChannels: [], routes: [], spanningTree: [], vlans: [], portVlans: [], ports: [],
};

const drawing = {
  pages: [{ name: "Page-1", devices: [
      { id: "1", label: "DRAWN-RTR", addresses: ["192.0.2.201"], deviceType: "router", model: "router", properties: {}, x: 1, y: -1, width: 0.6, height: 0.6, labelStyle: { bold: true, italic: false, size: 12, color: "#ff0000", align: "left" } },
      { id: "2", label: "DRAWN-SW", addresses: [], deviceType: "l3-switch", model: "switch", properties: {}, x: 4, y: -3, width: 0.6, height: 0.6, labelStyle: null },
    ], links: [{ source: "1", target: "2", label: "", sourcePort: "Gi0/0", targetPort: "Gi1/0/1", glued: true, color: "#0070c0", waypoints: [[1, -3]] }] }],
  warnings: ["Page-1: 2 lines not joined to two shapes were left out."],
};

const netbox = JSON.stringify({ devices: [
  { name: "NB-CORE1", device_type: { model: "C9500-24Y4C", manufacturer: { name: "Cisco" } }, role: { name: "Core Switch" }, site: { name: "Lab" }, rack: { name: "R01" }, position: 40, primary_ip4: { address: "192.0.2.50/24" }, serial: "NB0001", tags: [] },
  { name: "NB-FW1", device_type: { model: "FG-100F", manufacturer: { name: "Fortinet" } }, role: { name: "Firewall" }, site: { name: "Lab" }, primary_ip4: { address: "192.0.2.51/24" }, tags: [] },
], cables: [{ id: 1, label: "C-1", a_terminations: [{ object_type: "dcim.interface", object: { device: { name: "NB-CORE1" }, name: "Te1/0/1" } }], b_terminations: [{ object_type: "dcim.interface", object: { device: { name: "NB-FW1" }, name: "port1" } }] }] });

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1600, height: 1000 } });
// Every Export section open, as this harness drives exports in them.
await page.addInitScript(() => { window.__cvExportGroupsOpen = true; });
await page.addInitScript(({ p, walkDevice, drawing, netbox }) => {
  const listeners = {}, callbacks = {};
  let next = 1;
  window.__calls = [];
  window.__exports = [];
  window.__picked = null;
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__TAURI_INTERNALS__ = {
    transformCallback(cb) { const id = next++; callbacks[id] = cb; return id; },
    invoke(cmd, args) {
      if (cmd === "plugin:event|listen") { listeners[args.event] = args.handler; return Promise.resolve(next++); }
      window.__calls.push({ cmd, args });
      const meta = { id: p.meta.id, name: p.meta.name, customer: "", site: "", ticket: "", engineer: "", description: "", created_at: p.meta.createdAt, updated_at: p.meta.updatedAt, archived: false };
      if (cmd === "list_projects") return Promise.resolve([meta]);
      if (cmd === "load_project") {
        // The project as given when it is opened; what is on screen after that.
        const document = window.__opened ? window.__cvStore.getState().doc : p.document;
        window.__opened = true;
        return Promise.resolve({ meta, document_version: p.documentVersion, document });
      }
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1", welcomeSeen: "1" });
      if (cmd === "vault_status") return Promise.resolve({ exists: true, unlocked: true, credentials: 0, minimumPassphrase: 12 });
      if (cmd === "plugin:dialog|open") return Promise.resolve(window.__picked);
      if (cmd === "plugin:dialog|save") return Promise.resolve(`/tmp/${args.options?.defaultPath ?? "out"}`);
      if (cmd === "pick_export_target") return Promise.resolve({ token: `t-${next++}`, path: args.folder ? `${args.folder}/${args.filename}` : `/tmp/${args.filename}` });
      if (cmd === "pick_export_folder") return Promise.resolve({ token: `f-${next++}`, path: args.folder ?? "/tmp/picked" });
      if (cmd === "save_export") {
        // A disk that fills after so many files.
        if (window.__failSaveAfter !== undefined && window.__exports.length >= window.__failSaveAfter) return Promise.reject("No space left on the disk");
        const bytes = Uint8Array.from(atob(args.contentsB64), (c) => c.charCodeAt(0));
        window.__exports.push({ path: args.path, text: new TextDecoder().decode(bytes) });
        return Promise.resolve(null);
      }
      if (cmd === "describe_subnet") return Promise.resolve({ network: "192.0.2.0", broadcast: "192.0.2.255", prefix: 24, hosts: 254 });
      if (cmd === "read_snmp_walk") return Promise.resolve({ device: walkDevice, rows: 80, unknownNames: ["SNMPv2-MIB::sysORDescr"], unknownRows: 12, problems: [] });
      if (cmd === "read_nmap_xml") return Promise.resolve({ scanned: 10, up: 2, args: "nmap -sT", hosts: [
        { ip: "192.0.2.5", rttMs: 0.18, hostname: "nas1.example.test", nameSource: "dns", mac: null, vendor: null, ports: [{ port: 22, service: "ssh" }], serial: null, product: "OpenSSH", webServer: null, webTitle: null },
        { ip: "192.0.2.9", rttMs: 3.8, hostname: null, nameSource: null, mac: "00:00:5e:00:53:09", vendor: "ICANN, IANA Department", ports: [{ port: 22, service: "ssh" }, { port: 80, service: "http" }], serial: null, product: "Cisco SSH", webServer: "Cisco IOS http config", webTitle: null },
      ] });
      // An inventory kept by site: a heading row over each site's devices,
      // the top rack unit and a height, and the device each one hangs off.
      if (cmd === "read_spreadsheet" && /by-site/.test(args.path)) return Promise.resolve([
        { name: "Inventory", rows: [
          ["Hostname", "Mgmt IP", "Rack", "Top RU", "Height", "Management device"],
          ["North hall"],
          ["BS-CORE-1", "192.0.2.71", "R01", "20", "2", ""],
          ["BS-ACC-1", "192.0.2.72", "R01", "18", "1", "BS-CORE-1"],
          ["South hall"],
          ["BS-ACC-2", "192.0.2.73", "R07", "12", "", "BS-CORE-1"],
        ] },
      ]);
      // A file of links: one between devices that are drawn, and six rows
      // naming five devices that are not.
      if (cmd === "read_spreadsheet" && /links/.test(args.path)) return Promise.resolve([
        { name: "Links", rows: [
          ["Source", "Target", "Source port", "Target port"],
          ["BS-ACC-2", "BS-ACC-1", "Gi0/1", "Gi0/2"],
          ["BS-ACC-2", "GONE-1", "", ""],
          ["BS-ACC-1", "GONE-1", "", ""],
          ["GONE-2", "GONE-1", "", ""],
          ["GONE-3", "BS-CORE-1", "", ""],
          ["gone-3", "BS-CORE-1", "", ""],
          ["GONE-4", "GONE-5", "", ""],
        ] },
      ]);
      // A long inventory with no site in it: sixty devices.
      if (cmd === "read_spreadsheet" && /long/.test(args.path)) return Promise.resolve([
        { name: "Devices", rows: [["Hostname", "Type"], ...Array.from({ length: 60 }, (_, i) => [`LONG-SW-${String(i + 1).padStart(2, "0")}`, "access-switch"])] },
      ]);
      if (cmd === "read_spreadsheet") return Promise.resolve([
        { name: "Title", rows: [["Inventory"]] },
        { name: "Devices", rows: [["Lab inventory, level 2"], ["Hostname", "Mgmt IP", "Backup IP", "Location", "Cabinet"], ["XL-SW1", "192.0.2.61", "198.51.100.61", "Lab", "R02"], ["XL-SW2", "192.0.2.62", "198.51.100.62", "Lab", "R02"]] },
      ]);
      // A file this run wrote and reads back, or the NetBox export.
      if (cmd === "read_import") return Promise.resolve(window.__files?.[args.path] ?? netbox);
      if (cmd === "import_drawio") return Promise.resolve(drawing);
      if (cmd === "diagram_pdf_pages" || cmd === "diagram_pdf" || cmd === "diagram_vsdx") return Promise.resolve([37, 80, 68, 70]);
      if (cmd === "save_project_folder") return Promise.resolve(`${args.folder}/${args.name}`);
      if (cmd === "save_project") return Promise.resolve(null);
      return Promise.resolve([]);
    },
  };
}, { p: project, walkDevice, drawing, netbox });
page.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));
await page.goto(URL, { waitUntil: "networkidle" });
await settle(page);
await page.locator(".cv-project-open").first().click();
await settle(page);

const st = (fn, arg) => page.evaluate(fn, arg);
const allNodes = () => st(() => window.__cvStore.getState().doc.pages.flatMap((pg) => pg.nodes));
const nodeByLabel = async (label) => (await allNodes()).find((n) => n.data.label === label);
const calls = (cmd) => st((cmd) => window.__calls.filter((c) => c.cmd === cmd), cmd);

// Compare, Racks and the two imports left the bottom panel for a
// screen of their own. Opening one is a button on the toolbar and then a tab,
// so this says which of the two a name is and goes to the right place.
// Racks is a screen on the rail, Compare a tab in the dock's Monitor group,
// and the two imports the Import dialog's two sources; this goes to the
// right place for a name.
const IMPORTS = { "From a file": "csv", "From a drawing": "visio" };
let keyboardWalked = false;
const openTab = async (name) => {
  const dialog = page.locator('[data-region="import-dialog"]');
  if (IMPORTS[name]) {
    if (!(await dialog.count())) {
      await page.locator('[data-region="import"]').first().click();
      await settle(page);
      if (!keyboardWalked) {
        keyboardWalked = true;
        const walked = await walkKeyboard(page, '[data-region="import-dialog"]');
        check("Tab and Shift+Tab stay inside the import dialog while it is open", stayedInside(walked), JSON.stringify(walked));
      }
    }
    const both = dialog.locator(".cv-import-head .cv-link-btn");
    if (await both.count()) {
      await both.click();
      await settle(page);
    }
    await dialog.locator(`[data-source="${IMPORTS[name]}"]`).click();
    await settle(page);
    return;
  }
  if (await dialog.count()) {
    await dialog.locator(".cv-import-close").click();
    await settle(page);
  }
  if (name === "Racks") {
    await page.locator(".cv-nav-item", { hasText: /^Racks$/ }).click();
    await settle(page);
    return;
  }
  if (await page.locator(".cv-tools").count()) {
    await page.locator(".cv-tools .cv-crumb-home").first().click();
    await settle(page);
  }
  await page.locator(".cv-panel .cv-tabs button", { hasText: name === "Compare" ? "Compare runs" : name }).first().click();
};
const tab = openTab;
// Whichever of the two is in front: the screen when it is open, the panel
// otherwise. The screen is rendered before the workspace, so `.first()` picks
// it while it is there.
const panel = page.locator(".cv-import-body, .cv-tools .cv-screen-body, .cv-panel").first();
const exported = () => st(() => window.__exports);
const clearExports = () => st(() => { window.__exports = []; });

// ------------------------------------------------------ SNMP walks
await tab("Discover devices");
await settle(page);
await panel.getByLabel("Open SNMP walk files").setInputFiles([{ name: "access-sw7.txt", mimeType: "text/plain", buffer: Buffer.from("SNMPv2-MIB::sysName.0 = STRING: ACCESS-SW7\n") }]);
await settle(page);
const walkCall = (await calls("read_snmp_walk"))[0];
check("a saved walk is read by the backend as text", walkCall?.args.text.includes("sysName"), JSON.stringify(walkCall?.args));
check("its device and the neighbour it reports land in the table", (await panel.locator("tr", { hasText: "ACCESS-SW7" }).count()) === 1 && (await panel.locator("tr", { hasText: "EDGE-SW2" }).count()) === 1);
check("and what the walk could not use is said", /12 rows named by MIBs this does not read/.test(await panel.locator(".cv-discover-problem").textContent()));
await panel.locator("button", { hasText: /^Add \d+/ }).click();
await settle(page);
await panel.locator("button", { hasText: /^Apply \d+ change/ }).click();
await settle(page);
const walked = await nodeByLabel("ACCESS-SW7");
check("and reviewed onto the diagram like a crawl", walked && walked.data.serial === "FOC0000X0BB", JSON.stringify(walked?.data));

// ------------------------------------------------------- Nmap XML
await tab("Ping sweep");
await settle(page);
await panel.getByLabel("Open an Nmap XML report").setInputFiles([{ name: "scan.xml", mimeType: "text/xml", buffer: Buffer.from("<nmaprun/>") }]);
await settle(page);
check("an Nmap report fills the sweep's rows", (await panel.locator("tr", { hasText: "192.0.2.9" }).count()) === 1 && /2 hosts up in scan\.xml \(of 10 scanned\)/.test(await panel.textContent()), (await panel.textContent()).slice(0, 300));
{
  const steps = () => st(() => window.__cvStore.getState().past.length);
  const before = await steps();
  await panel.locator("button", { hasText: /^Add 2 to diagram/ }).click();
  await settle(page);
  check("the hosts of a sweep, or of an Nmap report, are added in one step to undo", (await steps()) === before + 1, `${(await steps()) - before} step(s)`);
}
const nas = (await allNodes()).find((n) => n.data.addresses?.[0]?.address === "192.0.2.5");
check("and its hosts are added as a sweep's would be", nas && /nas1/.test(nas.data.label + (nas.data.hostname ?? "")), JSON.stringify(nas?.data));

// ------------------------------------------------ one import, one step
// Every import is one step to undo, whatever it brings: `imported` presses
// the button that adds it and holds the page to that, there and back.
const allPages = () => st(() => { const { doc } = window.__cvStore.getState(); return JSON.stringify([doc.probes.length, ...doc.pages.map((p) => [p.name, p.nodes.length, p.edges.length])]); });
const imported = async (what, button) => {
  const was = await allPages();
  const before = await st(() => window.__cvStore.getState().past.length);
  await button.click();
  await settle(page);
  const now = await allPages();
  check(`${what} is one step to undo`, now !== was && (await st(() => window.__cvStore.getState().past.length)) === before + 1, `${was} then ${now}, ${await st(() => window.__cvStore.getState().past.length) - before} step(s)`);
  await st(() => window.__cvStore.getState().undo());
  await settle(page);
  check("…and one Undo takes all of it back", (await allPages()) === was, `${was} then ${await allPages()}`);
  await st(() => window.__cvStore.getState().redo());
  await settle(page);
  check("…and one Redo brings all of it again", (await allPages()) === now, `${now} then ${await allPages()}`);
};

// ------------------------------------------------ spreadsheet mapping
await tab("From a file");
await settle(page);
await st(() => { window.__picked = "/home/user/inventory.xlsx"; });
await panel.locator("button", { hasText: "Choose a file" }).click();
await settle(page);
const mapper = panel.locator(".cv-import-map");
check("a workbook opens on its first sheet with rows", (await mapper.getByLabel("Column for Name").count()) === 1 || (await panel.locator("select").first().count()) === 1);
await mapper.locator("select").first().selectOption({ label: "Devices" });
await settle(page);
check("the title line above the table is passed over", (await mapper.locator('input[type="number"]').inputValue()) === "2");
check("columns are matched from their own names", (await mapper.getByLabel("Column for Name").inputValue()) === "0" && (await mapper.getByLabel("Column for Address").inputValue()) === "1" && (await mapper.getByLabel("Column for Rack").inputValue()) === "4");
await mapper.getByLabel("Column for Address").selectOption({ label: "Backup IP" });
await settle(page);
check("and a guess can be changed before anything is added", (await panel.locator("td", { hasText: "198.51.100.61" }).count()) === 1);
await panel.locator("button", { hasText: /^Add 2 to diagram/ }).click();
await settle(page);
const xl = await nodeByLabel("XL-SW1");
check("the rows arrive with the mapped fields", xl?.data.addresses?.[0]?.address === "198.51.100.61" && xl.data.site === "Lab" && xl.data.rack === "R02", JSON.stringify(xl?.data));

// ------------------------------------------- an inventory kept by site
await st(() => { window.__picked = "/home/user/by-site.xlsx"; });
await panel.locator("button", { hasText: "Choose a file" }).click();
await settle(page);
check("top rack unit, height and the device it connects to are matched from their headers",
  (await mapper.getByLabel("Column for Top rack unit").inputValue()) === "3" && (await mapper.getByLabel("Column for Height (U)").inputValue()) === "4" &&
    (await mapper.getByLabel("Column for Connects to").inputValue()) === "5");
check("the heading rows and the links to come are said before anything is added",
  /2 heading rows \("North hall", …\)/.test(await panel.textContent()) && /2 rows name a device they connect to/.test(await panel.textContent()), (await panel.textContent()).slice(0, 400));
{
  const edgesBefore = await st(() => window.__cvStore.getState().doc.pages.flatMap((pg) => pg.edges).length);
  await imported("a sheet of devices, their links and their sites' frames", panel.locator("button", { hasText: /^Add 3 to diagram/ }));
  const core = await nodeByLabel("BS-CORE-1");
  const acc1 = await nodeByLabel("BS-ACC-1");
  const acc2 = await nodeByLabel("BS-ACC-2");
  check("each device takes the heading above it as its site", core?.data.site === "North hall" && acc1?.data.site === "North hall" && acc2?.data.site === "South hall",
    JSON.stringify([core?.data.site, acc1?.data.site, acc2?.data.site]));
  check("a 2U device with its top at 20 starts at 19, and a 1U one at 18 stays there", core?.data.rackU === 19 && core.data.rackUnits === 2 && acc1?.data.rackU === 18,
    JSON.stringify([core?.data.rackU, core?.data.rackUnits, acc1?.data.rackU]));
  check("a top unit with no height in the sheet uses the device's own height", acc2?.data.rackU === 12 - (acc2.data.rackUnits ?? 1) + 1, JSON.stringify([acc2?.data.rackU, acc2?.data.rackUnits]));
  const edges = await st(() => window.__cvStore.getState().doc.pages.flatMap((pg) => pg.edges));
  const linked = (a, b) => edges.some((e) => (e.source === a && e.target === b) || (e.source === b && e.target === a));
  check("the connects-to column becomes links", edges.length === edgesBefore + 2 && linked(acc1.id, core.id) && linked(acc2.id, core.id));
  const zones = (await allNodes()).filter((n) => n.data.deviceType === "zone" && ["North hall", "South hall"].includes(n.data.label));
  const inside = (z, n) => z.position.x < n.position.x && z.position.y < n.position.y && z.position.x + z.width > n.position.x + (n.width ?? 0) && z.position.y + z.height > n.position.y + (n.height ?? 0);
  const north = zones.find((z) => z.data.label === "North hall");
  const south = zones.find((z) => z.data.label === "South hall");
  check("each site gets a titled frame round its own devices and no one else's",
    zones.length === 2 && inside(north, core) && inside(north, acc1) && !inside(north, acc2) && inside(south, acc2) && !inside(south, core),
    JSON.stringify(zones.map((z) => [z.data.label, z.position, z.width, z.height])));
  check("and the frames do not overlap", north && south && (north.position.y + north.height <= south.position.y || south.position.y + south.height <= north.position.y));
  check("the result says so", /Added 3 devices in 2 sites.*Added 2 links/.test(await panel.textContent()), (await panel.textContent()).slice(0, 300));
}

// ------------------------------------------- a file of links
await st(() => { window.__picked = "/home/user/links.xlsx"; });
await panel.locator("button", { hasText: "Choose a file" }).click();
await settle(page);
check("a sheet of two device names a row is read as links", (await mapper.getByLabel("Column for Source device").inputValue()) === "0" && (await mapper.getByLabel("Column for Target device").inputValue()) === "1");
{
  const preview = await panel.locator("table tbody tr").evaluateAll((trs) => trs.map((tr) => ({
    lines: Math.max(...[...tr.querySelectorAll("td")].slice(0, 2).map((td) => { const r = document.createRange(); r.selectNodeContents(td); return r.getClientRects().length; })),
    rule: tr.lastElementChild.textContent,
  })));
  check("each name in the preview stands on one line", preview.length === 7 && preview.every((r) => r.lines === 1), JSON.stringify(preview));
  check("and the rule is in words", preview.every((r) => r.rule === "Both ends up"), JSON.stringify(preview));
  const edgesBefore = await st(() => window.__cvStore.getState().doc.pages.flatMap((pg) => pg.edges).length);
  await panel.locator("button", { hasText: /^Add 7 to diagram/ }).click();
  await settle(page);
  const edgesAfter = await st(() => window.__cvStore.getState().doc.pages.flatMap((pg) => pg.edges).length);
  const said = (await panel.locator('p[role="status"]').innerText()).trim();
  check("the link between two drawn devices is added", edgesAfter === edgesBefore + 1, `${edgesBefore} then ${edgesAfter}`);
  check("what it says adds up to the rows read: one added, six left out",
    said === 'Added 1 link. 6 rows left out: no device on the diagram is called "GONE-1", "GONE-2", "GONE-3" or one of 2 other names.', said);
}

// ------------------------------------------- a long inventory
await st(() => { window.__picked = "/home/user/long.xlsx"; });
await panel.locator("button", { hasText: "Choose a file" }).click();
await settle(page);
await imported("a sheet of sixty devices", panel.locator("button", { hasText: /^Add 60 to diagram/ }));
{
  const placed = (await allNodes()).filter((n) => /^LONG-SW-/.test(n.data.label));
  const xs = placed.map((n) => n.position.x);
  const ys = placed.map((n) => n.position.y);
  const wide = Math.max(...xs) - Math.min(...xs) + 76;
  const tall = Math.max(...ys) - Math.min(...ys) + 76;
  check("sixty devices from a sheet are all put down, each in a place of its own", placed.length === 60 && new Set(placed.map((n) => `${n.position.x},${n.position.y}`)).size === 60, `${placed.length}`);
  check("in a block about as wide as a page is, not a strip six across", new Set(xs).size > 6 && wide > tall && wide < tall * 2.5, `${new Set(xs).size} columns, ${wide} by ${tall}`);
  check("under what was already on the page", Math.min(...ys) > Math.max(...(await allNodes()).filter((n) => !/^LONG-SW-/.test(n.data.label) && n.data.deviceType !== "zone").map((n) => n.position.y)));
}

// ------------------------------------------------------------ NetBox
await st(() => { window.__picked = "/home/user/netbox.json"; });
await panel.locator("button", { hasText: "Choose a file" }).click();
await settle(page);
check("a NetBox export is previewed as devices and cables", /2 devices and 1 cable from NetBox/.test(await panel.textContent()));
await imported("a NetBox export's devices and cables", panel.locator("button", { hasText: /^Add 3 to diagram/ }));
const nb = await nodeByLabel("NB-CORE1");
check("with role, site, rack and position", nb?.data.deviceType === "core-switch" && nb.data.rack === "R01" && nb.data.rackU === 40 && nb.data.serial === "NB0001", JSON.stringify(nb?.data));
const nbEdge = await st(() => window.__cvStore.getState().doc.pages[0].edges.find((e) => e.data?.sourcePortLabel === "Te1/0/1"));
check("and the cable between them", nbEdge?.data.targetPortLabel === "port1", JSON.stringify(nbEdge));

// ------------------------------------------------ a drawing
await tab("From a drawing");
await settle(page);
await st(() => { window.__picked = "/home/user/network.drawio"; });
await panel.locator("button", { hasText: "Choose a drawing" }).click();
await settle(page);
check("a draw.io drawing is read by its own reader", (await calls("import_drawio")).length === 1 && (await calls("import_visio")).length === 0);
check("and previewed with what it left out", /not joined to two shapes/.test(await panel.textContent()));
{
  const kinds = await panel.locator(".cv-import-table select").first().locator("option").allTextContents();
  check("the kinds are offered in the palette's words", ["Core switch", "Load balancer", "VM host", "IP phone"].every((k) => kinds.includes(k)) && !kinds.some((k) => /^[a-z0-9]+(-[a-z0-9]+)+$/.test(k)), kinds.join(" | "));
}
await imported("a drawing, every page of it", panel.locator("button", { hasText: "Add to diagram" }));
const drawn = await nodeByLabel("DRAWN-RTR");
check("a drawn label keeps its formatting", drawn?.data.labelStyle?.bold === true && drawn.data.labelStyle.color === "#ff0000" && drawn.data.labelStyle.size === 16, JSON.stringify(drawn?.data.labelStyle));
const drawnEdge = await st(() => window.__cvStore.getState().doc.pages.flatMap((pg) => pg.edges).find((e) => e.data?.sourcePortLabel === "Gi0/0" && e.data?.targetPortLabel === "Gi1/0/1"));
check("and a routed line keeps its bend", drawnEdge?.data.waypoints?.length === 1 && drawnEdge.data.pathType === "step", JSON.stringify(drawnEdge?.data));

check("and its two ports once, at its ends, not again at its middle", drawnEdge?.data.label === "", JSON.stringify(drawnEdge?.data.label));

// ------------------------------------------------------------- exports
await st(() => window.__cvStore.getState().setActivePage?.("p1"));
await settle(page);
const menu = page.locator(".cv-dropdown").filter({ has: page.locator("summary", { hasText: "Export" }) });
const exportButton = async (name) => {
  await menu.locator("summary").click();
  await settle(page);
  await menu.locator("button", { hasText: name }).first().click();
  await settle(page);
};
await menu.locator("summary").click();
await settle(page);
const pagesCount = await st(() => window.__cvStore.getState().doc.pages.length);
await menu.getByLabel("Pages to export").selectOption("all");
await menu.locator("summary").click();

await clearExports();
await exportButton("Diagram for draw.io");
const drawio = (await exported())[0]?.text ?? "";
check("draw.io gets every page in one file", (drawio.match(/<diagram /g) ?? []).length === pagesCount && drawio.includes('name="Branch"'), drawio.slice(0, 200));
check("with links glued, their bends and ports kept", /source="a" target="b" edge="1"/.test(drawio) && drawio.includes('<mxPoint x="40" y="150"/>') && drawio.includes("Gi0/1 &lt;&gt; Gi0/0"));

await exportButton("Diagram for Visio");
const vsdx = (await calls("diagram_vsdx")).at(-1)?.args.drawing;
const vsdxLink = vsdx?.pages?.[0]?.links?.[0];
// The bends were drawn as a run across at one height; it is sent as the
// corners the screen draws, with the two points the link meets its devices at.
check("Visio gets every page, each link through the corners it is drawn with",
  vsdx?.pages.length === pagesCount && vsdxLink?.points.length >= 2 && vsdxLink.points.some((p, i) => i > 0 && p[1] === vsdxLink.points[i - 1][1] && p[0] !== vsdxLink.points[i - 1][0])
    && vsdxLink.route === "step" && vsdxLink.sourcePoint?.length === 2 && vsdxLink.targetPoint?.length === 2, JSON.stringify(vsdxLink));
check("with the ports as a pair", vsdxLink?.sourcePort === "Gi0/1" && vsdxLink.targetPort === "Gi0/0", JSON.stringify(vsdxLink));
const vsdxCore = vsdx?.pages?.[0]?.shapes?.find((sh) => sh.id === "a");
check("devices keep their type, the address under the name and their Shape Data",
  vsdxCore?.deviceType === "access-switch" && vsdxCore.caption?.[0] === "192.0.2.10" && vsdxCore.data?.some((r) => r.value === "FOC0000X0AA"), JSON.stringify(vsdxCore));
const vsdxArt = vsdx?.pages?.[0]?.shapes?.find((sh) => sh.id === "b");
check("each type's glyph goes once, and imported artwork as a picture its device names",
  vsdx?.glyphs?.filter((g) => g.deviceType === "access-switch").length === 1 && vsdx.glyphs.every((g) => g.svg.startsWith("<svg"))
    && vsdx.images?.length === 1 && vsdx.images[0].dataUrl.startsWith("data:image/") && vsdxArt?.image === vsdx.images[0].id && vsdxCore?.icon?.length === 4,
  JSON.stringify({ glyphs: vsdx?.glyphs?.map((g) => g.deviceType), images: vsdx?.images?.length, art: vsdxArt }));
const statusLine = () => st(() => window.__cvStore.getState().statusMessage ?? "");
check("the status line says the file holds imported artwork", /^Saved .*diagram\.vsdx — it includes artwork from imported stencils/.test(await statusLine()), await statusLine());
await menu.locator("summary").click();
await settle(page);
await menu.getByLabel(/Vendor-safe export/).check();
await menu.locator("summary").click();
await exportButton("Diagram for Visio");
check("vendor-safe: no warning, as nothing imported is in it", /^Saved .*diagram\.vsdx$/.test(await statusLine()), await statusLine());
const safeVsdx = (await calls("diagram_vsdx")).at(-1)?.args.drawing;
check("vendor-safe: no picture is sent, and the device has its glyph instead",
  safeVsdx?.images?.length === 0 && safeVsdx.pages[0].shapes.every((sh) => !sh.image) && JSON.stringify(safeVsdx).indexOf("data:image") === -1,
  JSON.stringify(safeVsdx?.images));
await menu.locator("summary").click();
await settle(page);
await menu.getByLabel(/Vendor-safe export/).uncheck();
await menu.locator("summary").click();

// "This page": the tables and the package narrow to the open page, not
// only the drawings.
await menu.locator("summary").click();
await settle(page);
await menu.getByLabel("Pages to export").selectOption("page");
await menu.locator("summary").click();
await clearExports();
await exportButton("Devices and links as CSV");
const onePageDevices = (await exported()).map((e) => e.text).join("\n");
check("This page: the devices CSV lists the open page's devices only", onePageDevices.includes("CORE-SW1") && !onePageDevices.includes("BR-SW1"), onePageDevices.slice(0, 160));
await clearExports();
// The package is of what is on the screen. It used to be read back from
// what was last saved with nothing saved first, so an edit made a moment
// before, still waiting for the autosave, was not in the file.
await st(() => {
  const s = window.__cvStore.getState();
  s.updateNodeData(s.doc.pages[0].nodes[0].id, { notes: "an edit made a moment ago" });
  window.__cvStore.setState({ dirty: true });
});
const callsBeforePackage = (await st(() => window.__calls.length));
await exportButton("Project package (.corelens)");
{
  const since = (await st((from) => window.__calls.slice(from).map((c) => c.cmd), callsBeforePackage));
  const saved = since.indexOf("save_project"), read = since.indexOf("load_project");
  check("a project package is saved before it is read back, so it holds what is on the screen",
    saved !== -1 && (read === -1 || saved < read), JSON.stringify(since.filter((c) => /project|export/.test(c))));
}
const onePageText = (await exported())[0]?.text ?? "";
const onePage = onePageText ? JSON.parse(onePageText) : null;
const onCore = new Set([...(onePage?.document?.pages?.[0]?.nodes ?? []).map((n) => n.id), ...(onePage?.document?.pages?.[0]?.edges ?? []).map((e) => e.id)]);
check("and a package exported with This page is a one-page project, with that page's probes only",
  onePage?.document?.pages?.length === 1 && onePage.document.pages[0].name === "Core" && onePage.document.activePageId === "p1" && onePage.document.probes.length > 0 && onePage.document.probes.every((p) => onCore.has(p.objectId)),
  JSON.stringify({ pages: onePage?.document?.pages?.map((p) => p.name), probes: onePage?.document?.probes?.length }));
await menu.locator("summary").click();
await settle(page);
await menu.getByLabel("Pages to export").selectOption("all");
await menu.locator("summary").click();

await exportButton("Diagram as PDF");
const pdf = (await calls("diagram_pdf_pages")).at(-1)?.args.svgs;
check("a PDF of every page is one document of pages", pdf?.length === pagesCount && pdf.every((s) => s.includes("<svg")));

// SVG and PNG of every page: one folder asked for once, every page's file
// written into it with no dialog of its own, and one line at the end. Each
// page used to bring a save dialog, and each file's line replaced the last.
{
  const everyPage = async (button) => {
    await clearExports();
    const folders = (await calls("pick_export_folder")).length;
    const targets = (await calls("pick_export_target")).length;
    await exportButton(button);
    await page.waitForFunction((want) => window.__exports.length >= want, pagesCount, { timeout: 15000 }).catch(() => {});
    await settle(page);
    return {
      folders: (await calls("pick_export_folder")).length - folders,
      targets: (await calls("pick_export_target")).slice(targets).map((c) => c.args),
      files: await exported(),
      said: await statusLine(),
    };
  };
  const svgs = await everyPage("Diagram as SVG");
  check("an SVG of every page asks for a folder once and writes a file a page into it",
    svgs.folders === 1 && svgs.targets.length === pagesCount && svgs.targets.every((a) => a.folder === "/tmp/picked" && /\.svg$/.test(a.filename))
      && new Set(svgs.targets.map((a) => a.filename)).size === pagesCount && svgs.files.length === pagesCount && svgs.files.every((f) => f.text.includes("<svg")),
    JSON.stringify({ folders: svgs.folders, targets: svgs.targets }));
  check("and says how many files went where, in one line", new RegExp(`^Saved ${pagesCount} files in /tmp/picked`).test(svgs.said), svgs.said);
  check("the folder is chosen without a token left behind for it", (await calls("pick_export_folder")).at(-1)?.args.onlyPath === true, JSON.stringify((await calls("pick_export_folder")).at(-1)?.args));

  const pngs = await everyPage("Diagram as PNG");
  check("a PNG of every page does the same, and each file is a picture",
    pngs.folders === 1 && pngs.targets.length === pagesCount && pngs.targets.every((a) => a.folder === "/tmp/picked" && /\.png$/.test(a.filename))
      && pngs.files.length === pagesCount && pngs.files.every((f) => f.text.slice(1, 4) === "PNG"),
    JSON.stringify({ folders: pngs.folders, targets: pngs.targets, heads: pngs.files.map((f) => f.text.slice(1, 4)) }));
  check("with its one line", new RegExp(`^Saved ${pagesCount} files in /tmp/picked`).test(pngs.said) && !/usual scale|Not written/.test(pngs.said), pngs.said);

  // A file that cannot be written stops the export, and the line still
  // says what was written before it, what was not, and why, with the
  // folder to show.
  await st(() => { window.__failSaveAfter = 1; });
  const full = await everyPage("Diagram as SVG");
  await st(() => { window.__failSaveAfter = undefined; });
  const shown = await st(() => window.__cvStore.getState().statusWritten?.path ?? null);
  check("a write that fails part way says the files already written and the pages not written",
    full.files.length === 1 && full.targets.length === 2
      && /^Saved 1 file in \/tmp\/picked/.test(full.said) && /Not written: /.test(full.said) && /No space left on the disk/.test(full.said)
      && full.said.split("Not written: ")[1].split(". ")[0].split(", ").length === pagesCount - 1,
    full.said);
  check("and offers the folder of the one written", shown === `/tmp/picked/${full.targets[0]?.filename}`, String(shown));

  // A page far wider than a canvas can be at twice its size: the picture is
  // drawn at the scale that fits and the line says which, and the file is
  // still a picture. Long and thin, so the drawing itself stays small.
  const docBefore = await st(() => {
    const s = window.__cvStore.getState();
    window.__docBeforeWide = s.doc;
    const pages = s.doc.pages.map((pg) => (pg.id === "p1" ? { ...pg, nodes: pg.nodes.map((n) => (n.id === "b" ? { ...n, position: { x: 20000, y: n.position.y } } : n)) } : pg));
    window.__cvStore.setState({ doc: { ...s.doc, pages } });
    return true;
  });
  await settle(page);
  const wide = await everyPage("Diagram as PNG");
  check("a page too wide for twice its size is drawn at a lower scale, and the line says so",
    docBefore && wide.files.length === pagesCount && wide.files.every((f) => f.text.slice(1, 4) === "PNG") && /^Saved \d+ files in \/tmp\/picked.*\. 1 page was drawn below its usual scale/.test(wide.said), wide.said);
  await menu.locator("summary").click();
  await settle(page);
  await menu.getByLabel("Pages to export").selectOption("page");
  await menu.locator("summary").click();
  await clearExports();
  await exportButton("Diagram as PNG");
  await page.waitForFunction(() => window.__exports.length >= 1, null, { timeout: 15000 }).catch(() => {});
  await settle(page);
  check("one page alone says the scale its file was drawn at",
    /^Drawn at 0\.\d+ times the page’s size, not 2, .* Saved .*\.png/.test(await statusLine()) && (await exported())[0]?.text.slice(1, 4) === "PNG", await statusLine());
  await st(() => { window.__cvStore.setState({ doc: window.__docBeforeWide }); });
  await menu.locator("summary").click();
  await settle(page);
  await menu.getByLabel("Pages to export").selectOption("all");
  await menu.locator("summary").click();
  await settle(page);
}

await clearExports();
await exportButton("Ports as CSV");
await exportButton("VLANs as CSV");
await exportButton("Probe results as CSV");
const csvs = await exported();
check("ports, VLANs and probe results come out as CSV", csvs.length === 3 && csvs[0].text.includes("CORE-SW1,Core,Gi0/1") && csvs[1].text.includes("10,STAFF,CORE-SW1") && csvs[2].text.includes("CORE-SW1,Ping,icmp,192.0.2.10"), JSON.stringify(csvs.map((c) => c.text.slice(0, 120))));

await clearExports();
await exportButton("Device details for as-builts (CSV)");
const asBuilt = (await exported())[0];
const asBuiltRows = (asBuilt?.text ?? "").trim().split("\n");
check("device details for an as-built come out as one row per device",
  asBuiltRows[0]?.startsWith("Device,Hostname,Type,Role,Vendor,Model,Serial number") && asBuiltRows.some((r) => r.startsWith("CORE-SW1,")) && asBuiltRows.filter((r) => r.startsWith("CORE-SW1,")).length === 1,
  JSON.stringify({ name: asBuilt?.name, head: asBuiltRows.slice(0, 2) }));

await clearExports();
await exportButton("As-built workbook (Excel)");
const workbook = (await exported())[0];
check("the as-built workbook comes out as one Excel file with a tab per table",
  (await calls("pick_export_target")).some((c) => /-as-built\.xlsx$/.test(c.args?.filename ?? "")) && workbook?.text.startsWith("PK") &&
    ["Devices", "Links", "Ports", "VLANs", "Addresses"].every((n) => workbook.text.includes(`<sheet name="${n}"`)) && workbook.text.includes(">CORE-SW1<"),
  JSON.stringify({ asked: (await calls("pick_export_target")).map((c) => c.args?.filename).slice(-2), head: workbook?.text.slice(0, 4) }));

await clearExports();
await exportButton("Validation report (Markdown)");
const md = (await exported())[0]?.text ?? "";
check("the report carries each page's drawing", (md.match(/!\[[^\]]*\]\(data:image\/svg\+xml;base64,/g) ?? []).length === pagesCount && md.includes("### Branch"));

await clearExports();
await exportButton("Interactive HTML page");
const html = (await exported())[0]?.text ?? "";
check("the HTML page is one self-contained file", html.startsWith("<!doctype html>") && (html.match(/role="tab"/g) ?? []).length === pagesCount && !/(src|href)="https?:/.test(html));
const viewer = await browser.newPage({ viewport: { width: 1200, height: 800 } });
const offline = [];
viewer.on("request", (r) => { if (!r.url().startsWith("data:") && !r.url().startsWith("about:")) offline.push(r.url()); });
viewer.on("pageerror", (e) => console.log("HTML PAGE EXCEPTION:", String(e).slice(0, 300)));
await viewer.setContent(html, { waitUntil: "load" });
await settle(viewer);
const box = await viewer.locator('.stage:not([hidden]) [data-node="a"]').boundingBox();
await viewer.mouse.click(box.x + box.width / 2, box.y + box.height / 2);
await settle(viewer);
if (process.env.SHOT) await viewer.screenshot({ path: process.env.SHOT });
check("and a click on a device opens its details", (await viewer.locator("#details h2").textContent()) === "CORE-SW1" && /FOC0000X0AA/.test(await viewer.locator("#details").textContent()));
await viewer.locator("#search").fill("198.51.100.2");
await settle(viewer);
await viewer.locator("#results button", { hasText: "BR-SW1" }).click();
await settle(viewer);
check("search finds a device on another page and goes to it", (await viewer.locator('[role=tab][aria-selected="true"]').textContent()) === "Branch" && (await viewer.locator("#details h2").textContent()) === "BR-SW1");
check("nothing is fetched from anywhere", offline.length === 0, offline.join(", "));
await viewer.close();

await st(() => window.__cvStore.getState().setSettings({ exportFolder: "/home/user/exports" }));
await exportButton("Project as a folder");
// The folder goes to Rust's picker; the write names only the token it gave.
const pickedFolder = (await calls("pick_export_folder")).at(-1)?.args;
const folder = (await calls("save_project_folder")).at(-1)?.args;
check("a project saves as a folder of JSON and YAML", pickedFolder?.folder === "/home/user/exports" && typeof folder?.token === "string" && folder.token.startsWith("f-") && !("folder" in folder) && folder.name === "import-lab" && folder.json.startsWith("{") && folder.yaml.startsWith("# A readable copy") && !folder.json.includes('"vault"'), JSON.stringify(folder && { ...folder, json: folder.json.slice(0, 40), yaml: folder.yaml.slice(0, 60) }));

// ------------------------------------------- the page's own links, read back
// What "Devices and links as CSV" writes, a spreadsheet import reads. A link
// to a shape drawn about the diagram, a cloud here, is a link of the page:
// it is in the file, and it comes back from it. A section of the cloud's
// name round them both does not take its end.
{
  await st(() => {
    const s = window.__cvStore.getState();
    s.addPage("Uplink");
    const at = (id, label, deviceType, x, y, w, h) => ({ id, type: "device", position: { x, y }, width: w, height: h, data: { label, deviceType, tags: [], addresses: [], locked: false, maintenance: false, showDetails: false } });
    s.addNode(at("up-zone", "Internet", "zone", -80, -80, 700, 300));
    s.addNode(at("up-rtr", "UP-RTR-1", "router", 0, 0, 76, 76));
    s.addNode(at("up-cloud", "Internet", "cloud", 360, 0, 160, 100));
    s.addEdge({ id: "up-link", source: "up-rtr", target: "up-cloud", type: "live", data: { sourcePortLabel: "Gi0/0/1", targetPortLabel: "", label: "Uplink", enabled: true, maintenance: false, healthRule: { type: "manual", manualStatus: "unknown" } } });
  });
  await settle(page);
  await menu.locator("summary").click();
  await settle(page);
  await menu.getByLabel("Pages to export").selectOption("page");
  await menu.locator("summary").click();
  await clearExports();
  await exportButton("Devices and links as CSV");
  const written = (await exported()).find((e) => /^\uFEFF?Source name,Target name,/.test(e.text));
  check("the links CSV of a page writes a link that ends on a shape", /^UP-RTR-1,Internet,Gi0\/0\/1,,Uplink,/m.test(written?.text ?? ""), written?.text);
  await menu.locator("summary").click();
  await settle(page);
  await menu.getByLabel("Pages to export").selectOption("all");
  await menu.locator("summary").click();
  // The link gone from the page, the file is what has it.
  await st((text) => {
    window.__files = { "/home/user/uplink-links.csv": text };
    window.__picked = "/home/user/uplink-links.csv";
    window.__cvStore.getState().onEdgesChange([{ type: "remove", id: "up-link" }]);
  }, written?.text ?? "");
  await settle(page);
  await tab("From a file");
  await settle(page);
  await panel.locator("button", { hasText: "Choose a file" }).click();
  await settle(page);
  check("the file the export wrote is read as links", (await mapper.getByLabel("Column for Source device").inputValue()) === "0" && (await mapper.getByLabel("Column for Target device").inputValue()) === "1");
  await panel.locator("button", { hasText: /^Add 1 to diagram/ }).click();
  await settle(page);
  const said = (await panel.locator('p[role="status"]').innerText()).trim();
  const back = await st(() => { const s = window.__cvStore.getState(); return s.doc.pages.find((pg) => pg.id === s.doc.activePageId).edges.map((e) => ({ source: e.source, target: e.target, port: e.data.sourcePortLabel, label: e.data.label })); });
  check("read back, the link to the shape is added again", said === "Added 1 link.", said);
  check("…between the router and the cloud, with its port and its label", JSON.stringify(back) === JSON.stringify([{ source: "up-rtr", target: "up-cloud", port: "Gi0/0/1", label: "Uplink" }]), JSON.stringify(back));
}

await browser.close();
console.log(failures ? `\n${failures} check(s) failed` : "\nall checks passed");
process.exit(failures ? 1 : 0);
