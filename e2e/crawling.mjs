// What a crawl reads and how it is run, driven through the real app with the
// Tauri bridge stubbed (Phase 2): ports, VLANs, spanning tree, routes and
// uptime on the device; seeds from a list or a CSV; how
// many at once, per-device limits and retries; the live crawl table,
// a dry run that sends nothing, crawl profiles, findings, layer-3 links on the Logical view, reviewing a crawl's changes
// and events that arrive under
// their own kind; saved credentials bound to a
// device, a subnet or a vendor, sent as vault ids only.
// Invented names, documentation addresses.
//
//     npm run dev            # in another terminal
//     node e2e/crawling.mjs
import { chromium, settle, until } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

export const crawlResult = {
  devices: [
    {
      hostname: "CORE-SW1", serial: null, address: "192.0.2.10",
      addresses: [{ ip: "192.0.2.10", interface: null, isManagement: true }],
      probeTarget: "192.0.2.10", class: "switch", platform: "WS-C2960CX-8PC-L", version: null, dnsName: "core-sw1.example.test",
      neighbors: [], hops: 0, reachedBy: "ssh", portChannels: [],
      // Two silent devices on their own ports, listed before they are drawn.
      attached: [
        { mac: "0000.5e00.5310", port: "Gi0/5", address: "192.0.2.40", vendor: "Example Printers", hostname: "PRN-1", class: null, vlan: "10", portPopulation: 1 },
        { mac: "0000.5e00.5311", port: "Gi0/6", address: "192.0.2.31", vendor: "Example Cameras", hostname: null, class: null, vlan: "20", portPopulation: 1 },
      ],
      uptimeSeconds: 5019180,
      routes: [
        { family: 4, prefix: "0.0.0.0/0", code: "S*", protocol: "static", nextHops: ["192.0.2.1"], interface: null, distance: 1, metric: 0 },
        { family: 4, prefix: "192.0.2.0/24", code: "C", protocol: "connected", nextHops: [], interface: "Vlan1", distance: null, metric: null },
      ],
      spanningTree: [
        { instance: "VLAN0001", vlan: 1, protocol: "rstp", rootBridge: "0000.5e00.5301", rootPriority: 32768, isRoot: false,
          rootPort: "GigabitEthernet0/1", bridgeAddress: "0000.5e00.5302",
          ports: [{ port: "Gi0/1", role: "Root", state: "FWD", cost: 4 }, { port: "Gi0/2", role: "Altn", state: "BLK", cost: 4 }] },
        { instance: "VLAN0010", vlan: 10, protocol: "rstp", rootBridge: "0000.5e00.5302", rootPriority: 32778, isRoot: true,
          rootPort: null, bridgeAddress: "0000.5e00.5302", ports: [] },
      ],
      vlans: [{ id: 1, name: "default", status: "active", ports: [] }, { id: 10, name: "STAFF", status: "active", ports: ["Gi0/3"] }],
      portVlans: [
        { port: "Gi0/1", mode: "trunk", vlan: 1, trunkVlans: [1, 10, 11, 12] },
        { port: "Gi0/3", mode: "access", vlan: 10, trunkVlans: [] },
      ],
      ports: [
        { port: "Gi0/1", description: "", status: "connected", vlan: "trunk", duplex: "a-full", speed: "1000", media: "" },
        { port: "Gi0/2", description: "", status: "connected", vlan: "trunk", duplex: "a-full", speed: "1000", media: "" },
        { port: "Gi0/3", description: "desk 12", status: "notconnect", vlan: "10", duplex: "auto", speed: "auto", media: "" },
      ],
    },
    {
      hostname: "EDGE-RTR1", serial: null, address: "192.0.2.1",
      addresses: [{ ip: "192.0.2.1", interface: null, isManagement: true }],
      probeTarget: "192.0.2.1", class: "router", platform: null, version: null,
      neighbors: [], hops: 1, reachedBy: "ssh", attached: [], portChannels: [],
      routes: [{ family: 4, prefix: "198.51.100.0/24", code: "S", protocol: "static", nextHops: ["192.0.2.10"], interface: null, distance: 1, metric: 0 }],
    },
  ],
  notVisited: [], failures: [], cancelled: false,
};

const project = {
  meta: { id: "crawling", name: "Crawling", createdAt: NOW, updatedAt: NOW },
  documentVersion: 1,
  document: { nodes: [], edges: [], probes: [], canvas: {} },
};

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1700, height: 1100 } });
// Every Export section open, as this harness drives exports in them.
await page.addInitScript(() => { window.__cvExportGroupsOpen = true; });
// Discover's form is four steps; the engine, a dry run, the SNMP walks
// and the engine's own view (the old Collect tab) are under Advanced, folded.
const advanced = async () => {
  const d = page.locator("details.cv-discover-advanced");
  if (!(await d.evaluate((el) => el.open))) { await d.locator("summary").click(); await settle(page); }
};
// A device's inspector is tabbed; the control a check wants is under
// its tab, and the choice holds across selections.
const inspectorTab = async (name) => {
  const tab = page.locator('.cv-inspector-tabs button[role="tab"]', { hasText: new RegExp(`^${name}$`) });
  if (await tab.count()) { await tab.click(); await settle(page); }
};
await page.addInitScript(({ p }) => {
  const listeners = {}, callbacks = {};
  let next = 1;
  window.__calls = [];
  // Every listener on the event, as Tauri delivers it — a panel's and the
  // store's both.
  window.__cvEmit = (event, payload) => {
    for (const id of listeners[event] ?? []) if (callbacks[id]) callbacks[id]({ event, id, payload });
  };
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__TAURI_INTERNALS__ = {
    transformCallback(cb) { const id = next++; callbacks[id] = cb; return id; },
    invoke(cmd, args) {
      if (cmd === "plugin:event|listen") { (listeners[args.event] ??= []).push(args.handler); return Promise.resolve(next++); }
      window.__calls.push({ cmd, args });
      const meta = { id: p.meta.id, name: p.meta.name, customer: "", site: "", ticket: "", engineer: "",
        description: "", created_at: p.meta.createdAt, updated_at: p.meta.updatedAt, archived: false };
      if (cmd === "list_projects") return Promise.resolve([meta]);
      // Like the backend: what was saved last is what a load returns.
      if (cmd === "save_project") { window.__saved = args.package; return Promise.resolve(null); }
      if (cmd === "load_project") return Promise.resolve(window.__saved ?? { meta, document_version: p.documentVersion, document: p.document });
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1", welcomeSeen: "1" });
      if (cmd === "start_crawl") return Promise.resolve(null);
      // The collector path.
      if (cmd === "start_collection") return Promise.resolve("col-9");
      if (cmd === "collection_topology") return Promise.resolve({ crawlRunId: "topo-col-9",
        // What the run did not visit, and why: the device limit cut it short.
        leftOut: { deviceLimit: 2, notFollowed: [
          { address: "192.0.2.31", reason: "the limit of 2 devices was reached" },
          { address: "192.0.2.40", reason: "more than 4 hop(s) from a seed" },
          { address: "192.0.2.41", reason: "more than 4 hop(s) from a seed" },
        ] },
        notVisited: [], graph: { nodes: [], links: [], l3: [], overlays: [], endpoints: [], findings: [] }, devices: [
        { hostname: "SW-COLLECTED", address: "192.0.2.10", addresses: [{ ip: "192.0.2.10", interface: null, isManagement: true }], probeTarget: "192.0.2.10", class: "switch", platform: null, serial: null, version: null, neighbors: [], hops: 0, reachedBy: "ssh", attached: [], portChannels: [], defaultNextHop: null, stack: null, routes: [], dnsName: null, evidence: {} },
      ] });
      if (cmd === "vault_status") return Promise.resolve({ exists: true, unlocked: true, credentials: 2, minimumPassphrase: 12 });
      if (cmd === "list_credentials") return Promise.resolve([
        { id: "cred-core", label: "Core login", kind: "ssh", username: "reader", detail: "", hasSecondSecret: false },
        { id: "cred-snmp", label: "Read-only SNMP", kind: "snmp", username: "", detail: "", hasSecondSecret: false },
        { id: "cred-api", label: "Firewall API", kind: "api", username: "", detail: "13443", hasSecondSecret: false },
      ]);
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

const lastCall = (cmd) => page.evaluate((cmd) => window.__calls.filter((c) => c.cmd === cmd).at(-1)?.args, cmd);

// A device already drawn, to bind a credential to.
await page.evaluate(() => {
  const s = window.__cvStore.getState();
  s.addNode({ id: "drawn-core", type: "device", position: { x: 0, y: 0 }, width: 76, height: 76,
    data: { label: "EDGE-FW", deviceType: "firewall", tags: [], locked: false, maintenance: false, showDetails: true,
      hostname: "EDGE-FW", addresses: [{ id: "a1", label: "Management", address: "192.0.2.1", isPrimary: true }] } });
  s.select("drawn-core", null);
});
await settle(page);
await inspectorTab("Identity");
const snmpFor = page.getByLabel("Saved SNMP credential for this device");
check("a device's inspector offers the vault's saved credentials", (await snmpFor.locator("option").allTextContents()).join("|") === "None|Read-only SNMP");
await snmpFor.selectOption("cred-snmp");
check("and keeps only the id", await page.evaluate(() =>
  window.__cvStore.getState().doc.pages[0].nodes.find((n) => n.id === "drawn-core").data.snmpCredentialId === "cred-snmp"));

await page.locator("button", { hasText: "Discover devices" }).first().click();
await settle(page);
// The collector is the default, and the form below is the classic crawler's — chosen here for it.
await advanced();
check("the collector is the engine by default", (await page.locator('[data-field="discover-engine"]').inputValue()) === "collector");
await page.locator('[data-field="discover-engine"]').selectOption("classic");
const panel = page.locator(".cv-discover");

// --------------------------------------------------- rules
await panel.locator(".cv-cred-rules summary").click();
await panel.locator(".cv-cred-rules button", { hasText: "Add a rule" }).click();
await panel.getByLabel("Subnet or vendor").fill("192.0.2.300/24");
check("a rule says when its subnet is not one", /not a subnet/.test(await panel.locator(".cv-cred-rule-problem").textContent()));
await panel.getByLabel("Subnet or vendor").fill("192.0.2.0/25");
await panel.getByLabel("Saved credential for this rule").selectOption("cred-core");
await panel.locator(".cv-cred-rules button", { hasText: "Add a rule" }).click();
await panel.getByLabel("Match by").nth(1).selectOption("vendor");
await panel.getByLabel("Subnet or vendor").nth(1).fill("FortiSwitch");
await panel.getByLabel("Saved credential for this rule").nth(1).selectOption("cred-core");
check("rules are kept with the project", await page.evaluate(() => window.__cvStore.getState().doc.credentialRules?.length === 2));
{
  // One rule is one line: the match, the value, the credential and the
  // remove button side by side, none of them the whole width of the dock.
  const row = panel.locator(".cv-cred-rule").first();
  const shape = await row.evaluate((el) => {
    const r = el.getBoundingClientRect();
    const controls = [...el.querySelectorAll("select, input, button")].map((c) => c.getBoundingClientRect());
    return { rowHeight: Math.round(r.height), tallest: Math.round(Math.max(...controls.map((c) => c.height))), widths: controls.map((c) => Math.round((100 * c.width) / r.width)) };
  });
  check("a rule's controls sit on one line, none taking the whole width", shape.rowHeight < 2 * shape.tallest && shape.widths.every((w) => w < 70), JSON.stringify(shape));
}

// --------------------------------------------------- what is read
const tables = panel.locator(".cv-crawl-details input[type=checkbox]");
// Added two more: per-VRF tables and VXLAN/EVPN. Both are deliberately
// **off** — their parsers were built from documentation and have met no
// hardware, so a run does not start asking for them uninvited.
check("the crawl offers six tables to read", (await tables.count()) === 6, String(await tables.count()));
// In order: ports and VLANs, spanning tree, routes, per-VRF, VXLAN, reverse DNS.
check("the proven ones are on and the two unproven ones are not",
  await tables.evaluateAll((els) => {
    const on = [0, 1, 2, 5].every((i) => els[i].checked);
    const off = [3, 4].every((i) => !els[i].checked);
    return on && off;
  }));
// Exact, or it also matches "Per-VRF routing tables".
await panel.locator(".cv-crawl-details label").filter({ hasText: /^Routing table$/ }).locator("input").uncheck();
await panel.locator("label", { hasText: "Seed devices" }).locator("input").first().fill("192.0.2.10");
// More seeds from a CSV, added to what is typed.
await panel.locator(".cv-seed-csv input").setInputFiles({
  name: "register.csv", mimeType: "text/csv",
  buffer: Buffer.from("Name,Management IP\nCORE-SW1,192.0.2.10\nACC-SW2,192.0.2.11\nBRANCH,198.51.100.0/30\n"),
});
await settle(page);
check("seeds from a CSV join the typed ones, once each",
  (await panel.locator("label", { hasText: "Seed devices" }).locator("input").first().inputValue()) === "192.0.2.10, 192.0.2.11, 198.51.100.0/30");
await panel.locator("label", { hasText: "Username" }).first().locator("input").fill("reader");
await panel.locator("label", { hasText: "Password" }).first().locator("input").fill("not-a-real-password");
// ---------------------------------------------------------- dry run
const callsBefore = await page.evaluate(() => window.__calls.length);
await panel.locator("button", { hasText: /^Dry run$/ }).click();
await settle(page);
const dry = panel.locator(".cv-dry-run");
check("a dry run shows the plan", (await dry.count()) === 1);
const newCalls = await page.evaluate((n) => window.__calls.slice(n).map((c) => c.cmd), callsBefore);
check("and sends nothing: no crawl, sweep or lookup is asked for", newCalls.every((c) => ["list_credentials", "save_project", "list_projects", "list_project_folders"].includes(c)), JSON.stringify(newCalls));
const seedLines = await dry.locator("li[data-kind]").allTextContents();
check("each seed says what would happen to it", seedLines.length === 3 && /192\.0\.2\.10 — would be dialled with Core login \(192\.0\.2\.0\/25\), then Core login \(if a neighbour reports FortiSwitch\), then reader \(typed above\)/.test(seedLines[0]) &&
  /198\.51\.100\.0\/30 — 2 of 2 addresses/.test(seedLines[2]), JSON.stringify(seedLines));
check("it says the listed logins are the order for a device met for the first time", /accepted a saved login on an earlier run of this project is offered that login first/.test((await dry.locator('[data-region="dry-run-logins-note"]').textContent()) ?? ""));
{
  const unifi = (await dry.locator('[data-region="dry-run-unifi-commands"]').textContent()) ?? "";
  check("and lists what a UniFi switch is asked instead", /^mca-cli-op info · mca-dump · swctrl lldp show · swctrl mac show/.test(unifi), unifi);
}
await dry.getByLabel("Close the dry run").click();
await panel.locator("label", { hasText: "At once" }).locator("select").selectOption("8");
await panel.locator("label", { hasText: "Retries" }).locator("select").selectOption("2");
// --------------------------------------------------------- profiles
// A profile keeps what the remembered scan keeps: the kinds to log in to,
// the engine and the collector's pacing among them.
const printersChip = panel.locator(".cv-login-classes button.cv-chip", { hasText: /^Printers$/ });
const engineSelect = panel.locator('[data-field="discover-engine"]');
const sessionRetries = panel.locator('[data-field="pace-session-retries"]');
const profileSelect = panel.locator("label", { hasText: /^Profile/ }).locator("select");
await printersChip.click();
await sessionRetries.selectOption("2");
await panel.getByLabel("Profile name").fill("Branch sites");
await panel.locator("button", { hasText: /^Save profile$/ }).click();
await settle(page);
const savedProfiles = await page.evaluate(() => window.__cvStore.getState().doc.crawlProfiles);
check("the run's settings save as a named profile", savedProfiles?.length === 1 && savedProfiles[0].name === "Branch sites" &&
  savedProfiles[0].concurrency === 8 && savedProfiles[0].retries === 2 && savedProfiles[0].details.routes === false,
  JSON.stringify(savedProfiles));
check("with the kinds to log in to, the engine, the Scan boxes, the older SSH tick and the pacing, as the remembered scan has them",
  savedProfiles?.[0]?.engine === "classic" && savedProfiles[0].loginKinds?.includes("printer") && savedProfiles[0].loginKinds.includes("switch") &&
  Array.isArray(savedProfiles[0].sweep) && savedProfiles[0].forbidOlderSsh === false && savedProfiles[0].sessionRetries === 2 && savedProfiles[0].commandPauseMs === 0,
  JSON.stringify(savedProfiles));
check("with no password in it", !JSON.stringify(savedProfiles).includes("not-a-real-password"));
// Change things, then load the profile back.
await panel.locator("label", { hasText: "At once" }).locator("select").selectOption("1");
await panel.locator("label", { hasText: "Seed devices" }).locator("input").first().fill("203.0.113.9");
await panel.locator(".cv-crawl-details label").filter({ hasText: /^Routing table$/ }).locator("input").check();
await printersChip.click();
await sessionRetries.selectOption("0");
await engineSelect.selectOption("collector");
// The port emptied, as while another is about to be typed: the form still
// holds the port it had, which is the profile's own.
const loginPort = panel.locator('.cv-step[data-step="logins"] label', { hasText: /^Port/ }).locator("input");
const portBefore = await loginPort.inputValue();
await loginPort.click();
await loginPort.press("Control+a");
await loginPort.press("Backspace");
await settle(page);
const emptied = { text: await loginPort.inputValue(), held: (await panel.locator('[data-hint="port-problem"]').count()) === 1 };
await profileSelect.selectOption({ label: "Branch sites" });
await settle(page);
check("a profile whose port is the one the form already held puts it back in a field left empty, and the run is not held back",
  emptied.text === "" && emptied.held && savedProfiles?.[0]?.port === Number(portBefore) && (await loginPort.inputValue()) === portBefore && (await panel.locator('[data-hint="port-problem"]').count()) === 0,
  `${JSON.stringify(emptied)} profile ${savedProfiles?.[0]?.port} before ${portBefore} now ${await loginPort.inputValue()}`);
check("choosing a profile puts its settings back",
  (await panel.locator("label", { hasText: "At once" }).locator("select").inputValue()) === "8" &&
  (await panel.locator("label", { hasText: "Seed devices" }).locator("input").first().inputValue()) === "192.0.2.10, 192.0.2.11, 198.51.100.0/30" &&
  !(await panel.locator(".cv-crawl-details label").filter({ hasText: /^Routing table$/ }).locator("input").isChecked()));
check("the kinds to log in to, the engine and the pacing among them, so nothing is left as the form last held it",
  (await printersChip.getAttribute("aria-pressed")) === "true" && (await engineSelect.inputValue()) === "classic" && (await sessionRetries.inputValue()) === "2",
  `${await printersChip.getAttribute("aria-pressed")} ${await engineSelect.inputValue()} ${await sessionRetries.inputValue()}`);
await panel.getByLabel("Profile name").fill("Core");
await panel.locator("button", { hasText: /^Save profile$/ }).click();
await panel.getByLabel("Profile name").fill("core");
await panel.locator("button", { hasText: /^Save profile$/ }).click();
const names = await page.evaluate(() => window.__cvStore.getState().doc.crawlProfiles.map((p) => p.name).join(","));
check("saving under a name already used replaces that profile", names === "Branch sites,core", names);
await panel.locator("button", { hasText: /^Delete profile$/ }).click();
await settle(page);
check("Delete profile asks first, naming the profile, and deletes nothing yet",
  (await page.evaluate(() => window.__cvStore.getState().doc.crawlProfiles.length)) === 2 &&
  (await panel.locator('[data-action="confirm-delete-profile"]').innerText().catch(() => "")).trim() === "Delete core",
  await panel.locator(".cv-crawl-profiles").innerText());
await panel.locator(".cv-crawl-profiles button", { hasText: /^Keep it$/ }).click();
await settle(page);
check("Keep it leaves the profile where it was", (await page.evaluate(() => window.__cvStore.getState().doc.crawlProfiles.length)) === 2 && (await panel.locator("button", { hasText: /^Delete profile$/ }).count()) === 1);
await panel.locator("button", { hasText: /^Delete profile$/ }).click();
await panel.locator('[data-action="confirm-delete-profile"]').click();
await settle(page);
check("and a profile can be deleted", await page.evaluate(() => window.__cvStore.getState().doc.crawlProfiles.length) === 1);
// A profile saved before it kept the kinds, the engine and the pacing has
// none of them: loading it leaves those controls as they are.
await page.evaluate(() => window.__cvStore.getState().saveCrawlProfile({
  id: "older", name: "Older", seed: "192.0.2.77", subnets: [], maxHops: 2, preference: "loopback", port: 22, transport: "ssh", credentialId: null, snmp: null,
  details: { routes: true, spanningTree: true, vlans: true }, reverseDns: true, concurrency: 2, perHostTimeoutSecs: 300, retries: 1, secondFactor: false, hopThrough: false, followAnywhere: false,
}));
await settle(page);
await printersChip.click();
await profileSelect.selectOption({ label: "Older" });
await settle(page);
check("an older profile puts back what it holds",
  (await panel.locator("label", { hasText: "Seed devices" }).locator("input").first().inputValue()) === "192.0.2.77" && (await panel.locator("label", { hasText: "At once" }).locator("select").inputValue()) === "2");
check("and leaves the kinds to log in to, the engine and the pacing as they were",
  (await printersChip.getAttribute("aria-pressed")) === "false" && (await engineSelect.inputValue()) === "classic" && (await sessionRetries.inputValue()) === "2",
  `${await printersChip.getAttribute("aria-pressed")} ${await engineSelect.inputValue()} ${await sessionRetries.inputValue()}`);
// Back to the profile the rest of this run is set up by.
await profileSelect.selectOption({ label: "Branch sites" });
await settle(page);

// The classic crawler, chosen; the collector is the default.
await panel.locator('[data-field="discover-engine"]').selectOption("classic");
await panel.locator("button", { hasText: /^Discover$/ }).click();
await settle(page);
const started = await lastCall("start_crawl");
check("the run carries every binding, most specific first on the Rust side, as ids",
  JSON.stringify(started?.input?.bindings) === JSON.stringify([
    { scope: "device", value: "192.0.2.1", credentialId: "cred-snmp" },
    { scope: "device", value: "EDGE-FW", credentialId: "cred-snmp" },
    { scope: "subnet", value: "192.0.2.0/25", credentialId: "cred-core" },
    { scope: "vendor", value: "FortiSwitch", credentialId: "cred-core" },
  ]), JSON.stringify(started?.input?.bindings));
check("and no saved secret travels with it", !JSON.stringify(started).includes("secret") &&
  Object.keys(started.input.bindings[0]).join(",") === "scope,value,credentialId");
check("how many at once, when to give up and how often to retry go with the run",
  started?.input?.concurrency === 8 && started?.input?.perHostTimeoutSecs === 300 && started?.input?.retries === 2,
  JSON.stringify({ c: started?.input?.concurrency, t: started?.input?.perHostTimeoutSecs, r: started?.input?.retries }));
check("the whole seed list goes to the crawl", started?.input?.seed === "192.0.2.10, 192.0.2.11, 198.51.100.0/30", started?.input?.seed);
check("Discover everything is off unless ticked, and the crawl is told so", started?.input?.followAnywhere === false, JSON.stringify(started?.input?.followAnywhere));
check("and sends what was chosen with the run", JSON.stringify(started?.input?.details) ===
  // The two ticks added now travel too.
  JSON.stringify({ routes: false, spanningTree: true, vlans: true, vrfs: false, overlay: false }) && started?.input?.reverseDns === true, JSON.stringify(started?.input?.details));

// ------------------------------------------------ live table
await page.evaluate(() => {
  const emit = (e) => window.__cvEmit("corelens://crawl", e);
  emit({ kind: "started", seed: "192.0.2.10" });
  emit({ kind: "queued", address: "192.0.2.10", hops: 0 });
  emit({ kind: "visiting", address: "192.0.2.10", hops: 0 });
  emit({ kind: "ssh", progress: { kind: "ready", host: "192.0.2.10", hostname: "CORE-SW1" } });
  emit({ kind: "ssh", progress: { kind: "running", host: "192.0.2.10", command: "show spanning-tree" } });
  emit({ kind: "queued", address: "192.0.2.11", hops: 1 });
  emit({ kind: "queued", address: "192.0.2.12", hops: 1 });
  emit({ kind: "visiting", address: "192.0.2.11", hops: 1 });
  emit({ kind: "ssh", progress: { kind: "awaitingSecondFactor", host: "192.0.2.11", message: "Approve the sign-in on your phone" } });
  emit({ kind: "visiting", address: "192.0.2.12", hops: 1 });
  emit({ kind: "retrying", address: "192.0.2.12", attempt: 1 });
  emit({ kind: "failed", failure: { address: "192.0.2.12", reason: "192.0.2.12 did not answer within 8s", kind: "unreachable" } });
});
await settle(page);
const live = page.locator(".cv-crawl-table tbody tr");
const liveRows = await live.evaluateAll((trs) => trs.map((tr) => [...tr.querySelectorAll("td")].map((td) => td.textContent).join("|")));
check("the live table has a row per device with where it is", JSON.stringify(liveRows) === JSON.stringify([
  "192.0.2.10|CORE-SW1|0|Collecting|show spanning-tree",
  "192.0.2.11||1|Waiting for approval|Approve the sign-in on your phone",
  "192.0.2.12||1|Failed|192.0.2.12 did not answer within 8s",
]), JSON.stringify(liveRows));
check("a pending push factor is announced — it never was",
  (await panel.locator(".cv-discover-push").textContent()) === "Approve the sign-in on your phone");
check("and a failure reaches the status line", /192\.0\.2\.12 could not be reached/.test(await panel.locator(".cv-discover-status").textContent()));
await page.evaluate((r) => window.__cvEmit("corelens://crawl-result", r), crawlResult);
await settle(page);
// The run is written by Rust as it goes, so the page no longer sends
// the result back; what it sends is which project the run belongs to.
const noSaveCall = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "save_crawl_run").length);
check("every crawl is kept, by the crawl itself rather than by the page",
  started?.input?.projectId === "crawling" && noSaveCall === 0, JSON.stringify({ projectId: started?.input?.projectId, noSaveCall }));
// -------------------------------------------------------- findings
// Put a Details button on each finding; the finding is the text without it.
const findings = await panel.locator(".cv-findings li").evaluateAll((lis) => lis.map((li) => [li.dataset.kind, Array.from(li.childNodes).filter((n) => n.nodeName !== "BUTTON").map((n) => n.textContent).join("").trim()]));
check("the result lists what is wrong", JSON.stringify(findings) === JSON.stringify([
  ["unidentified", "Unidentified link CORE-SW1 Gi0/1 is an up trunk with no neighbour reporting on it."],
  // CORE-SW1 has two silent devices on it since the fixture, so it is no orphan.
  ["orphan", "Orphan EDGE-RTR1 was reached but has no link to anything the crawl found."],
]), JSON.stringify(findings));
// ------------------------------------------------- the attached, listed
{
  const attached = panel.locator(".cv-attached");
  check("the silent devices are counted", /2 more devices were seen on switch ports/.test(await attached.locator("summary").textContent()));
  await attached.locator("summary").click();
  await settle(page);
  const rowsOf = () => attached.locator(".cv-attached-list tbody tr").evaluateAll((trs) => trs.map((tr) => [...tr.querySelectorAll("td")].map((td) => td.textContent).join("|")));
  check("and listed, with what the crawl learned about each, addresses first", JSON.stringify(await rowsOf()) === JSON.stringify([
    "192.0.2.31|0000.5e00.5311|Example Cameras||192.0.2.0/24|CORE-SW1|Gi0/6|20",
    "192.0.2.40|0000.5e00.5310|Example Printers|PRN-1|192.0.2.0/24|CORE-SW1|Gi0/5|10",
  ]), JSON.stringify(await rowsOf()));
  await attached.locator(".cv-th-sort", { hasText: "Port" }).click();
  check("a heading sorts its column", (await rowsOf())[0].includes("Gi0/5"), JSON.stringify(await rowsOf()));
  await attached.locator(".cv-th-sort", { hasText: "Port" }).click();
  check("and again the other way", (await rowsOf())[0].includes("Gi0/6"), JSON.stringify(await rowsOf()));
  // Open, they are listed and not added; ticked, they are added.
  const addNow = async () => page.locator("button").filter({ hasText: /to diagram$/ }).last().innerText();
  check("opening the list does not add them", !/\+ 2/.test(await addNow()), await addNow());
  await attached.locator('[data-field="add-attached"] input').check();
  await settle(page);
  check("the tick adds them", /\+ 2 to diagram/.test(await addNow()), await addNow());
  await attached.locator('[data-field="add-attached"] input').uncheck();
  await settle(page);
  // Closed again, so nothing below draws them.
  await attached.locator("summary").click();
  await settle(page);
}
// With Physical and Logical views on the page, a layer-3 hop between
// crawled devices is drawn on the Logical one.
// ------------------------------------------------- choose by role
// Both devices in this crawl are infrastructure, so the count is the check
// that the button is reading the rows rather than showing a constant.
const infra = panel.locator("button").filter({ hasText: /^Infrastructure only \(\d+\)$/ });
check("the review offers a choice by role", (await infra.count()) === 1);
check("and says how many it would tick", /Infrastructure only \(2\)/.test(await infra.first().innerText()),
  await infra.first().innerText());
const selectAll = panel.locator("button").filter({ hasText: /^Select all \d+$/ });
check("and Select all says how many that is too", (await selectAll.count()) === 1,
  (await selectAll.count()) ? await selectAll.first().innerText() : "missing");
await panel.locator("button", { hasText: "Select none" }).first().click();
await settle(page);
await infra.first().click();
await settle(page);
const addLabel = await page.locator("button").filter({ hasText: /to diagram$/ }).last().innerText();
check("choosing by role ticks the infrastructure rows", /Add 2\b/.test(addLabel), addLabel);

await page.evaluate(() => window.__cvStore.getState().addStandardLayers());
await page.locator("button").filter({ hasText: /^Add .* to diagram$/ }).last().click();
await settle(page);
// ---------------------------------------------------------- review
const review = page.locator(".cv-reconcile");
check("the crawl's changes are listed for review before anything is drawn",
  (await review.count()) === 1 && await page.evaluate(() => !window.__cvStore.getState().doc.pages[0].nodes.some((n) => n.data.label === "CORE-SW1")));
const groups = await review.locator("h4").allTextContents();
check("grouped as new and changed", groups.join("|") === "New|Changed", groups.join("|"));
const items = await review.locator("li").evaluateAll((lis) => lis.map((li) => [li.querySelector("input").checked, li.querySelector(".cv-reconcile-title").textContent]));
check("with additions and updates ticked", JSON.stringify(items) === JSON.stringify([[true, "CORE-SW1"], [true, "EDGE-FW"]]), JSON.stringify(items));
// Each kind says how many of its changes are ticked, and is ticked or
// unticked at once.
{
  const ticks = () => review.locator("li").evaluateAll((lis) => lis.map((li) => [li.querySelector("input").checked, li.querySelector(".cv-reconcile-title").textContent]));
  const counts = async () => (await review.locator('[data-field="review-count"]').allTextContents()).map((x) => x.trim());
  check("each kind says how many of its changes are ticked", JSON.stringify(await counts()) === JSON.stringify(["1 of 1 ticked", "1 of 1 ticked"]), JSON.stringify(await counts()));
  const added = review.locator(".cv-reconcile-group.is-added");
  check("where every change of a kind is ticked, All has nothing to do and None has", (await added.locator('[data-action="review-all"]').isDisabled()) && !(await added.locator('[data-action="review-none"]').isDisabled()));
  await added.locator('[data-action="review-none"]').click();
  await settle(page);
  check("None unticks that kind's changes and no other's",
    JSON.stringify(await ticks()) === JSON.stringify([[false, "CORE-SW1"], [true, "EDGE-FW"]]) && JSON.stringify(await counts()) === JSON.stringify(["0 of 1 ticked", "1 of 1 ticked"])
      && (await review.locator("button", { hasText: /^Apply 1 change$/ }).count()) === 1,
    JSON.stringify([await ticks(), await counts()]));
  await added.locator('[data-action="review-all"]').click();
  await settle(page);
  check("All ticks them again", JSON.stringify(await ticks()) === JSON.stringify([[true, "CORE-SW1"], [true, "EDGE-FW"]]) && JSON.stringify(await counts()) === JSON.stringify(["1 of 1 ticked", "1 of 1 ticked"]), JSON.stringify([await ticks(), await counts()]));
  check("a review this short has no filter box", (await review.locator('[data-region="review-filter"]').count()) === 0);
}
const undoDepth = await page.evaluate(() => window.__cvStore.getState().past.length);
await review.locator("button", { hasText: /^Apply 2 changes$/ }).click();
await settle(page);
check("applying them is one undo step", await page.evaluate((d) => window.__cvStore.getState().past.length === d + 1, undoDepth));
// What Apply added is placed below everything already drawn. It is selected
// and brought into view, so that it is seen and can be arranged or moved.
{
  const shown = await until(() => page.evaluate(() => {
    const st = window.__cvStore.getState();
    const pg = st.doc.pages[0];
    const added = pg.nodes.find((n) => n.data.label === "CORE-SW1");
    const pane = document.querySelector(".react-flow").getBoundingClientRect();
    const box = added ? document.querySelector(`.react-flow__node[data-id="${added.id}"]`)?.getBoundingClientRect() : null;
    return {
      selected: pg.nodes.filter((n) => n.selected).map((n) => n.data.label),
      named: st.selectedNodeId === added?.id,
      inside: Boolean(box && box.left >= pane.left && box.right <= pane.right && box.top >= pane.top && box.bottom <= pane.bottom),
      steps: st.past.length,
    };
  }), (s) => s.inside && s.selected.length === 1, { timeout: 10_000 });
  check("what Apply added is selected, and what it only updated is not", JSON.stringify(shown.selected) === JSON.stringify(["CORE-SW1"]) && shown.named, JSON.stringify(shown));
  check("and it is brought into view", shown.inside, JSON.stringify(shown));
  check("selecting it is no step of its own", shown.steps === undoDepth + 1, `${shown.steps} after ${undoDepth}`);
}
const inv = await page.evaluate(() => window.__cvStore.getState().doc.pages[0].nodes.find((n) => n.data.label === "CORE-SW1")?.data.inventory);
check("the device on the diagram carries what the crawl read", inv?.ports?.length === 3 && inv.routes.length === 2 &&
  inv.uptimeSeconds === 5019180 && inv.spanningTree[0].blocked[0] === "Gi0/2", JSON.stringify(inv)?.slice(0, 200));

const l3 = await page.evaluate(() => {
  const pg = window.__cvStore.getState().doc.pages[0];
  const logical = pg.canvas.layers.find((l) => l.name === "Logical").id;
  const name = (id) => pg.nodes.find((n) => n.id === id)?.data.label;
  // Dotted because it is a logical hop: read off the line as drawn.
  const drawn = (id) => document.querySelector(`.react-flow__edge[data-id="${id}"] .react-flow__edge-path`)?.style.strokeDasharray ?? null;
  return pg.edges.filter((e) => e.data.layer3).map((e) => ({ from: name(e.source), to: name(e.target), onLogical: e.data.layers?.[0] === logical, dash: drawn(e.id) }));
});
check("a layer-3 hop between crawled devices is drawn on the Logical view",
  // CORE-SW1's default route and EDGE-RTR1's static route point at each
  // other; EDGE-RTR1 answers on 192.0.2.1, which is the EDGE-FW already drawn.
  JSON.stringify(l3) === JSON.stringify([{ from: "CORE-SW1", to: "EDGE-FW", onLogical: true, dash: "1.5, 3" }]), JSON.stringify(l3));
// The findings of the same run beside what is drawn now: the layer-3 link it
// drew itself is no cable for a neighbour table to list. The same link as a
// cable is, and neither device reports the other.
{
  const kinds = () => page.locator(".cv-findings li").evaluateAll((lis) => lis.map((li) => li.dataset.kind));
  check("a layer-3 link the discovery drew is not reported as a cable nobody sees", JSON.stringify(await kinds()) === JSON.stringify(["unidentified", "orphan"]), JSON.stringify(await kinds()));
  const asCable = (cable) => page.evaluate((on) => {
    const s = window.__cvStore.getState();
    const l = s.doc.pages[0].edges.find((e) => on ? e.data.layer3 : e.data.label === "L3");
    s.updateEdgeData(l.id, { layer3: !on });
  }, cable);
  await asCable(true);
  await settle(page);
  check("the same link drawn as a cable is", (await kinds()).includes("not-seen"), JSON.stringify(await kinds()));
  await asCable(false);
  await settle(page);
}
await page.evaluate(() => {
  const s = window.__cvStore.getState();
  const n = s.doc.pages[0].nodes.find((n) => n.data.label === "CORE-SW1");
  s.select(n.id, null);
});
await settle(page);
await inspectorTab("Identity");
check("its reverse DNS name is on it", (await page.locator(".cv-inspector .cv-field", { hasText: "DNS name" }).locator("input").inputValue()) === "core-sw1.example.test");
const section = page.locator(".cv-inspector .cv-inventory");
check("its inspector shows it", (await section.count()) === 1 && /up 58d 2h/.test(await section.textContent()),
  (await section.textContent())?.slice(0, 120));
const summaries = await section.locator("summary").allTextContents();
check("ports, VLANs, spanning tree and routes, each summarised", summaries.join(" | ") ===
  "Ports 2/3 connected | VLANs 2 | Spanning tree root for 1 of 2 · 1 with blocked ports | Routes 2", summaries.join(" | "));
await section.locator("summary", { hasText: /^Ports/ }).click();
const rows = await section.locator("table").first().locator("tbody tr").allTextContents();
check("a trunk shows its native VLAN and an access port its VLAN", rows[0].includes("trunk (native 1)") && rows[2].includes("10") && rows[2].includes("desk 12"),
  JSON.stringify(rows));
check("with trunk VLANs compressed", (await section.locator("td[title]").first().getAttribute("title")) === "Trunk VLANs 1,10-12");

// ------------------------------------------------ the collector path
await page.locator("button", { hasText: "Discover devices" }).first().click();
await settle(page);
await page.evaluate(() => window.__cvEmit("corelens://crawl", { kind: "finished", reached: 0, failed: 0, cancelled: false }));
await settle(page);
await panel.locator('[data-field="discover-engine"]').selectOption("collector");
await panel.locator("label", { hasText: "Seed devices" }).locator("input").first().fill("192.0.2.10");
// The REST side, as the Collect tab has it.
// The form's own API login (the engine's view under Advanced has one too).
await panel.locator('.cv-step[data-step="logins"]').getByLabel("API login").selectOption("cred-api");
// Discover everything, ticked for this run: the collector is told to follow
// neighbours beyond the subnets.
await panel.locator('[data-region="follow-anywhere"] input').check();
// Hopping, ticked: the collector reaches each followed device through the one that found it.
const hop = panel.locator("label.cv-check", { hasText: "Reach each device by hopping" }).locator("input");
await hop.check();
// The most devices the run may visit, chosen beside Hops.
await panel.locator('[data-field="discover-max-devices"]').selectOption("1000");
check("the hop tick is offered with the collector, and its note says both engines hop",
  (await hop.isChecked()) && !(await hop.isDisabled()) && /Both engines hop/.test(await panel.locator('[data-region="hop-note"]').textContent()));
await panel.locator("button", { hasText: /^Discover$/ }).click();
await settle(page);
const collected = await lastCall("start_collection");
check("and it travels with the collector's run", collected?.input?.hopThrough === true, JSON.stringify(collected?.input));
check("Discover everything, ticked, travels with the collector's follow limits", collected?.input?.follow?.followAnywhere === true, JSON.stringify(collected?.input?.follow));
check("the API login chosen on the panel travels with the run", collected?.input?.apiCredentialId === "cred-api", JSON.stringify(collected?.input));
check("the collector starts from the seed and follows neighbours within the panel's limits",
  collected?.input?.targets === "192.0.2.10" && collected?.input?.follow?.maxHops >= 1 && collected?.input?.follow?.maxDevices === 1000 && !collected?.input?.planOnly,
  JSON.stringify(collected?.input));
check("and no crawl is started beside it", (await page.evaluate(() => window.__calls.filter((c) => c.cmd === "start_crawl").length)) === 1);
// The saved-login rules and each device's own login go with the collector's
// run as they go with the classic crawler's: the same list, ids only.
{
  const sent = collected?.input?.bindings ?? [];
  // The project's rules as they stand now, and a device's own login.
  const rules = await page.evaluate(() => (window.__cvStore.getState().doc.credentialRules ?? []).map((r) => ({ scope: r.scope, value: r.value, credentialId: r.credentialId })));
  const has = (b) => sent.some((x) => x.scope === b.scope && x.value === b.value && x.credentialId === b.credentialId);
  check("the saved-login rules travel with the collector's run, as with the classic crawler's", rules.length > 0 && rules.every(has), `${JSON.stringify(sent)} vs ${JSON.stringify(rules)}`);
  check("and a device's own login, as a rule for that device", sent.some((b) => b.scope === "device"), JSON.stringify(sent));
  check("by id, with nothing a login holds", sent.every((b) => JSON.stringify(Object.keys(b).sort()) === JSON.stringify(["credentialId", "scope", "value"])), JSON.stringify(sent));
}
await page.evaluate(() => {
  window.__cvEmit("corelens://collection", { kind: "started", runId: "col-9", targets: 1 });
  window.__cvEmit("corelens://collection", { kind: "device", runId: "col-9", deviceId: "dev-192-0-2-10", host: "192.0.2.10", phase: "connecting" });
});
await settle(page);
check("its progress is shown", /Collecting 192\.0\.2\.10/.test(await panel.textContent()));
// A device whose login port did not answer is dialled again, and the status says so.
await page.evaluate(() => window.__cvEmit("corelens://collection", { kind: "device", runId: "col-9", deviceId: "dev-192-0-2-10", host: "192.0.2.10", phase: "retrying" }));
await settle(page);
check("a port dialled again says nothing answered and it is trying again", /Nothing answered on 192\.0\.2\.10; trying again/.test(await panel.textContent()));
// The last command a device answered, so a stall says where.
await page.evaluate(() => window.__cvEmit("corelens://collection", { kind: "step", runId: "col-9", deviceId: "dev-192-0-2-10", stepId: "show_version", cmd: "show version", status: "ok", rows: 1, durationMs: 40, context: null }));
await settle(page);
check("and the last command the device answered", /Collecting 192\.0\.2\.10 — last answered: show version/.test(await panel.textContent()));
// While the collector runs, the form's controls are held, and the engine note stays.
check("the form's controls are disabled while the collector runs", await panel.locator("label", { hasText: "At once" }).locator("select").isDisabled() && await panel.locator(".cv-login-classes button").first().isDisabled() && (await panel.locator('[data-region="discover-engine-note"]').count()) === 1);
// The run outlives the panel — another tab, and back. (Monitored
// objects: this stub does not answer what the sweep's subnet list asks.)
await page.locator(".cv-panel .cv-tabs button", { hasText: "Monitored objects" }).click();
await settle(page);
await page.evaluate(() => window.__cvEmit("corelens://collection", { kind: "device", runId: "col-9", deviceId: "dev-192-0-2-11", host: "192.0.2.11", phase: "connecting" }));
await page.locator(".cv-panel .cv-tabs button", { hasText: "Discover devices" }).first().click();
await settle(page);
check("after a tab change the run is still shown as running, with its latest progress", (await panel.locator("button", { hasText: /^Stop$/ }).count()) === 1 && /Collecting 192\.0\.2\.11/.test(await panel.textContent()));
// Stop is the collector's own.
await panel.locator("button", { hasText: /^Stop$/ }).click();
await settle(page);
check("Stop asks the collection to stop, not the classic crawl", (await lastCall("cancel_collection")) !== undefined || (await page.evaluate(() => window.__calls.some((c) => c.cmd === "cancel_collection"))));
check("and the run is said to be stopping, still so after a tab change", (await panel.locator(".cv-discover-run .cv-btn-stop").innerText()).trim() === "Stopping…");
await page.locator(".cv-panel .cv-tabs button", { hasText: "Monitored objects" }).click();
await settle(page);
await page.locator(".cv-panel .cv-tabs button", { hasText: "Discover devices" }).first().click();
await settle(page);
check("whatever the devices being read still answer", (await panel.locator(".cv-discover-run .cv-btn-stop").innerText()).trim() === "Stopping…" && !/Collecting 192\.0\.2\.11/.test(await panel.locator(".cv-discover-status").innerText()));
// A device that failed is listed with why.
await page.evaluate(() => window.__cvEmit("corelens://collection", { kind: "deviceDone", runId: "col-9", deviceId: "dev-192-0-2-11", host: "192.0.2.11", os: null, failure: "auth", commands: 0 }));
await settle(page);
await page.evaluate(() => window.__cvEmit("corelens://collection", { kind: "finished", runId: "col-9", devices: 2, failed: 1, cancelled: false }));
await settle(page);
const topo = await lastCall("collection_topology");
check("when it finishes, the topology of that run is built", topo?.runId === "col-9", JSON.stringify(topo));
check("and what it found fills the table the review reads", (await panel.locator("tr", { hasText: "SW-COLLECTED" }).count()) >= 1);
// Two addresses ended and one of them failed: one device was collected.
check("with a status naming the run, the device read counted apart from the one that failed", /Collected 1 device, 1 failed — the run of /.test(await panel.textContent()) && !/col-9/.test(await panel.textContent()));
check("and the device that failed, with the reason", /192\.0\.2\.11/.test(await panel.textContent()) && /login was refused/.test(await panel.textContent()));
// The one device that failed can be made the seed of the next run. With one
// cause there is one pair of buttons, the list's own.
{
  const failedList = panel.locator('[data-region="discover-failed"]');
  await failedList.locator("summary").click();
  const asSeed = failedList.locator('[data-action="failed-as-seeds"]');
  check("a list with one cause offers its buttons once", (await asSeed.count()) === 1 && (await failedList.locator('[data-action="failed-copy"]').count()) === 1 && (await asSeed.innerText()).trim() === "Use this one as the seed", `${await asSeed.count()}`);
  const seedBox = panel.locator("label", { hasText: "Seed devices" }).locator("input").first();
  const seedsWere = await seedBox.inputValue();
  const startsBefore = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "start_collection" || c.cmd === "start_crawl").length);
  await asSeed.click();
  await settle(page);
  check("pressed, the device that failed is the seed, and nothing is started", (await seedBox.inputValue()) === "192.0.2.11" && (await page.evaluate(() => window.__calls.filter((c) => c.cmd === "start_collection" || c.cmd === "start_crawl").length)) === startsBefore, await seedBox.inputValue());
  // The seeds the rest of this run was set up with.
  await seedBox.fill(seedsWere);
  await settle(page);
}
// A run its device limit cut short says so, and lists what it did not visit by why.
{
  check("a run the device limit cut short says so first", /Stopped at the limit of 2 devices: 1 address was waiting and was not visited\. Collected 1 device, 1 failed/.test(await panel.textContent()), (await panel.textContent()).slice(0, 300));
  const left = panel.locator('[data-region="discover-left-out"]');
  check("what it did not visit is listed", (await left.count()) === 1 && /3 addresses devices named were not visited/.test(await left.locator("summary").textContent()), await left.locator("summary").textContent().catch(() => "missing"));
  check("open by itself, since a limit cut the run", await left.evaluate((el) => el.open));
  const groups = await left.locator(".cv-failure-group h5").allInnerTexts();
  check("by why, the largest group first", groups.length === 2 && /^More than 4 hop\(s\) from a seed\s*\(2\)$/.test(groups[0]) && /^The limit of 2 devices was reached\s*\(1\)$/.test(groups[1]), groups.join(" | "));
  // The addresses the limit left waiting can be the next run's seeds, or
  // copied, from the line that says so; nothing is started from here.
  const limitLine = left.locator('[data-hint="discover-limit-line"]');
  const limitSeeds = limitLine.locator('[data-action="limit-as-seeds"]');
  check("the limit's line offers its addresses as seeds and a copy", (await limitSeeds.count()) === 1 && (await limitSeeds.innerText()).trim() === "Add this one to the seeds" && (await limitLine.locator('[data-action="limit-copy"]').count()) === 1, await limitLine.innerText().catch(() => "missing"));
  const seedField = panel.locator("label", { hasText: "Seed devices" }).locator("input").first();
  const seedsBefore = await seedField.inputValue();
  const startsBefore = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "start_collection" || c.cmd === "start_crawl").length);
  await limitSeeds.click();
  await settle(page);
  const seedsAfter = await seedField.inputValue();
  check("pressed, the address the limit left waiting joins the seeds, and nothing is started",
    seedsAfter.split(/,\s*/).includes("192.0.2.31") && seedsAfter.split(/,\s*/).every((a) => a !== "192.0.2.40")
      && (await page.evaluate(() => window.__calls.filter((c) => c.cmd === "start_collection" || c.cmd === "start_crawl").length)) === startsBefore,
    seedsAfter);
  check("and says so", /1 address added to the seeds/.test(await limitLine.innerText()), await limitLine.innerText());
  await seedField.fill(seedsBefore);
  await settle(page);
  check("with every address", ["192.0.2.31", "192.0.2.40", "192.0.2.41"].every((a) => new RegExp(a.replaceAll(".", "\\.")).test("" + left.locator("code").count())) || (await left.locator("code").allInnerTexts()).sort().join(",") === "192.0.2.31,192.0.2.40,192.0.2.41");
}
// A preview of the plan that finishes builds no topology: it says where its plan is.
{
  const topologiesBefore = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "collection_topology").length);
  await page.evaluate(() => window.__cvStore.getState().setDiscoverRun({ runId: "col-10", status: "Starting", failures: [], planOnly: true }));
  await page.evaluate(() => window.__cvEmit("corelens://collection", { kind: "finished", runId: "col-10", devices: 1, failed: 0, cancelled: false }));
  await settle(page);
  check("a finished preview of the plan builds no topology", (await page.evaluate(() => window.__calls.filter((c) => c.cmd === "collection_topology").length)) === topologiesBefore);
  check("and says the plan was previewed and where it is kept", /Plan previewed on 1 device, 0 failed/.test(await panel.textContent()) && /Its plan is in the run of .+, under Advanced/.test(await panel.textContent()) && !/col-10/.test(await panel.textContent()), (await panel.textContent()).slice(0, 300));
  check("and the run is over", (await page.evaluate(() => window.__cvStore.getState().discoverRun)) === null);
}

// ------------------------------------------------ a package with credentials carries this project's, by id
{
  // The package is made from the saved project.
  await page.evaluate(() => window.__cvStore.getState().saveProject());
  const menu = page.locator(".cv-dropdown").filter({ has: page.locator("summary", { hasText: "Export" }) });
  await menu.locator("summary").click();
  await settle(page);
  await menu.locator("button", { hasText: "Project package with saved credentials" }).click();
  await settle(page);
  const ids = (await lastCall("export_vault"))?.ids;
  const referred = await page.evaluate(() => {
    const d = window.__cvStore.getState().doc;
    const ids = new Set([d.credentialDefaults?.ssh, ...(d.credentialDefaults?.sshMore ?? []), ...(d.credentialDefaults?.snmp ?? []), ...(d.credentialRules ?? []).map((r) => r.credentialId)]);
    for (const p of d.pages) for (const n of p.nodes) { ids.add(n.data?.sshCredentialId); ids.add(n.data?.snmpCredentialId); }
    return [...ids].filter(Boolean);
  });
  check("a package with credentials asks the vault for the ids this project refers to, and no other",
    Array.isArray(ids) && ids.length > 0 && ids.includes("cred-core") && ids.every((id) => referred.includes(id)) && referred.every((id) => ids.includes(id)),
    JSON.stringify({ ids, referred }));
}

// ------------------------------------------------ a project stored before pages existed still exports
{
  // The stored copy goes back to the single-page shape this run began with.
  await page.evaluate(() => { window.__saved = undefined; });
  const before = pageErrors;
  const menu = page.locator(".cv-dropdown").filter({ has: page.locator("summary", { hasText: "Export" }) });
  await menu.locator("summary").click();
  await settle(page);
  await menu.locator("button", { hasText: "Project package (.corelens)" }).click();
  await settle(page);
  check("a project stored in the single-page shape exports as a package without an error", pageErrors === before);
}

// ------------------------------------------------ a classic crawl goes on with the panel off the screen
// The panel is unmounted when another tab is shown. A crawl started from it
// goes on in the backend: what it did meanwhile, and its result if it ended
// meanwhile, are there when the tab is shown again. They used to be gone,
// with no Stop, an empty table and no way to load the result.
{
  const tab = (name) => page.locator(".cv-panel .cv-tabs button", { hasText: name }).first();
  await tab("Discover devices").click();
  await settle(page);
  await panel.locator('[data-field="discover-engine"]').selectOption("classic");
  await panel.locator("label", { hasText: "Seed devices" }).locator("input").first().fill("192.0.2.10");
  // A password typed for an earlier run is not kept: it is typed again.
  check("a password typed for an earlier run is not still in the form", (await panel.locator("label", { hasText: "Password" }).first().locator("input").inputValue()) === "");
  await panel.locator("label", { hasText: "Username" }).first().locator("input").fill("reader");
  await panel.locator("label", { hasText: "Password" }).first().locator("input").fill("not-a-real-password");
  await panel.locator("button", { hasText: /^Discover$/ }).click();
  await settle(page);
  await page.evaluate(() => {
    window.__cvEmit("corelens://crawl", { kind: "started", seed: "192.0.2.10" });
    window.__cvEmit("corelens://crawl", { kind: "visiting", address: "192.0.2.10", hops: 0 });
  });
  await settle(page);
  check("(a classic crawl is running)", (await panel.locator("button", { hasText: /^Stop$/ }).count()) === 1);

  // Another tab, and the crawl goes on.
  await tab("Monitored objects").click();
  await settle(page);
  await page.evaluate(() => {
    window.__cvEmit("corelens://crawl", { kind: "ssh", progress: { kind: "ready", host: "192.0.2.10", hostname: "CORE-SW1" } });
    window.__cvEmit("corelens://crawl", { kind: "queued", address: "192.0.2.1", hops: 1 });
  });
  await tab("Discover devices").click();
  await settle(page);
  check("back on the tab while it runs: Stop is still there", (await panel.locator("button", { hasText: /^Stop$/ }).count()) === 1);
  const liveNow = await panel.locator(".cv-crawl-table tbody tr").evaluateAll((trs) => trs.map((tr) => tr.textContent));
  check("and the live table has what happened meanwhile", liveNow.length === 2 && /CORE-SW1/.test(liveNow[0]), JSON.stringify(liveNow));

  // Away again, and it ends while away.
  await tab("Monitored objects").click();
  await settle(page);
  await page.evaluate((r) => {
    window.__cvEmit("corelens://crawl-result", { ...r, failures: [{ address: "192.0.2.12", reason: "192.0.2.12 did not answer within 8s", kind: "unreachable" }] });
    window.__cvEmit("corelens://crawl", { kind: "finished", reached: 2, failed: 1, cancelled: false });
  }, crawlResult);
  await settle(page);
  await tab("Discover devices").click();
  await settle(page);
  check("a crawl that ended while the tab was away is not still running", (await panel.locator("button", { hasText: /^Stop$/ }).count()) === 0 && (await panel.locator("button", { hasText: /^Discover$/ }).count()) === 1);
  check("its status says how it ended", /Reached 2 devices, 1 failed/.test(await panel.locator(".cv-discover-status").textContent()), await panel.locator(".cv-discover-status").textContent());
  const found = panel.locator(".cv-discover-table tbody tr");
  check("its result is in the table", (await found.filter({ hasText: "CORE-SW1" }).count()) === 1 && (await found.filter({ hasText: "EDGE-RTR1" }).count()) === 1, `${await found.count()} row(s)`);
  check("with the device that could not be reached", /192\.0\.2\.12/.test(await panel.locator(".cv-discover-failures").last().textContent()));

  // A finished run's results, not yet applied, and what was unticked in them.
  const edge = found.filter({ hasText: "EDGE-RTR1" }).locator('input[type="checkbox"]').first();
  await edge.uncheck();
  await tab("Monitored objects").click();
  await settle(page);
  await tab("Discover devices").click();
  await settle(page);
  check("results not yet applied are still there after another tab", (await found.filter({ hasText: "CORE-SW1" }).count()) === 1 && (await found.filter({ hasText: "EDGE-RTR1" }).count()) === 1);
  check("with what was unticked still unticked", !(await found.filter({ hasText: "EDGE-RTR1" }).locator('input[type="checkbox"]').first().isChecked()) && (await found.filter({ hasText: "CORE-SW1" }).locator('input[type="checkbox"]').first().isChecked()));

  // And none of it follows into another project.
  await page.evaluate(() => window.__cvStore.getState().closeProject());
  await settle(page);
  await page.locator(".cv-project-open").first().click();
  await settle(page);
  await page.locator("button", { hasText: "Discover devices" }).first().click();
  await settle(page);
  check("a project opened afterwards starts with none of it", (await page.locator(".cv-discover-table tbody tr").count()) === 0 && !/Reached 2 devices/.test(await page.locator(".cv-panel").textContent()));
}

// --------------------------------- backing up what a crawl found, undrawn
// A switch the crawl logged into, ticked, and drawn nowhere. "Back up 1"
// sends it to the Backups tab, which takes it as it is: backing a device up
// does not require drawing it first. It left that tab's list as soon as it
// arrived, the button there still read "Back up 1", and pressing it backed
// up nothing and said nothing.
{
  // The Backups tab lists nothing until the project has somewhere to write.
  await page.evaluate(() => window.__cvStore.getState().setSettings({ backupFolder: "/tmp/corelens-e2e-not-a-real-folder" }));
  // The next hop of the switch's default route: named by the route, heard by nothing.
  const wayOut = { deviceId: "203.0.113.1", shortName: "203.0.113.1", addresses: [{ ip: "203.0.113.1", interface: null, isManagement: false }], localInterface: null, remoteInterface: null, platform: null, serial: null, capabilities: [], version: null, class: "router", discoveredBy: "defaultRoute", chassisId: null, vendor: null };
  await panel.locator('[data-field="discover-engine"]').selectOption("classic");
  await panel.locator("label", { hasText: "Seed devices" }).locator("input").first().fill("192.0.2.99");
  await panel.locator("label", { hasText: "Username" }).first().locator("input").fill("reader");
  await panel.locator("label", { hasText: "Password" }).first().locator("input").fill("not-a-real-password");
  await panel.locator("button", { hasText: /^Discover$/ }).click();
  await settle(page);
  await page.evaluate((r) => {
    window.__cvEmit("corelens://crawl", { kind: "started", seed: "192.0.2.99" });
    window.__cvEmit("corelens://crawl-result", r);
    window.__cvEmit("corelens://crawl", { kind: "finished", reached: 1, failed: 0, cancelled: false });
  }, { ...crawlResult, failures: [], notVisited: [wayOut], devices: [{
    ...crawlResult.devices[0], hostname: "ACCESS-SW9", address: "192.0.2.99", probeTarget: "192.0.2.99", dnsName: null,
    addresses: [{ ip: "192.0.2.99", interface: null, isManagement: true }], attached: [], neighbors: [{ ...wayOut, localInterface: "Gi0/1" }],
    // Cut by the time allowed for one device, before its MAC table.
    incomplete: { reason: "time-limit", notRead: ["MAC table"] },
  }] });
  await settle(page);
  {
    // A device read in part says so in the list, with what was not read.
    const cut = panel.locator('.cv-discover-table tbody tr[data-note-of="ACCESS-SW9"] [data-hint="read-in-part"]');
    check("a device the run read in part says so in the list, and what was not read",
      (await cut.count()) === 1 && (await cut.innerText()).trim() === "Read in part: the time allowed for one device ran out. Not read: MAC table.", await cut.innerText().catch(() => "missing"));
    // The way out is classed a router and is no device to act on: choosing by role leaves it out.
    const out = panel.locator(".cv-discover-table tbody tr", { hasText: "203.0.113.1" });
    check("the way out is listed as one, unticked", (await out.count()) === 1 && /Way out/.test(await out.innerText()) && /The way out: named by a default route/.test((await out.locator('[data-cell="how"]').getAttribute("title")) ?? "") && !(await out.locator('input[type="checkbox"]').isChecked()));
    const byRole = panel.locator("button").filter({ hasText: /^Infrastructure only \(\d+\)$/ }).first();
    check("Infrastructure only does not count the way out", /Infrastructure only \(1\)/.test(await byRole.innerText()), await byRole.innerText());
    await byRole.click();
    await settle(page);
    check("and does not tick it", !(await out.locator('input[type="checkbox"]').isChecked()) && (await panel.locator(".cv-discover-table tbody tr", { hasText: "ACCESS-SW9" }).locator('input[type="checkbox"]').isChecked()));
  }
  const send = panel.locator("button").filter({ hasText: /^Back up \d+$/ }).first();
  check("(the review offers to back up the one device the crawl logged into)", /^Back up 1$/.test((await send.innerText()).trim()), await send.innerText());
  await send.click();
  await settle(page);
  const row = page.locator(".cv-discover-table tbody tr", { has: page.locator('td.cv-mono:text-is("192.0.2.99")') });
  check("a device sent from the review to be backed up is listed there, ticked, though not drawn",
    (await row.count()) === 1 && (await page.locator('input[aria-label="Back up ACCESS-SW9"]').isChecked().catch(() => false)),
    `${await row.count()} row(s)`);
  await panel.locator("label", { hasText: "Username" }).first().locator("input").fill("reader");
  await panel.locator("label", { hasText: "Password" }).first().locator("input").fill("not-a-real-password");
  await settle(page);
  const go = page.locator(".cv-discover-run button.cv-btn-start").first();
  check("and the button counts what is there", /^Back up 1$/.test((await go.innerText()).trim()) && !(await go.isDisabled()), await go.innerText());
  const before = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "start_backup").length);
  await go.click().catch(() => undefined);
  await settle(page);
  const sent = await page.evaluate((n) => window.__calls.filter((c) => c.cmd === "start_backup").slice(n).at(-1)?.args, before);
  check("pressing it backs the device up", sent?.input?.targets?.length === 1 && sent.input.targets[0].address === "192.0.2.99",
    JSON.stringify(sent?.input?.targets ?? null));
  check("over SSH unless something else is chosen", sent?.input?.transport === "ssh", JSON.stringify(sent?.input?.transport));

  // The first run is over before anything is changed for the next.
  await page.evaluate(() => {
    window.__cvEmit("corelens://backup", { kind: "started", value: { devices: 1 } });
    window.__cvEmit("corelens://backup", { kind: "finished", value: { saved: 0, failed: 0, cancelled: false } });
  });
  await settle(page);
  // Telnet for a backup, only by name, with what it costs said beside it.
  const how = panel.locator('[data-field="backup-transport"]');
  check("a backup offers SSH, SSH then telnet, and telnet",
    JSON.stringify(await how.locator("option").evaluateAll((o) => o.map((x) => x.value))) === '["ssh","sshThenTelnet","telnet"]');
  check("with no warning while it is SSH", (await panel.locator('[data-hint="backup-telnet"]').count()) === 0);
  await how.selectOption("telnet");
  await settle(page);
  check("choosing telnet says it is clear text", /clear text/.test(await panel.locator('[data-hint="backup-telnet"]').innerText().catch(() => "")));
  const again = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "start_backup").length);
  await page.locator(".cv-discover-run button.cv-btn-start").first().click().catch(() => undefined);
  await settle(page);
  const overTelnet = await page.evaluate((n) => window.__calls.filter((c) => c.cmd === "start_backup").slice(n).at(-1)?.args, again);
  check("and the run is sent over telnet", overTelnet?.input?.transport === "telnet", JSON.stringify(overTelnet?.input ?? null));
  await page.evaluate(() => {
    window.__cvEmit("corelens://backup", { kind: "started", value: { devices: 1 } });
    window.__cvEmit("corelens://backup", { kind: "finished", value: { saved: 0, failed: 0, cancelled: false } });
  });
  await settle(page);
}

// ------------------------------------- a device read in part, on the diagram
// The switch above was cut by the time allowed for one device. Drawn, it
// says so in the review and in the inspector, beside what was read.
{
  await page.locator(".cv-panel .cv-tabs button", { hasText: "Discover devices" }).first().click();
  await settle(page);
  await page.locator("button").filter({ hasText: /^Add .* to diagram$/ }).last().click();
  await settle(page);
  const review = page.locator(".cv-reconcile");
  const said = await review.locator("li", { hasText: "ACCESS-SW9" }).first().innerText().catch(() => "");
  check("the review says the device was read in part", /Read in part: the time allowed for one device ran out\. Not read: MAC table\./.test(said), said);
  await review.locator("button", { hasText: /^Apply \d+ changes?$/ }).click();
  await settle(page);
  const id = await page.evaluate(() => window.__cvStore.getState().doc.pages[0].nodes.find((n) => n.data.label === "ACCESS-SW9")?.id ?? null);
  // As a click does: this device and no other, whatever Apply left selected.
  await page.evaluate((n) => window.__cvStore.getState().selectOnly(n, null), id);
  await settle(page);
  const insp = page.locator(".cv-inspector");
  const statusTab = insp.locator('.cv-inspector-tabs button[role="tab"]', { hasText: /^Status$/ });
  if ((await statusTab.count()) === 1) await statusTab.click();
  await settle(page);
  const status = (await insp.locator('[data-region="device-status"]').innerText().catch(() => "")).replace(/\s+/g, " ");
  check("the inspector says so too, on the device's Status tab", !!id && /Last read Read in part: the time allowed for one device ran out\. Not read: MAC table\./.test(status), `${id} | ${status} | ${(await insp.innerText().catch(() => "no inspector")).slice(0, 200)}`);
}

await browser.close();
console.log(failures === 0 ? "\nall checks passed" : `\n${failures} check(s) failed`);
process.exit(failures === 0 ? 0 : 1);
