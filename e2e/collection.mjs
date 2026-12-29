// The collector's runs under Discover's Advanced step, which was the
// Collect tab: the plan preview per device (recognised as, each command
// with its gate, parser and tables; each skip with its reason), the
// command log with status, duration and rows, a kept reply, and the tables
// a run filled; and the collector's options there, sent with Discover's
// own runs, Collect again through Discover's form, and captured output
// imported. Stubbed backend. Invented names and documentation addresses.
import { chromium, settle } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const project = {
  meta: { id: "collect", name: "Collect", customer: "", site: "", ticket: "", engineer: "", description: "", createdAt: NOW, updatedAt: NOW, archived: false },
  documentVersion: 1,
  document: { nodes: [], edges: [], probes: [], canvas: {} },
};
// What a live run was pointed at, kept with it: logins by vault id only.
const scope = { targets: "192.0.2.10", port: 22, lightOnly: false, credentialId: "cred-ssh", loginClasses: [], hopThrough: false, follow: { maxHops: 2, maxDevices: 50, subnetLimit: "10.20.0.0/24" }, fallbackCredentialIds: [], scanSubnets: [], legacySshHosts: [], bindings: [{ scope: "subnet", value: "192.0.2.0/24", credentialId: "cred-ssh" }] };
const runs = [
  { id: "col-1", projectId: "collect", seed: "192.0.2.10", startedMs: NOW, finishedMs: NOW + 9000, status: "finished", planOnly: false, diagnosticDir: "/tmp/diag", source: "live", devices: 1, scope },
  // An earlier run to compare with.
  { id: "col-0", projectId: "collect", seed: "192.0.2.10", startedMs: NOW - 86400000, finishedMs: NOW - 86391000, status: "finished", planOnly: false, diagnosticDir: null, source: "live", devices: 1, scope },
];
// What run_diff answers for col-0 → col-1.
const runDiff = {
  changes: [
    { kind: "device", change: "new", subject: "SW-C", before: "", after: "WS-C2960X-24TS-L" },
    { kind: "link", change: "lost", subject: "SW-A Gi1/0/1 — SW-B Gi1/0/2", before: "cdp, confidence 1.0", after: "" },
    { kind: "route", change: "changed", subject: "SW-A 203.0.113.0/24", before: "S via 198.51.100.9", after: "S via 198.51.100.13" },
  ],
  counts: [
    { kind: "device", new: 1, lost: 0, changed: 0 }, { kind: "link", new: 0, lost: 1, changed: 0 }, { kind: "neighbor", new: 0, lost: 0, changed: 0 },
    { kind: "routing_neighbor", new: 0, lost: 0, changed: 0 }, { kind: "route", new: 0, lost: 0, changed: 1 }, { kind: "overlay", new: 0, lost: 0, changed: 0 },
  ],
};
const detail = {
  run: runs[0],
  devices: [{
    deviceId: "dev-192-0-2-10", host: "192.0.2.10", os: "cisco_ios", role: "switch", caps: ["switching", "cdp", "lldp", "ospf", "routing"], versionText: "Cisco IOS Software", prompt: "SW-A#", contextKind: null, contexts: [], failure: null, log: [],
    plan: {
      steps: [
        { id: "show_version", cmd: "show version", gate: "always", because: [], parser: "textfsm:cisco_ios_show_version", feeds: ["device"], weight: "light", timeout: 30, verified: "lab", context: null, scope: null },
        { id: "show_ip_ospf_neighbor", cmd: "show ip ospf neighbor", gate: "cap.ospf", because: ["cap.ospf"], parser: "textfsm:cisco_ios_show_ip_ospf_neighbor", feeds: ["routing_neighbor"], weight: "light", timeout: 30, verified: "lab", context: null, scope: null },
        { id: "show_running_config", cmd: "show running-config", gate: "always", because: [], parser: "raw", feeds: ["raw_config"], weight: "heavy", timeout: 120, verified: "docs", context: null, scope: null },
      ],
      skipped: [{ id: "show_bgp_all_summary", cmd: "show bgp all summary", reason: "gate `cap.bgp` is not met" }],
    },
    collectedAt: NOW,
  }],
  log: [
    { deviceId: "dev-192-0-2-10", seq: 1, stepId: "show_ip_protocols", cmd: "show ip protocols", kind: "probe", contextKind: null, contextName: null, gate: "", parser: "regex", feeds: [], status: "ok", durationMs: 40, rows: 2, rawRef: "192.0.2.10/001-show-ip-protocols.txt", error: null, verified: null },
    { deviceId: "dev-192-0-2-10", seq: 2, stepId: "show_version", cmd: "show version", kind: "command", contextKind: null, contextName: null, gate: "always", parser: "textfsm:cisco_ios_show_version", feeds: ["device"], status: "ok", durationMs: 120, rows: 1, rawRef: "192.0.2.10/002-show-version.txt", error: null, verified: "lab", shadow: "mismatch", shadowDetail: "row 0 field uptime: \"3 weeks\" vs \"3 weeks, 2 days\"", engine: "sidecar" },
    { deviceId: "dev-192-0-2-10", seq: 3, stepId: "show_ip_ospf_neighbor", cmd: "show ip ospf neighbor", kind: "command", contextKind: null, contextName: null, gate: "cap.ospf", parser: "textfsm:cisco_ios_show_ip_ospf_neighbor", feeds: ["routing_neighbor"], status: "unsupported", durationMs: 30, rows: 0, rawRef: null, error: "rejected by device", verified: "lab" },
  ],
  tables: [["device", 1], ["interface", 0], ["arp", 3], ["routing_neighbor", 0]],
};
// The run before it as this version makes one: every command carried by
// the one session engine, and no reply read by two parsers. The detail
// above is a run an earlier version kept: its second command went through
// that version's Python session engine and was read by two parsers.
const plainDetail = { ...detail, run: runs[1], log: detail.log.map((line) => ({ ...line, shadow: null, shadowDetail: null, engine: "rust" })) };
// What collection_topology answers — two switches, one cable seen
// from both ends, the firewall placed by MAC, one finding; and two things
// that are no cables: the firewall's way out, the next hop of its default
// route, and a switch it manages with no port named.
const topology = {
  crawlRunId: "topo-col-1",
  // What the run's tables named and nothing followed.
  leftOut: { deviceLimit: null, notFollowed: [], unreached: [
    { address: "192.0.2.7", kind: "routingNeighbor", detail: "OSPF", seenOn: "SW-A" },
    { address: "192.0.2.30", kind: "networkVendor", detail: "Cisco Systems", seenOn: "SW-A" },
    { address: "198.51.100.61", kind: "networkVendor", detail: "Example Networks", seenOn: "SW-B" },
    { address: "198.51.100.62", kind: "networkVendor", detail: "Example Networks", seenOn: "SW-B" },
    { address: "10.40.0.0/24", kind: "uncoveredPrefix", detail: "O", seenOn: "SW-A" },
  ] },
  devices: [
    { hostname: "SW-A", address: "192.0.2.10", addresses: [{ ip: "192.0.2.10", interface: null, isManagement: true }], probeTarget: "192.0.2.10", class: "switch", platform: "WS-C2960X-24TS-L", serial: "FAKE0000001", version: "15.2(4)E7", neighbors: [{ deviceId: "SW-B", shortName: "SW-B", addresses: [{ ip: "192.0.2.11", interface: null, isManagement: true }], localInterface: "Gi1/0/1", remoteInterface: "Gi1/0/2", platform: null, capabilities: [], version: null, class: "switch", discoveredBy: "cdp", serial: null, chassisId: null, vendor: null }], hops: 0, reachedBy: "ssh", attached: [{ mac: "000000000301", port: "Gi1/0/5", address: "192.0.2.254", vendor: null, hostname: "FW-1", class: "firewall", portPopulation: 1, vlan: null }], portChannels: [], defaultNextHop: null, stack: null, routes: [], dnsName: null, evidence: {} },
    { hostname: "SW-B", address: "192.0.2.11", addresses: [{ ip: "192.0.2.11", interface: null, isManagement: true }], probeTarget: "192.0.2.11", class: "switch", platform: null, serial: null, version: null, neighbors: [{ deviceId: "SW-A", shortName: "SW-A", addresses: [{ ip: "192.0.2.10", interface: null, isManagement: true }], localInterface: "Gi1/0/2", remoteInterface: "Gi1/0/1", platform: null, capabilities: [], version: null, class: "switch", discoveredBy: "cdp", serial: null, chassisId: null, vendor: null }], hops: 0, reachedBy: "ssh", attached: [], portChannels: [], defaultNextHop: null, stack: null, routes: [], dnsName: null, evidence: {} },
    { hostname: "FW-1", address: "192.0.2.254", addresses: [{ ip: "192.0.2.254", interface: null, isManagement: true }], probeTarget: "192.0.2.254", class: "firewall", platform: null, serial: null, version: null, neighbors: [{ deviceId: "203.0.113.1", shortName: "203.0.113.1", addresses: [{ ip: "203.0.113.1", interface: null, isManagement: true }], localInterface: "wan1", remoteInterface: null, platform: null, capabilities: [], version: null, class: "router", discoveredBy: "defaultRoute", serial: null, chassisId: "025e00009901", vendor: null }], managed: [{ deviceId: "FSWFAKE0000001", shortName: "FSWFAKE0000001", addresses: [{ ip: "192.0.2.203", interface: null, isManagement: true }], localInterface: null, remoteInterface: null, platform: null, capabilities: [], version: null, class: "switch", discoveredBy: "fortiLink", serial: null, chassisId: null, vendor: null }], hops: 1, reachedBy: "ssh", attached: [], portChannels: [], defaultNextHop: "203.0.113.1", stack: null, routes: [], dnsName: null, evidence: {} },
  ],
  notVisited: [
    { deviceId: "FSWFAKE0000001", shortName: "FSWFAKE0000001", addresses: [{ ip: "192.0.2.203", interface: null, isManagement: true }], localInterface: null, remoteInterface: null, platform: null, capabilities: [], version: null, class: "switch", discoveredBy: "fortiLink", serial: null, chassisId: null, vendor: null },
    { deviceId: "203.0.113.1", shortName: "203.0.113.1", addresses: [{ ip: "203.0.113.1", interface: null, isManagement: true }], localInterface: null, remoteInterface: null, platform: null, capabilities: [], version: null, class: "router", discoveredBy: "defaultRoute", serial: null, chassisId: "025e00009901", vendor: null },
  ],
  graph: {
    nodes: [
      { id: "n-a", name: "SW-A", kind: "collected", os: "cisco_ios", role: "switch", model: null, stack_kind: null, members: [], pair: null, mgmt_ip: "192.0.2.10" },
      { id: "n-b", name: "SW-B", kind: "collected", os: "cisco_ios", role: "switch", model: null, stack_kind: null, members: [], pair: null, mgmt_ip: "192.0.2.11" },
      { id: "n-fw", name: "FW-1", kind: "collected", os: "cisco_asa", role: "firewall", model: null, stack_kind: null, members: [], pair: null, mgmt_ip: "192.0.2.254" },
      { id: "p-192.0.2.203", name: "FSWFAKE0000001", kind: "neighbor", os: null, role: "switch", model: null, stack_kind: null, members: [], pair: null, mgmt_ip: "192.0.2.203" },
      { id: "w-203.0.113.1", name: "203.0.113.1", kind: "way_out", os: null, role: "router", model: null, stack_kind: null, members: [], pair: null, mgmt_ip: "203.0.113.1" },
    ],
    links: [
      { a: { node: "n-a", port: "GigabitEthernet1/0/1" }, b: { node: "n-b", port: "GigabitEthernet1/0/2" }, kind: "cdp", confidence: 1.0, both_directions: true, bundle: null, evidence: [{ device: "dev-a", command: "show_cdp_neighbors_detail", note: "CDP says SW-B on Gi1/0/1 is Gi1/0/2" }, { device: "dev-b", command: "show_cdp_neighbors_detail", note: "CDP says SW-A on Gi1/0/2 is Gi1/0/1" }] },
      { a: { node: "n-a", port: "GigabitEthernet1/0/5" }, b: { node: "n-fw", port: null }, kind: "inferred_mac", confidence: 0.6, both_directions: false, bundle: null, evidence: [{ device: "dev-a", command: "show_mac_address_table", note: "MAC 000000000301 of FW-1 learned on GigabitEthernet1/0/5 (1 MAC on that port); no CDP/LLDP neighbour there" }] },
      { a: { node: "n-fw", port: "wan1" }, b: { node: "w-203.0.113.1", port: null }, kind: "default_route", confidence: 0.7, both_directions: false, bundle: null, evidence: [{ device: "dev-fw", command: "get_router_info_routing_table_all", note: "The default route of FW-1 leaves by 203.0.113.1 on wan1, a public address: the provider's router, drawn as the way out and not collected" }] },
    ],
    managed: [{ controller: "n-fw", node: "p-192.0.2.203", kind: "fortilink", via: "fortilink", evidence: [{ device: "dev-fw", command: "execute_switch_controller_get_conn_status", note: "FW-1 lists FSWFAKE0000001 as a device it manages over fortilink; it names no port, so this is not a cable" }] }],
    l3: [{ a: "n-a", a_if: "Vlan10", b: "n-fw", b_if: "inside", subnet: "192.0.2.0/24", confirmed_by: [], confidence: 0.4 }],
    overlays: [],
    endpoints: [],
    findings: [{ kind: "bundle_member_unseen", note: "Port-channel1 on SW-A lists 2 members; a neighbour was seen on 1", nodes: ["n-a"] }],
  },
};
const arpRows = [
  { _device: "dev-192-0-2-10", _command: "show_ip_arp", ip: "192.0.2.1", mac: "0000.0000.0001", interface: "Vlan10", age: "0" },
  { _device: "dev-192-0-2-10", _command: "show_ip_arp", ip: "192.0.2.2", mac: "0000.0000.0002", interface: "Vlan10", age: "3" },
  { _device: "dev-192-0-2-10", _command: "show_ip_arp", ip: "192.0.2.3", mac: "0000.0000.0003", interface: "Vlan20", age: "-" },
];

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1600, height: 1000 } });
// Discover's form is four steps; the engine, a dry run, the SNMP walks,
// the collector's options and its runs (the old Collect tab) are under
// Advanced, folded.
const advanced = async () => {
  const d = page.locator("details.cv-discover-advanced");
  if (!(await d.evaluate((el) => el.open))) { await d.locator("summary").click(); await settle(page); }
};
await page.addInitScript(({ p, r, d, pd, a, tp, rd }) => {
  const listeners = {}, callbacks = {};
  let next = 1;
  window.__calls = [];
  // Events to the page, as the collector emits them: to every listener of
  // the channel, as the backend's events reach each one that asked.
  window.__cvEmit = (event, payload) => {
    for (const id of listeners[event] ?? []) if (callbacks[id]) callbacks[id]({ event, id, payload });
  };
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__TAURI_INTERNALS__ = {
    transformCallback(cb) { const id = next++; callbacks[id] = cb; return id; },
    invoke(cmd, args = {}) {
      window.__calls.push({ cmd, args });
      if (cmd === "plugin:event|listen") { (listeners[args.event] ??= []).push(args.handler); return Promise.resolve(next++); }
      const meta = { id: p.meta.id, name: p.meta.name, customer: "", site: "", ticket: "", engineer: "", description: "", created_at: p.meta.createdAt, updated_at: p.meta.updatedAt, archived: false };
      if (cmd === "list_projects") return Promise.resolve([meta]);
      if (cmd === "load_project") return Promise.resolve({ meta, document_version: p.documentVersion, document: p.document });
      window.__settings = window.__settings ?? { welcomeSeen: "1" };
      if (cmd === "get_settings") return Promise.resolve({ ...window.__settings });
      if (cmd === "app_info") return Promise.resolve({ version: "2.24.0", dataDir: "/nowhere", documentVersion: 1 });
      if (cmd === "set_setting") {
        if (args.value === null || args.value === undefined) delete window.__settings[args.key];
        else window.__settings[args.key] = args.value;
        return Promise.resolve();
      }
      // Built again once a link was entered by hand: the builder draws it
      // over the CDP cable on that port, marked as entered by hand.
      // `__holdTopology`: the builder has not answered yet; `__releaseTopology()` lets it.
      // `__partial`: the run was stopped on two devices, which are read in
      // part, and a firewall had refused its enable password.
      if (cmd === "collection_topology" && window.__holdTopology) {
        const built = window.__partial ? { ...tp, devices: [{ ...tp.devices[0], neighbors: [], attached: [], incomplete: { reason: "stopped", notRead: ["routes", "spanning tree"] } },
          { ...tp.devices[1], hostname: "SW-CUT-2", neighbors: [], attached: [], incomplete: { reason: "stopped", notRead: ["routes", "spanning tree", "VRFs"] } },
          { ...tp.devices[0], hostname: "FW-EXAMPLE-1", address: "192.0.2.13", probeTarget: "192.0.2.13", addresses: [], class: "unknown", platform: null, serial: null, version: null, neighbors: [], attached: [], reachedBy: "reported", refused: "enable" }], notVisited: [] } : tp;
        return new Promise((resolve) => { window.__releaseTopology = () => resolve(built); });
      }
      if (cmd === "collection_topology") return Promise.resolve(window.__settings.manualLinks ? { ...tp, graph: { ...tp.graph, links: [{ a: { node: "n-a", port: "GigabitEthernet1/0/1" }, b: { node: "n-fw", port: "GigabitEthernet1/2" }, kind: "manual", confidence: 1.0, both_directions: true, bundle: null, evidence: [{ device: "", command: "", note: "Entered by hand; it replaces what discovery drew on these ports" }] }, tp.graph.links[1]] } } : tp);
      if (cmd === "pick_export_target") return Promise.resolve({ token: "t-diff", path: `/tmp/${args.filename}` });
      if (cmd === "vault_status") return Promise.resolve({ exists: true, unlocked: true, credentials: 1, minimumPassphrase: 12, keptInKeychain: false });
      if (cmd === "list_credentials") return Promise.resolve([
        { id: "cred-ssh", label: "reader", kind: "ssh", username: "reader", detail: "", hasSecondSecret: false },
        // An API login, offered only where an API login is asked for.
        { id: "cred-api", label: "fmc reader", kind: "api", username: "reader", detail: "", hasSecondSecret: false },
        // An SNMP login, for the fallback.
        { id: "cred-snmp", label: "snmp reader", kind: "snmp", username: "", detail: "", hasSecondSecret: false },
      ]);
      if (cmd === "list_collection_runs") return Promise.resolve(window.__runs ?? r);
      // The plain comparison of two runs, as the timeline shows it.
      // `__holdCompare`: a comparison has not answered yet; `__releaseCompare()` lets it.
      if ((cmd === "run_diff" || cmd === "what_changed") && window.__holdCompare) {
        window.__holdCompare = false;
        return new Promise((resolve, reject) => { window.__releaseCompare = () => (cmd === "run_diff" ? this.invoke(cmd, args).then(resolve) : reject(new Error("No run is marked as working; mark one or name it."))); });
      }
      if (cmd === "run_diff") {
        const known = args.before === "col-0" && args.after === "col-1";
        return Promise.resolve({ before: { id: args.before, source: "live", atKind: "reply" }, after: { id: args.after, source: "live", atKind: "reply" }, citedTo: "command", changes: known ? rd.changes : [], counts: known ? rd.counts : [], facts: [], notVisited: [], coverage: [], withheld: [] });
      }
      // The timeline lists the same runs, newest first: it is where a run is chosen.
      // `__timeline`: "hang" never answers, a message fails with it.
      if (cmd === "run_timeline" && window.__timeline === "hang") return new Promise(() => {});
      if (cmd === "run_timeline" && window.__timeline) return Promise.reject(new Error(window.__timeline));
      if (cmd === "run_timeline") return Promise.resolve({ runs: (window.__runs ?? r).map((run) => ({ id: run.id, startedMs: run.startedMs, finishedMs: run.finishedMs, status: run.status, source: run.source, planOnly: run.planOnly, devices: run.devices, mark: null, changes: null })), pinned: 0, maxPinned: 10, keptRuns: 0 });
      // `__detail`: another answer for the newest run, where a check below asks for one.
      if (cmd === "collection_run") return Promise.resolve(args.id === "col-0" ? pd : (window.__detail ?? d));
      if (cmd === "collection_table") return Promise.resolve(args.table === "arp" ? a : []);
      if (cmd === "collection_raw") return Promise.resolve("Cisco IOS Software, C2960X Software\nnot-a-real-secret was <removed-by-corelens>");
      // A run id of its own where a check below asks for one.
      // `__holdStart`: it is still starting, kept waiting by something else; Stop ends that wait.
      if (cmd === "start_collection" && window.__holdStart) {
        return new Promise((_, reject) => { window.__stopStart = () => reject(new Error("The discovery was stopped before it began. No device was contacted and no run was kept.")); });
      }
      if (cmd === "start_collection") return Promise.resolve(window.__nextRun ?? "col-2");
      // Captured output read into a run of its own.
      if (cmd === "import_captures") return Promise.resolve("imp-0");
      // The folder picker: what it is asked, and the folder it hands back.
      if (cmd === "plugin:dialog|open") return Promise.resolve(window.__picked ?? null);
      return Promise.resolve([]);
    },
  };
}, { p: project, r: runs, d: detail, pd: plainDetail, a: arpRows, tp: topology, rd: runDiff });

page.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));
await page.goto(URL, { waitUntil: "networkidle" });
await settle(page);
await page.locator(".cv-project-open").first().click();
await settle(page);
await page.locator(".cv-panel .cv-tabs button", { hasText: "Discover devices" }).click();
await advanced();
await page.waitForSelector('[data-region="collect"]');
const region = page.locator('[data-region="collect"]');
// A run is chosen on the run timeline, and nowhere else.
const timelineRegion = region.locator('[data-region="run-timeline"]');
const runRow = (id) => timelineRegion.locator(`li[data-run="${id}"]`);
const chooseRun = (id) => runRow(id).locator(".cv-timeline-run").click();
const runInFocus = (id) => runRow(id).locator('.cv-timeline-run[aria-pressed="true"]').waitFor().catch(() => {});
await timelineRegion.locator("li[data-run]").first().waitFor();
check("the Collect tab opens with its help and its runs to pick on the run timeline", await region.locator("p.cv-help").first().isVisible() && (await timelineRegion.locator("li[data-run]").count()) === 2);
check("the timeline is the one place a run is chosen: no list of runs beside it", (await region.locator('[data-region="collect-runs"]').count()) === 0 && (await region.locator("select", { has: page.locator('option[value="col-1"]') }).count()) === 0);

// The timeline counts changes for every pair of runs before it answers. While
// it has not, and after it failed, the runs are still rows and can be chosen.
const timelineAgain = async (state) => {
  await page.evaluate((x) => { window.__timeline = x; }, state);
  await page.locator(".cv-panel .cv-tabs button", { hasText: "Backups" }).click();
  await settle(page);
  await page.locator(".cv-panel .cv-tabs button", { hasText: "Discover devices" }).click();
  await advanced();
  await timelineRegion.locator("li[data-run]").first().waitFor();
};
for (const [state, what] of [["hang", "while the timeline has not answered"], ["The catalogs could not be read", "after the timeline failed"]]) {
  await timelineAgain(state);
  check(`${what}, the listed runs are rows, their changes not counted and their marks not offered`, (await timelineRegion.locator("li[data-run]").count()) === 2 && /not counted yet/.test(await runRow("col-1").locator('[data-field="changes"]').innerText()) && (await runRow("col-1").locator('[data-action="mark-good"]').isDisabled()) && (await runRow("col-1").locator('[data-action="pin"]').isDisabled()));
  await chooseRun("col-1");
  await page.waitForSelector('[data-region="collect-log"]');
  check(`${what}, a run is chosen and its log, its devices and Collect again are there`, (await region.locator('[data-region="collect-devices"]').count()) === 1 && (await timelineRegion.locator('[data-action="collect-again"]').count()) === 1);
}
check("and the failure is said", ((await timelineRegion.locator(".cv-problem").textContent()) ?? "").includes("The catalogs could not be read"));
await timelineAgain(null);
await runRow("col-1").locator('[data-field="changes"]', { hasText: /since the run before|no earlier run that finished/ }).waitFor();
check("once the timeline answers, the marks are offered", !(await runRow("col-1").locator('[data-action="pin"]').isDisabled()));

// A run this version made: one session engine carried every command, so
// its command log has no column for which one.
await chooseRun("col-0");
await page.waitForSelector('[data-region="collect-log"]');
{
  const plainLog = region.locator('[data-region="collect-log"]');
  check("the command log of a run this version made has no session engine column",
    (await plainLog.locator("tbody tr").count()) === 3 && (await plainLog.locator('[data-column="earlier-engine"]').count()) === 0 && !/Session engine|Python|rust/i.test((await plainLog.textContent()) ?? ""), (await plainLog.locator("thead").textContent()) ?? "");
}

// A run an earlier version kept, shown from here on: the column is there.
await chooseRun("col-1");
await page.waitForSelector('[data-region="collect-log"] th[data-column="earlier-engine"]');
await page.waitForSelector('[data-region="collect-devices"]');
const deviceRow = region.locator('[data-region="collect-devices"] tbody tr').first();
check("the device row says what it was recognised as, by the platform's name, and what it can do", (await deviceRow.textContent()).includes("Cisco IOS / IOS-XE") && !(await deviceRow.textContent()).includes("cisco_ios") && (await deviceRow.textContent()).includes("switching, CDP, LLDP, OSPF, routing"), await deviceRow.textContent());
check("and that it was collected", ((await deviceRow.locator("td").last().textContent()) ?? "").trim() === "collected");
// A run that only planned read nothing from its devices: each is planned, not collected.
{
  const chooseAgain = async () => {
    await chooseRun("col-0");
    await page.waitForFunction(() => document.querySelectorAll('[data-region="collect-log"] th[data-column="earlier-engine"]').length === 0);
    await chooseRun("col-1");
    await page.waitForSelector('[data-region="collect-log"] th[data-column="earlier-engine"]');
  };
  await page.evaluate((d) => { window.__detail = { ...d, run: { ...d.run, planOnly: true } }; }, detail);
  await chooseAgain();
  const outcome = ((await deviceRow.locator("td").last().textContent()) ?? "").trim();
  check("a device of a run that only planned is said to be planned, not collected", outcome === "planned", outcome);
  // A device that failed says why, in words and with what its session said.
  await page.evaluate((d) => {
    window.__detail = { ...d, devices: d.devices.map((x, i) => (i === 0 ? { ...x, failure: "error", log: ["opening the session", "the address could not be read: 192.0.2.10192.0.2.11"] } : x)) };
  }, detail);
  await chooseAgain();
  const failedOutcome = ((await deviceRow.locator("td").last().textContent()) ?? "").trim();
  check("a device that failed says why, not only its code", failedOutcome.includes("its session could not be opened") && failedOutcome.includes("the address could not be read: 192.0.2.10192.0.2.11"), failedOutcome);
  // One that refused the enable password says that, and gives the line of
  // its log that says so, which is the last; nothing is put in its mouth.
  await page.evaluate((d) => {
    window.__detail = { ...d, devices: d.devices.map((x, i) => (i === 0 ? { ...x, failure: "enable_refused", log: ["host key seen for the first time and now remembered: SHA256:example", "192.0.2.10 did not accept the secret for privilege_exec"] } : x)) };
  }, detail);
  await chooseAgain();
  const refusedOutcome = ((await deviceRow.locator("td").last().textContent()) ?? "").trim();
  check("a device that refused the enable password says that and not that its login was refused", refusedOutcome.startsWith("the enable password was refused") && refusedOutcome.includes("did not accept the secret") && !/it said|host key/.test(refusedOutcome), refusedOutcome);
  await page.evaluate(() => { window.__detail = undefined; });
  await chooseAgain();
}

const plan = region.locator('[data-region="collect-plan"]');
const planRows = plan.locator(":scope > .cv-run-scroll tbody tr");
{
  const second = await planRows.nth(1).locator("td").allTextContents();
  check("the plan preview lists each command with why it is sent, what reads it and the tables it feeds, in words",
    (await planRows.count()) === 3 && second[1] === "OSPF" && second[2] === "TextFSM template" && second[3] === "routing neighbour" && !/cap\.|textfsm:|raw_config/.test(await plan.locator(".cv-run-scroll").textContent()), JSON.stringify(second));
  check("which condition and which template stay behind the words",
    (await planRows.nth(1).locator("td").nth(1).getAttribute("title")) === "cap.ospf" && (await planRows.nth(1).locator("td").nth(2).getAttribute("title")) === "textfsm:cisco_ios_show_ip_ospf_neighbor");
}
check("the plan preview counts what will be sent and what was skipped", (await plan.locator("p.cv-help").textContent()).includes("3 commands will be sent") && (await plan.locator("p.cv-help").textContent()).includes("1 skipped"));
await plan.locator("details summary").click();
check("a skipped command says why", (await plan.locator("details").textContent()).includes("asked only of a device with: BGP"));
check("light before heavy in the preview", (await planRows.nth(2).textContent()).includes("show running-config"));

const log = region.locator('[data-region="collect-log"]');
check("the command log shows status, rows and duration per command", (await log.locator("tbody tr").count()) === 3 && (await log.locator("tbody tr").nth(1).textContent()).includes("120 ms") && (await log.locator("tbody tr").nth(2).textContent()).includes("not known to the device") && !(await log.textContent()).includes("unsupported"));
// Docked down the right, the plan and the log are wider than the dock: each
// scrolls in a frame of its own, and the form stays where it is.
{
  await page.evaluate(() => { const s = window.__cvStore.getState(); s.setDockPlacement("crawl", "right"); });
  await settle(page);
  const wide = await page.evaluate(() => {
    const form = document.querySelector(".cv-panel .cv-discover-scroll");
    const frame = (region) => { const f = document.querySelector(`[data-region="${region}"] .cv-run-scroll`); return { wide: f.scrollWidth, shown: f.clientWidth, high: f.clientHeight, y: getComputedStyle(f).overflowY }; };
    return { form: form.scrollWidth, shown: form.clientWidth, plan: frame("collect-plan"), log: frame("collect-log"), half: window.innerHeight * 0.45 };
  });
  check("the plan and the command log scroll sideways in frames of their own, not the whole form", wide.form <= wide.shown + 1 && wide.plan.wide > wide.plan.shown && wide.log.shown <= wide.shown, JSON.stringify(wide));
  check("and no frame is taller than the dock shows", wide.plan.y === "auto" && wide.log.y === "auto" && wide.plan.high <= wide.half + 1 && wide.log.high <= wide.half + 1, JSON.stringify(wide));
  await page.evaluate(() => { const s = window.__cvStore.getState(); s.setDockPlacement("crawl", "bottom"); });
  await settle(page);
}
check("a failure keeps its reason", (await log.locator("tbody tr").nth(2).textContent()).includes("rejected by device"));
check("a reply that was not kept says so", (await log.locator("tbody tr").nth(2).textContent()).includes("not kept"));
await log.locator("tbody tr").nth(1).getByRole("button", { name: "Show reply" }).click();
await page.waitForSelector('[data-region="collect-raw"]');
check("a kept reply is read from the run's folder by its reference",
  (await region.locator('[data-region="collect-raw"] pre').textContent()).includes("<removed-by-corelens>")
  && (await page.evaluate(() => window.__calls.some((c) => c.cmd === "collection_raw" && c.args.runId === "col-1" && c.args.rawRef === "192.0.2.10/002-show-version.txt"))));

const tables = region.locator('[data-region="collect-tables"]');
check("only tables with rows are offered", (await tables.locator("button").count()) === 2 && (await tables.textContent()).includes("ARP · 3 rows"), await tables.textContent());
await tables.getByRole("button", { name: /^ARP/ }).click();
await page.waitForSelector('[data-region="collect-table"]');
check("a table shows its rows by column", (await region.locator('[data-region="collect-table"] tbody tr').count()) === 3 && (await region.locator('[data-region="collect-table"] thead').textContent()).includes("MAC"));

// A run kept by an earlier version: its command log says which session
// engine carried a command, the earlier Python one by a name a person can
// read, and what two parsers made of a reply where they were compared.
const versionRow = region.locator('[data-region="collect-log"] tbody tr').nth(1);
check("the command log of a run an earlier version kept has a session engine column", (await log.locator('thead th[data-column="earlier-engine"]').count()) === 1 && ((await log.locator('thead th[data-column="earlier-engine"]').textContent()) ?? "") === "Session engine", (await log.locator("thead").textContent()) ?? "");
check("it names the earlier Python session engine as that, never by the word the run holds", ((await versionRow.locator('td[data-column="earlier-engine"]').textContent()) ?? "").includes("Python (earlier version)") && !/sidecar/i.test((await log.textContent()) ?? ""), (await versionRow.locator('td[data-column="earlier-engine"]').textContent()) ?? "");
check("the log shows a mismatch, with what differed on hover", (await versionRow.textContent()).includes("mismatch") && (await versionRow.locator('td[data-column="earlier-engine"]').getAttribute("title")).includes("field uptime"));
check("and marks that line, where the two parsers disagreed", ((await versionRow.locator('td[data-column="earlier-engine"]').getAttribute("class")) ?? "").includes("is-warning"));
check("a line that names no engine is left blank, unmarked", ((await log.locator("tbody tr").nth(0).locator('td[data-column="earlier-engine"]').textContent()) ?? "") === "" && !((await log.locator("tbody tr").nth(0).locator('td[data-column="earlier-engine"]').getAttribute("class")) ?? "").includes("is-warning"));
check("nothing offers to compare two parsers or two session engines any more", (await region.locator("label.cv-check", { hasText: /Shadow the Rust parser|Compare the two session engines/ }).count()) === 0 && (await region.locator('[data-region="collect-shadow"]').count()) === 0);

// The topology — built with the toggles, summarised, its links with evidence, handed to Discover devices.
const topoRegion = region.locator('[data-region="collect-topology"]');
await topoRegion.locator("label.cv-check", { hasText: "Stacks as one node" }).locator("input").uncheck();
await topoRegion.locator("select").selectOption("0.7");
await topoRegion.getByRole("button", { name: "Build topology" }).click();
await page.waitForSelector('[data-region="collect-topology-summary"]');
const built = await page.evaluate(() => window.__calls.find((c) => c.cmd === "collection_topology"));

/** A run as the window names it, and as a file's name carries it: by when
 *  it began, never by the id it is kept under. */
const nameOfRun = (ms) => page.evaluate(async (at) => (await import("/src/lib/runName.ts")).runName(at), ms);
const inFileName = (name) => name.toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "");
const collected = await nameOfRun(runs[0].startedMs);
const topologyFile = `topology-${inFileName(collected)}`;
// The built topology written out, three ways.
for (const [label, ext, needle] of [["Export JSON", "json", '"links"'], ["Export CSV", "csv", "a_device,a_port,b_device"], ["Export markdown", "md", `# Topology from the collection run of ${collected}`]]) {
  await region.locator('[data-region="collect-topology-export"] button', { hasText: label }).click();
  await settle(page);
  const saved = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "save_export").at(-1)?.args ?? null);
  const target = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "pick_export_target").at(-1)?.args ?? null);
  const body = saved ? Buffer.from(saved.contentsB64, "base64").toString("utf8") : "";
  check(`the topology's ${label} writes a .${ext}`, target?.filename === `${topologyFile}.${ext}` && body.includes(needle), `${target?.filename} ${body.slice(0, 80)}`);
  // It said nothing at all: with an export folder set there is no dialog
  // either, so nothing showed that a file had been written.
  const said = await page.evaluate(() => window.__cvStore.getState().statusMessage ?? "");
  check(`and says where the .${ext} went`, said === `Saved /tmp/${topologyFile}.${ext}`, said);
}
// Beside the path, the way to its folder: the folder is opened, never the file.
{
  const show = page.locator('.cv-panel-message [data-action="show-in-folder"]');
  check("a written path has Show in folder beside it", (await show.count()) === 1 && (await show.first().innerText()) === "Show in folder", String(await show.count()));
  await show.first().click();
  await settle(page);
  const opened = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "open_attachment").at(-1)?.args ?? null);
  check("which opens the folder the file is in", opened?.path === `/tmp/${topologyFile}.md` && opened.reveal === true, JSON.stringify(opened));
  // A message that names no file has no such button.
  await page.evaluate(() => window.__cvStore.getState().setStatusMessage("Nothing was written."));
  await settle(page);
  check("a message that names no file has none", (await page.locator('.cv-panel-message', { hasText: 'Nothing was written.' }).count()) >= 1 && (await page.locator('.cv-panel-message [data-action="show-in-folder"]').count()) === 0);
  await page.evaluate(() => window.__cvStore.getState().setStatusMessage(null));
}

// Two runs compared: ticked on the run timeline, the one place two runs
// are compared, with the counts, a row per change, and the export.
{
  check("the tab keeps no second comparison of its own", (await region.locator('[data-region="collect-diff"]').count()) === 0);
  await runRow("col-0").locator("input[type=checkbox]").check();
  await runRow("col-1").locator("input[type=checkbox]").check();
  // While the answer is awaited the button says so, from the press.
  const compareButton = timelineRegion.locator('[data-action="compare-picked"]');
  const sinceButton = timelineRegion.locator('[data-action="since-worked"]');
  await page.evaluate(() => { window.__holdCompare = true; });
  await compareButton.click();
  await settle(page);
  check("Compare says it is comparing until the answer is there, and neither comparison is asked for twice",
    (await compareButton.innerText()).trim() === "Comparing…" && (await compareButton.isDisabled()) && (await sinceButton.isDisabled()), await compareButton.innerText());
  await page.evaluate(() => window.__releaseCompare());
  const diff = timelineRegion.locator('[data-region="run-timeline-diff"]');
  await diff.waitFor();
  await settle(page);
  check("and is itself again with the answer", (await compareButton.innerText()).trim() === "Compare the two ticked runs" && (await compareButton.isEnabled()), await compareButton.innerText());
  await page.evaluate(() => { window.__holdCompare = true; });
  await sinceButton.click();
  await settle(page);
  const waiting = { text: (await sinceButton.innerText()).trim(), off: await sinceButton.isDisabled() };
  await page.evaluate(() => window.__releaseCompare());
  await timelineRegion.locator('[data-region="run-timeline-refusal"]').waitFor();
  check("so does What changed since it last worked", waiting.text === "Comparing…" && waiting.off && (await sinceButton.innerText()).trim() === "What changed since it last worked", JSON.stringify(waiting));
  // Asked here and nowhere below, which the check on Collect again counts on.
  await page.evaluate(() => { window.__calls = window.__calls.filter((c) => c.cmd !== "what_changed"); });
  await compareButton.click();
  await diff.waitFor();
  const asked = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "run_diff").at(-1)?.args ?? null);
  check("Compare asks for the earlier run against the later", asked?.before === "col-0" && asked?.after === "col-1" && !(await page.evaluate(() => window.__calls.some((c) => c.cmd === "collection_diff"))), JSON.stringify(asked));
  const counts = (await diff.locator('[data-region="run-timeline-counts"]').textContent()) ?? "";
  check("the counts say what changed, kind by kind", counts.includes("device: 1 new, 0 gone, 0 changed") && counts.includes("link: 0 new, 1 gone") && !counts.includes("overlay"), counts);
  const rows = diff.locator('[data-region="run-timeline-changes"] tbody tr');
  check("each change is a row, a lost one marked", (await rows.count()) === 3 && ((await rows.nth(1).getAttribute("class")) ?? "").includes("is-warning") && ((await rows.nth(1).textContent()) ?? "").includes("link gone"));
  check("a changed route shows before and after", ((await rows.nth(2).textContent()) ?? "").includes("198.51.100.9") && ((await rows.nth(2).textContent()) ?? "").includes("198.51.100.13"));
  await diff.locator('[data-action="export-diff-md"]').click();
  await settle(page);
  const saved = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "save_export").at(-1)?.args ?? null);
  const target = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "pick_export_target").at(-1)?.args ?? null);
  const body = saved ? Buffer.from(saved.contentsB64, "base64").toString("utf8") : "";
  check("the comparison exports as markdown, named by the two runs", target?.filename === `collection-diff-${inFileName(await nameOfRun(runs.find((r) => r.id === "col-0").startedMs))}-${inFileName(collected)}.md` && !/col-[01]/.test(body) && body.includes("# Collection runs compared") && body.includes("SW-A Gi1/0/1"), `${target?.filename} ${body.slice(0, 120)}`);
  await runRow("col-0").locator("input[type=checkbox]").uncheck();
  await runRow("col-1").locator("input[type=checkbox]").uncheck();
}
check("Build topology sends the run and the toggles", !!built && built.args.runId === "col-1" && built.args.options.collapseStacks === false && built.args.options.minConfidence === 0.7 && built.args.options.collapseBundles === true);
{
  // A way out is no device and no link, and a managed device no link: each is counted apart.
  const summary = (await region.locator('[data-region="collect-topology-summary"]').textContent()) ?? "";
  check("the summary counts devices, links, both-ended and MAC-placed", summary.includes("4 devices, 2 links (1 seen from both ends, 1 placed from MAC or forwarding tables)"), summary);
  check("and the way out and the managed device apart from the links", summary.includes("1 way out named by a default route") && summary.includes("1 device managed with no port named"), summary);
  const out = region.locator('[data-region="collect-topology-ways-out"]');
  const outText = (await out.locator("tbody tr").first().textContent()) ?? "";
  check("the way out is listed as one: the device, the port its default route leaves by and the next hop", (await out.locator("tbody tr").count()) === 1 && outText.includes("FW-1") && outText.includes("wan1") && outText.includes("203.0.113.1") && ((await out.locator("summary").first().textContent()) ?? "").includes("Ways out (1)"), outText);
  const managed = region.locator('[data-region="collect-topology-managed"]');
  const managedText = (await managed.locator("tbody tr").first().textContent()) ?? "";
  check("a managed device is listed under its controller, with how it is managed", (await managed.locator("tbody tr").count()) === 1 && managedText.includes("FW-1") && managedText.includes("FSWFAKE0000001") && managedText.includes("FortiLink"), managedText);
}
check("a finding is shown", (await region.locator('[data-region="collect-topology-findings"]').textContent()).includes("Port-channel1"));
// What the run saw and nothing followed: each candidate with what said so,
// addresses one tick from the seeds, a network to be swept first.
{
  const unreached = topoRegion.locator('[data-region="unreached"][data-place="collect"]');
  await unreached.locator("summary").click();
  const text = (await unreached.textContent()) ?? "";
  check("the candidates are listed by why each is one", text.includes("Routing neighbours (1)") && text.includes("Peers with SW-A over OSPF") && text.includes("registered to Cisco Systems") && text.includes("10.40.0.0/24"), text.slice(0, 300));
  check("an address can be ticked, a routed network cannot", (await unreached.locator('li[data-address="192.0.2.30"] input[type="checkbox"]').count()) === 1 && (await unreached.locator('li[data-address="10.40.0.0/24"] input').count()) === 0);
  const addButton = unreached.locator('[data-action="add-seeds"]');
  check("nothing ticked, nothing to add", await addButton.isDisabled());
  // The seeds are Discover's own: the one form a collection starts from.
  const discoverSeeds = page.locator('section[data-step="seeds"] input.cv-input').first();
  await discoverSeeds.fill("192.0.2.10");
  await unreached.locator('li[data-address="192.0.2.7"] input').check();
  await unreached.locator('li[data-address="192.0.2.30"] input').check();
  await addButton.click();
  const typed = await discoverSeeds.inputValue();
  check("Add as seeds puts the ticked addresses after Discover's seeds, and starts nothing", typed === "192.0.2.10, 192.0.2.7, 192.0.2.30" && !(await page.evaluate(() => window.__calls.some((c) => c.cmd === "start_collection"))), typed);
  check("and says so, naming Discover as what visits them", ((await unreached.locator('[data-hint="seeds-added"]').textContent()) ?? "").includes("2 addresses added to the seeds. Press Discover to visit them."), (await unreached.locator('[data-hint="seeds-added"]').textContent()) ?? "");
  check("the runs view keeps no form of its own", (await region.locator('[data-field="collect-targets"]').count()) === 0 && (await region.getByRole("button", { name: "Start collection" }).count()) === 0 && (await region.getByRole("button", { name: "Preview plan" }).count()) === 0 && (await region.getByRole("button", { name: "Import captures" }).count()) === 0);

  // A kind of several candidates is ticked at once by the box in its heading.
  const makers = unreached.locator('.cv-failure-group[data-kind="networkVendor"]');
  const all = makers.locator('h5 [data-action="pick-group"]');
  const ticks = () => makers.locator("li input").evaluateAll((boxes) => boxes.map((b) => b.checked));
  check("a kind of several addresses has a box in its heading, and a kind of one or of networks has none",
    (await all.count()) === 1 && (await unreached.locator('.cv-failure-group[data-kind="routingNeighbor"] h5 input').count()) === 0 && (await unreached.locator('.cv-failure-group[data-kind="uncoveredPrefix"] h5 input').count()) === 0);
  check("the heading still says what the kind is and how many", ((await makers.locator("h5").innerText()) ?? "").trim() === "Network makers in ARP and endpoint tables (3)", await makers.locator("h5").innerText());
  await makers.locator('li[data-address="198.51.100.61"] input').check();
  check("with some of the kind ticked the box is neither ticked nor empty", await all.evaluate((el) => el.indeterminate && !el.checked));
  await all.click();
  check("pressed, it ticks every address of the kind", JSON.stringify(await ticks()) === JSON.stringify([true, true, true]) && (await all.evaluate((el) => el.checked && !el.indeterminate)), JSON.stringify(await ticks()));
  check("and the button counts them", ((await addButton.innerText()) ?? "").trim() === "Add 3 as seeds", await addButton.innerText());
  await all.click();
  check("pressed again, it unticks them all", JSON.stringify(await ticks()) === JSON.stringify([false, false, false]) && (await addButton.isDisabled()), JSON.stringify(await ticks()));
}
const linkRows = region.locator('[data-region="collect-topology-links"] tbody tr');
check("each link shows its ends, how it was seen and its confidence, and only cables are links", (await linkRows.count()) === 2 && !((await region.locator('[data-region="collect-topology-links"]').textContent()) ?? "").includes("203.0.113.1") && (await linkRows.nth(0).textContent()).includes("SW-B") && (await linkRows.nth(0).textContent()).includes("1.0"));
check("a MAC-placed link is marked inferred", ((await linkRows.nth(1).getAttribute("class")) ?? "").includes("is-inferred"));
await linkRows.nth(1).locator("summary").click();
check("its evidence is one click away", (await linkRows.nth(1).textContent()).includes("no CDP/LLDP neighbour there"));
// Links discovery cannot see: a description pattern and a link entered
// by hand, kept with the project and marked on the link they make.
{
  const last = topoRegion.locator('[data-region="collect-last-resort"]');
  await last.locator("summary").click();
  const patternInput = last.locator('input[data-field="description-pattern"]');
  await patternInput.fill("^TO (\\S+)");
  await last.getByRole("button", { name: "Save pattern" }).click();
  await settle(page);
  check("a description pattern without its device and port groups is refused, and not stored", ((await region.locator(".cv-problem").textContent()) ?? "").includes("needs a (?P<device>") && !(await page.evaluate(() => "linkDescriptionPattern" in (window.__settings ?? {}))));
  await patternInput.fill("^TO (?P<device>\\S+) (?P<port>\\S+)");
  await last.getByRole("button", { name: "Save pattern" }).click();
  await settle(page);
  check("a description pattern with both groups is stored with the project", (await page.evaluate(() => window.__calls.filter((c) => c.cmd === "set_setting" && c.args.key === "linkDescriptionPattern").at(-1)?.args.value)) === "^TO (?P<device>\\S+) (?P<port>\\S+)");
  await last.getByRole("button", { name: "Add link" }).click();
  check("a link entered by hand needs both ends", ((await region.locator(".cv-problem").textContent()) ?? "").includes("needs both devices and both ports"));
  for (const [field, value] of [["a", "SW-A"], ["aPort", "Gi1/0/1"], ["b", "FW-1"], ["bPort", "Gi1/2"]]) await last.locator(`input[data-field="manual-${field}"]`).fill(value);
  await last.getByRole("button", { name: "Add link" }).click();
  await settle(page);
  const stored = await page.evaluate(() => JSON.parse(window.__settings.manualLinks ?? "[]"));
  check("a link entered by hand is stored with the project", stored.length === 1 && stored[0].a === "SW-A" && stored[0].bPort === "Gi1/2", JSON.stringify(stored));
  check("it is listed, and the form is empty again", (await last.locator('[data-region="collect-manual-links"] tbody tr').count()) === 1 && (await last.locator('input[data-field="manual-a"]').inputValue()) === "");
  await topoRegion.getByRole("button", { name: "Build topology" }).click();
  await settle(page);
  const kinds = await region.locator('[data-region="collect-topology-links"] tbody tr td[data-kind]').allTextContents();
  check("built again, the link entered by hand is marked as such and the CDP cable on its port is gone", kinds.some((k) => k.startsWith("entered by hand")) && !kinds.some((k) => /^cdp/i.test(k)), kinds.join(" | "));
  await last.locator('[data-region="collect-manual-links"] button', { hasText: "Remove" }).click();
  await settle(page);
  check("removing the last one clears the setting", !(await page.evaluate(() => "manualLinks" in window.__settings)));
}
await topoRegion.getByRole("button", { name: "Review and draw" }).click();
await settle(page);
const crawlPanelText = (await page.locator(".cv-panel").textContent()) ?? "";
// The run is named as it is everywhere: by when it began, to the second.
const reviewedRun = await page.evaluate(async (ms) => (await import("/src/lib/runName.ts")).runName(ms), runs[0].startedMs);
check("Review and draw opens Discover devices with the built devices", crawlPanelText.includes(`Topology from the run of ${reviewedRun}: 3 devices`) && !crawlPanelText.includes("collection run col-1") && crawlPanelText.includes("SW-A") && crawlPanelText.includes("SW-B"), crawlPanelText.slice(0, 200));
{
  // Handed over as a crawl hands them over: the way out a row of its own,
  // named by a default route and unticked, and nothing chosen by role ticks it.
  const rows = page.locator(".cv-panel .cv-discover-table tbody tr");
  const out = rows.filter({ hasText: "203.0.113.1" });
  check("the review lists the way out as one, unticked", (await out.count()) === 1 && /Way out/.test(await out.innerText()) && /The way out: named by a default route/.test((await out.locator('[data-cell="how"]').getAttribute("title")) ?? "") && !(await out.locator('input[type="checkbox"]').isChecked()), await out.innerText().catch(() => "missing"));
  check("and the managed switch as a device seen and not logged in to", (await rows.filter({ hasText: "FSWFAKE0000001" }).count()) === 1);
  const byRole = page.locator(".cv-panel button").filter({ hasText: /^Infrastructure only \(\d+\)$/ }).first();
  check("Infrastructure only counts the devices and not the way out", /Infrastructure only \(4\)/.test(await byRole.innerText()), await byRole.innerText());
}
{
  // The review lists them too, and adds a ticked one to Discover's seeds.
  const unreached = page.locator('.cv-panel [data-region="unreached"][data-place="review"]');
  check("the review lists them outside the Collect tab", (await unreached.count()) === 1 && (await unreached.evaluate((el) => !el.closest('[data-region="collect"]'))));
  await unreached.locator("summary").click();
  const seedInput = page.locator('section[data-step="seeds"] input.cv-input').first();
  await seedInput.fill("192.0.2.10");
  await unreached.locator('li[data-address="192.0.2.7"] input').check();
  await unreached.locator('[data-action="add-seeds"]').click();
  check("the review adds a candidate to the seeds of the next discovery", (await seedInput.inputValue()) === "192.0.2.10, 192.0.2.7", await seedInput.inputValue());
}
await advanced();
await page.waitForSelector('[data-region="collect"]');
await chooseRun("col-1");
await page.waitForSelector('[data-region="collect-log"]');

// A collection starts from Discover's own form: its seeds, its login and
// API login under How to log in, its SNMP fallback, and the collector's
// options under Advanced. Its plan preview sends exactly the declared
// input, with the saved login and no typed one.
const discoverSeedBox = page.locator('section[data-step="seeds"] input.cv-input').first();
const loginsStep = page.locator('.cv-step[data-step="logins"]');
const sshLogin = loginsStep.locator(".cv-field", { has: page.locator('span:text-is("Credentials")') }).locator("select").first();
await discoverSeedBox.fill("192.0.2.10, 192.0.2.11");
// The vault's logins kept for other projects are one press away.
await loginsStep.locator(".cv-cred-elsewhere").first().click();
await sshLogin.selectOption("cred-ssh");
// An API login and the FMC that manages the FTDs.
const apiSelect = loginsStep.locator('select[aria-label="API login"]');
check("the API login has a label one can read", ((await loginsStep.locator("label.cv-field", { has: page.locator('select[aria-label="API login"]') }).locator("span").first().textContent()) ?? "") === "API login");
check("the API login offers only API logins", (await apiSelect.locator('option[value="cred-api"]').count()) === 1 && (await apiSelect.locator('option[value="cred-ssh"]').count()) === 0);
check("and the SSH login does not offer an API one", (await sshLogin.locator('option[value="cred-api"]').count()) === 0);
await apiSelect.selectOption("cred-api");
await page.locator("details.cv-snmp > summary").click();
await page.locator(".cv-snmp-row .cv-cred-elsewhere").first().click();
await page.locator(".cv-snmp-row select", { has: page.locator('option[value="cred-snmp"]') }).first().selectOption("cred-snmp");
// The collector's options, moved from the old Collect form into Advanced.
const options = page.locator('details.cv-discover-advanced [data-region="collector-options"]');
check("Advanced holds the collector's options: platform, role, the FMC, light commands only and ask everything again",
  (await options.locator('[data-field="discover-os-hint"]').count()) === 1 && (await options.locator('[data-field="discover-role"]').count()) === 1 && (await options.locator('[data-field="discover-fmc-host"]').count()) === 1 && (await options.locator('[data-field="discover-light-only"]').count()) === 1 && (await options.locator('[data-field="discover-ask-again"]').count()) === 1
    && ((await options.locator(".cv-field", { has: page.locator('[data-field="discover-fmc-host"]') }).locator("span").first().textContent()) ?? "") === "FMC for FTDs");
check("the platform is recognised unless one is chosen, and the role read from the device",
  (await options.locator('[data-field="discover-os-hint"]').inputValue()) === "" && (await options.locator('[data-field="discover-os-hint"] option').first().textContent()) === "Recognise it" && (await options.locator('[data-field="discover-os-hint"] option[value="cisco_ios"]').count()) === 1
    && (await options.locator('[data-field="discover-role"]').inputValue()) === "" && (await options.locator('[data-field="discover-role"] option').first().textContent()) === "From the device");
check("the platforms and roles are offered by name, and sent by their identifiers",
  (await options.locator('[data-field="discover-os-hint"] option[value="cisco_ios"]').textContent()) === "Cisco IOS / IOS-XE" && (await options.locator('[data-field="discover-os-hint"] option[value="cisco_wlc_aireos"]').textContent()) === "Cisco AireOS WLC"
    && (await options.locator('[data-field="discover-role"] option[value="wlc"]').textContent()) === "Wireless controller"
    && !(await options.locator('[data-field="discover-os-hint"] option').allTextContents()).some((s) => /_/.test(s)), (await options.locator('[data-field="discover-os-hint"] option').allTextContents()).join(" | "));
await options.locator('[data-field="discover-os-hint"]').selectOption("cisco_ios");
await options.locator('[data-field="discover-role"]').selectOption("switch");
await options.locator('[data-field="discover-fmc-host"]').fill("192.0.2.5");
await options.locator('[data-field="discover-light-only"]').check();
await options.locator('[data-field="discover-ask-again"]').check();
await settle(page);
const startsBeforePreview = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "start_collection").length);
await page.locator('details.cv-discover-advanced [data-region="dry-run"]').click();
await page.locator('button[data-region="preview-plan"]').click();
await page.waitForFunction((n) => window.__calls.filter((c) => c.cmd === "start_collection").length > n, startsBeforePreview);
const started = await page.evaluate(() => window.__calls.find((c) => c.cmd === "start_collection"));
check("a run names no session engine and asks for no comparison: the backend would refuse a field it does not declare", !!started && !("sessionShadow" in started.args.input) && !("sessionEngineOverride" in started.args.input), JSON.stringify(started?.args.input));
check("Preview the plan sends the input with planOnly and the saved login", !!started && started.args.input.planOnly === true && started.args.input.credentialId === "cred-ssh" && started.args.input.targets.includes("192.0.2.11") && started.args.credentials === undefined, JSON.stringify(started?.args));
check("the SNMP fallback login travels with the input", !!started && started.args.input.snmpCredentialId === "cred-snmp");
check("the API login and the FMC travel with the input", !!started && started.args.input.apiCredentialId === "cred-api" && started.args.input.fmcHost === "192.0.2.5");
check("the platform, the role, light commands only and ask everything again travel with the input",
  !!started && started.args.input.osHint === "cisco_ios" && started.args.input.roleOverride === "switch" && started.args.input.lightOnly === true && started.args.input.askAgain === true, JSON.stringify(started?.args.input));
check("nothing typed travels when a saved login is chosen", !!started && !("password" in (started.args.credentials ?? {})));
{
  const kept = await page.evaluate(() => window.__settings);
  check("the platform, the role, light commands only and the FMC are kept with the scan; ask everything again, one press's, is not",
    kept.scanOsHint === "cisco_ios" && kept.scanRole === "switch" && kept.scanLightOnly === "true" && kept.scanFmcHost === "192.0.2.5" && !Object.keys(kept).some((k) => /askagain/i.test(k)), JSON.stringify(kept));
}

// The run outlives the tab. A step the collector reports while
// another tab is shown is in the live log when Collect is shown again, and
// the finish is still acted on.
await page.evaluate(() => window.__cvEmit("corelens://collection", { kind: "started", runId: "col-2", targets: 1, planOnly: true }));
await page.evaluate(() => window.__cvEmit("corelens://collection", { kind: "device", runId: "col-2", deviceId: "dev-9", host: "192.0.2.11" }));
await page.locator(".cv-panel .cv-tabs button", { hasText: "Backups" }).click();
await settle(page);
await page.evaluate(() => window.__cvEmit("corelens://collection", { kind: "step", runId: "col-2", deviceId: "dev-9", cmd: "show version", context: null, status: "ok", rows: 1, durationMs: 42 }));
await page.locator(".cv-panel .cv-tabs button", { hasText: "Discover devices" }).click();
await advanced();
await settle(page);
check("a run keeps going while the tab is away: the step reported meanwhile is in the live log", /show version/.test(await page.locator('[data-region="collect"] [data-region="collect-live"]').innerText()) && (await page.evaluate(() => window.__cvStore.getState().discoverRun?.runId)) === "col-2", (await page.locator('[data-region="collect"]').innerText()).slice(0, 200));
{
  // A long run's live log keeps to a height of its own and scrolls, its
  // newest line in sight, rather than pushing the run timeline far below.
  await page.evaluate(() => {
    for (let n = 0; n < 150; n += 1) window.__cvEmit("corelens://collection", { kind: "step", runId: "col-2", deviceId: "dev-9", cmd: `show example ${n}`, context: null, status: "ok", rows: 1, durationMs: 5 });
  });
  await settle(page);
  const log = page.locator('[data-region="collect"] [data-region="collect-live"] ul');
  await page.waitForFunction(() => /show example 149/.test(document.querySelector('[data-region="collect-live"]')?.textContent ?? ""));
  await page.waitForTimeout(200);
  const shape = await log.evaluate((ul) => ({ height: ul.getBoundingClientRect().height, scrolls: ul.scrollHeight > ul.clientHeight, atEnd: ul.scrollHeight - ul.scrollTop - ul.clientHeight < 4 }));
  check("the live log keeps to a height of its own and scrolls", shape.height < 340 && shape.scrolls, JSON.stringify(shape));
  check("with its newest line in sight", shape.atEnd, JSON.stringify(shape));
}
// Counted from here: the Discover tab reads the runs too, when it opens empty.
const listedBeforeFinish = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "list_collection_runs").length);
// The preview ends: its one seed was recognised and planned, a second address never answered.
await page.evaluate(() => {
  for (const e of [
    { kind: "identified", runId: "col-2", deviceId: "dev-9", os: "cisco_ios", probe: "show version" },
    { kind: "planned", runId: "col-2", deviceId: "dev-9", steps: 53, skipped: 30 },
    { kind: "deviceDone", runId: "col-2", deviceId: "dev-9", host: "192.0.2.11", os: "cisco_ios", failure: null, commands: 0 },
    { kind: "device", runId: "col-2", deviceId: "dev-10", host: "192.0.2.12", phase: "connecting" },
    { kind: "deviceDone", runId: "col-2", deviceId: "dev-10", host: "192.0.2.12", os: null, failure: "auth", commands: 0 },
    { kind: "finished", runId: "col-2", devices: 2, failed: 1, cancelled: false },
  ]) window.__cvEmit("corelens://collection", e);
});
await settle(page);
check("and its finish is acted on when the tab is back", (await page.evaluate(() => window.__cvStore.getState().discoverRun)) === null && (await page.evaluate(() => window.__calls.filter((c) => c.cmd === "list_collection_runs").length)) > listedBeforeFinish);
// A preview read nothing: its device is planned, not collected, with its
// plan counted and no progress through it, and there is nothing to judge.
{
  const previewed = page.locator('[data-region="discover-devices"][data-run="col-2"]');
  const planned = previewed.locator('[role="row"][data-address="192.0.2.11"]');
  const cells = await planned.evaluate((row) => ({ ...Object.fromEntries([...row.querySelectorAll("[data-cell]")].map((c) => [c.dataset.cell, c.textContent])), rowState: row.dataset.state, bars: row.querySelectorAll(".cv-crawl-bar").length })).catch(() => null);
  check("a device of a preview is listed as planned, with the commands planned and none counted as asked",
    cells?.rowState === "planned" && cells.state === "Planned" && cells.bar === "53 commands planned" && cells.bars === 0 && cells.doing === "Recognised and planned; none of its commands was sent", JSON.stringify(cells));
  const chipsSaid = (await previewed.locator('[data-field="discover-device-counts"] button').allInnerTexts()).map((x) => x.trim()).join(" · ");
  check("the heading counts it as planned, beside the address that failed", chipsSaid === "1 planned · 1 failed", chipsSaid);
  const status = await page.locator(".cv-discover-status").innerText();
  check("the status counts the device planned apart from the address that failed", /Plan previewed on 1 device, 1 failed/.test(status), status);
  const said = (await page.locator(".cv-discover").first().textContent()) ?? "";
  check("a preview has no findings block: nothing was read to judge", !/Nothing found to flag|Nothing flagged/.test(said) && (await page.locator(".cv-discover .cv-findings").count()) === 0, said.slice(0, 200));
}

// The project closed and opened again: the collector's options come back
// with the scan, and ask everything again, one press's, unticked.
await page.evaluate(() => window.__cvStore.getState().closeProject());
await settle(page);
await page.locator(".cv-project-open").first().click();
await settle(page);
await page.locator(".cv-panel .cv-tabs button", { hasText: "Discover devices" }).click();
await advanced();
await options.locator('[data-field="discover-os-hint"]').waitFor();
await page.waitForFunction(() => document.querySelector('[data-field="discover-fmc-host"]')?.value === "192.0.2.5", null, { timeout: 5000 }).catch(() => {});
check("a project opened again has the collector's options it was left with",
  (await options.locator('[data-field="discover-os-hint"]').inputValue()) === "cisco_ios" && (await options.locator('[data-field="discover-role"]').inputValue()) === "switch" && (await options.locator('[data-field="discover-fmc-host"]').inputValue()) === "192.0.2.5" && (await options.locator('[data-field="discover-light-only"]').isChecked()));
check("and ask everything again unticked", !(await options.locator('[data-field="discover-ask-again"]').isChecked()));
check("and nothing held from Collect again", (await page.locator('[data-hint="collect-again-pending"]').count()) === 0);
// Back to what the device says, for the runs below.
await options.locator('[data-field="discover-os-hint"]').selectOption("");
await options.locator('[data-field="discover-role"]').selectOption("");
await options.locator('[data-field="discover-fmc-host"]').fill("");
await options.locator('[data-field="discover-light-only"]').uncheck();
await settle(page);
check("cleared, none of them is kept", await page.evaluate(() => !["scanOsHint", "scanRole", "scanLightOnly", "scanFmcHost"].some((k) => k in window.__settings)));

// Captured output, imported under Advanced: a run of its own, with no
// device contacted, chosen on the timeline once it is read.
{
  const importBox = page.locator('[data-region="import-captures"]');
  const importButton = importBox.locator('[data-action="import-captures"]');
  check("Import captures waits for a folder", (await importBox.count()) === 1 && (await importButton.isDisabled()) && ((await importBox.locator(".cv-field span").first().textContent()) ?? "") === "Folder of captures");
  await page.evaluate(({ now, listed }) => {
    window.__runsBefore = window.__runs;
    window.__runs = [{ id: "imp-0", projectId: "collect", seed: "/captures/site", startedMs: now + 60000, finishedMs: now + 61000, status: "finished", planOnly: false, diagnosticDir: "/captures/site", source: "import", devices: 1, scope: null }, ...(window.__runs ?? listed)];
  }, { now: NOW, listed: runs });
  const callsBefore = await page.evaluate(() => window.__calls.length);
  await importBox.locator('[data-field="import-captures-folder"]').fill("/captures/site");
  await importButton.click();
  await runRow("imp-0").locator('.cv-timeline-run[aria-pressed="true"]').waitFor();
  const sentNow = await page.evaluate((n) => window.__calls.slice(n).map((c) => ({ cmd: c.cmd, args: c.args })), callsBefore);
  const imported = sentNow.find((c) => c.cmd === "import_captures");
  check("it sends the project and the folder, and the run it read is the one in focus", imported?.args.projectId === "collect" && imported.args.folder === "/captures/site", JSON.stringify(imported?.args));
  check("and nothing goes to the network", !sentNow.some((c) => /^(start_|ssh_)/.test(c.cmd)), sentNow.map((c) => c.cmd).join(","));
  {
    // The run bar speaks of the import, not of whatever run came before it.
    const summary = (await page.locator(".cv-discover-run-summary").textContent()) ?? "";
    check("the run bar says the captures were imported", /Imported the captures in \/captures\/site/.test(summary), summary);
  }
  await importBox.locator('[data-field="import-captures-folder"]').fill("");
  await page.evaluate(() => { window.__runs = window.__runsBefore; delete window.__runsBefore; });
}

// Collect again: the chosen run's scope sent once more in one press with
// its saved login, and when that run ends, the plain comparison opens with
// the run before it of the same scope. The scan the project keeps (its
// devices, its logins, its engine, the collector's options) is its own:
// collecting an earlier run again changes none of it.
{
  // The engine chosen when Collect again is pressed does not matter: the run is the collector's.
  await page.locator('[data-field="discover-engine"]').selectOption("classic");
  await page.evaluate(() => window.__cvStore.getState().setCollectionRun({ busy: false }));
  await settle(page);
  // What the project keeps of its scan, and how often it was written.
  const SCAN_KEYS = ["scanSeed", "scanPort", "scanCredentialId", "scanApiCredentialId", "scanEngine", "scanOsHint", "scanRole", "scanLightOnly", "scanFmcHost", "scanSubnets", "scanSweep", "scanMaxHops", "scanMaxDevices", "scanLoginKinds", "scanTransport", "scanJumpServer"];
  const scanKept = () => page.evaluate((keys) => JSON.stringify(keys.map((k) => [k, window.__settings[k] ?? null])), SCAN_KEYS);
  const scanWrites = () => page.evaluate((keys) => window.__calls.filter((c) => c.cmd === "set_setting" && keys.includes(c.args.key)).length, SCAN_KEYS);
  // The subnets the form shows as the run's limit, and how far it follows.
  const limitsShown = () => page.locator('input[aria-label^="Stay inside these subnets"]').evaluateAll((boxes) => boxes.map((b) => b.value).filter(Boolean));
  const hopsBox = page.locator('.cv-step[data-step="seeds"]').locator("label", { hasText: "Hops" }).locator("select");
  const boundary = () => page.locator('[data-region="follow-anywhere-note"]').innerText();
  const formShows = async () => ({ seed: await discoverSeedBox.inputValue(), engine: await page.locator('[data-field="discover-engine"]').inputValue(), login: await sshLogin.inputValue(), subnets: await limitsShown(), hops: await hopsBox.inputValue() });
  const ownScan = await scanKept();
  const ownForm = JSON.stringify(await formShows());
  let ownWrites = await scanWrites();
  check("the project keeps a scan of its own before any run is collected again: its devices, both logins and the engine",
    JSON.parse(ownScan).some(([k, v]) => k === "scanSeed" && v === "192.0.2.10, 192.0.2.11") && JSON.parse(ownScan).some(([k, v]) => k === "scanCredentialId" && v === "cred-ssh") && JSON.parse(ownScan).some(([k, v]) => k === "scanApiCredentialId" && v === "cred-api") && JSON.parse(ownScan).some(([k, v]) => k === "scanEngine" && v === "classic"), ownScan);
  await chooseRun("col-1");
  const againButton = region.locator('[data-action="collect-again"]');
  await againButton.waitFor();
  check("Collect again is among the run timeline's own buttons, for the run in focus there", (await timelineRegion.locator('[data-action="collect-again"]').count()) === 1 && (await region.locator('[data-action="collect-again"]').count()) === 1);
  const before = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "start_collection").length);
  await againButton.click();
  await page.waitForFunction((n) => window.__calls.filter((c) => c.cmd === "start_collection").length > n, before);
  const sent = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "start_collection").pop()?.args);
  check("Collect again sends the run's own scope: devices, limits, subnets and saved logins by id", sent?.input.targets === "192.0.2.10" && sent.input.follow?.maxHops === 2 && sent.input.follow?.subnetLimit === "10.20.0.0/24" && sent.input.bindings?.[0]?.credentialId === "cred-ssh" && sent.input.credentialId === "cred-ssh" && sent.input.planOnly === false && sent.input.projectId === "collect", JSON.stringify(sent?.input));
  check("with a saved login nothing typed travels", sent?.credentials === undefined);
  await settle(page);
  check("one press leaves Discover's form as it was: its devices, its engine and its login", JSON.stringify(await formShows()) === ownForm, JSON.stringify(await formShows()));
  check("and writes nothing of the scan the project keeps", (await scanKept()) === ownScan && (await scanWrites()) === ownWrites, await scanKept());
  await page.waitForFunction(() => window.__cvStore.getState().discoverRun?.runId === "col-2", null, { timeout: 5000 }).catch(() => {});
  check("and the run is Discover's: its devices are listed as it goes", (await page.evaluate(() => window.__cvStore.getState().discoverRun?.runId)) === "col-2");
  // The run ends; it is now the newest of that scope, and an import with no scope sits between.
  await page.evaluate(({ now, scope }) => {
    window.__runs = [
      { id: "col-2", projectId: "collect", seed: "192.0.2.10", startedMs: now + 3600000, finishedMs: now + 3609000, status: "finished", planOnly: false, diagnosticDir: null, source: "live", devices: 1, scope },
      { id: "imp-1", projectId: "collect", seed: "/captures", startedMs: now + 1800000, finishedMs: now + 1801000, status: "finished", planOnly: false, diagnosticDir: "/captures", source: "import", devices: 1, scope: null },
      { id: "col-1", projectId: "collect", seed: "192.0.2.10", startedMs: now, finishedMs: now + 9000, status: "finished", planOnly: false, diagnosticDir: "/tmp/diag", source: "live", devices: 1, scope },
      { id: "col-0", projectId: "collect", seed: "192.0.2.10", startedMs: now - 86400000, finishedMs: now - 86391000, status: "finished", planOnly: false, diagnosticDir: null, source: "live", devices: 1, scope },
    ];
  }, { now: NOW, scope });
  // Two runs were compared by hand further up: this waits for the comparison the finished run opens.
  const comparedSoFar = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "run_diff").length);
  await page.evaluate(() => window.__cvEmit("corelens://collection", { kind: "finished", runId: "col-2", devices: 1, failed: 0, cancelled: false }));
  await page.waitForFunction((n) => window.__calls.filter((c) => c.cmd === "run_diff").length > n, comparedSoFar);
  const diffAsked = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "run_diff").pop()?.args);
  check("when it ends, the plain comparison opens with the run before it of the same scope", diffAsked?.before === "col-1" && diffAsked?.after === "col-2", JSON.stringify(diffAsked));
  check("never the known-good comparison", !(await page.evaluate(() => window.__calls.some((c) => c.cmd === "what_changed"))));
  await page.locator('[data-region="run-timeline-diff"]').waitFor();
  check("the comparison is shown and says which two runs", /^The run of .+ compared with the run of .+: \d+ table facts?/.test((await page.locator('[data-region="run-timeline-diff"] > p').first().textContent()) ?? "") && /^The run of .+ compared with the run of .+, the run before it/.test((await region.locator('[data-hint="collect-again"]').textContent()) ?? "") && !/col-\d/.test((await region.locator('[data-hint="collect-again"]').textContent()) ?? ""));
  await runInFocus("col-2");
  check("the finished run is the one in focus", (await runRow("col-2").locator(".cv-timeline-run").getAttribute("aria-pressed")) === "true");

  // An import kept no scope: nothing to collect again.
  await chooseRun("imp-1");
  await runInFocus("imp-1");
  check("a run that kept no scope cannot be collected again, and says why", (await againButton.isDisabled()) && ((await againButton.getAttribute("title")) ?? "").includes("did not keep what it was pointed at"));

  // A run that used a typed login: the form is filled, the login is typed, Start sends the whole scope.
  await page.evaluate(({ now, scope }) => {
    const typed = { ...scope, targets: "192.0.2.20", scanSubnets: ["10.20.1.0/24"] };
    delete typed.credentialId;
    window.__runs = [{ id: "col-t", projectId: "collect", seed: "192.0.2.20", startedMs: now + 7200000, finishedMs: now + 7209000, status: "finished", planOnly: false, diagnosticDir: null, source: "live", devices: 1, scope: typed }, ...window.__runs];
  }, { now: NOW, scope });
  await page.evaluate(() => window.__cvEmit("corelens://collection", { kind: "finished", runId: "col-t", devices: 1, failed: 0, cancelled: false }));
  await runRow("col-t").locator('.cv-timeline-run[aria-pressed="true"]').waitFor();
  const startsBefore = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "start_collection").length);
  await againButton.click();
  await settle(page);
  check("with a typed login nothing is sent until it is typed again", (await page.evaluate(() => window.__calls.filter((c) => c.cmd === "start_collection").length)) === startsBefore && ((await region.locator('[data-hint="collect-again"]').textContent()) ?? "").includes("type it again"));
  check("Discover's form holds the run's devices, and says the next Discover repeats its scope", (await discoverSeedBox.inputValue()) === "192.0.2.20" && (await page.locator('[data-hint="collect-again-pending"]').count()) === 1 && /The next Discover repeats what the run of .+ was pointed at/.test((await page.locator('[data-hint="collect-again-pending"]').textContent()) ?? ""));
  {
    // The timeline and its button stay where they are, a screen above the
    // form's note: the bar, always in sight, says that a run is held.
    const held = page.locator('.cv-discover-run [data-hint="again-held"]');
    const inSight = await held.evaluate((e) => { const r = e.getBoundingClientRect(); const at = document.elementFromPoint(r.left + 4, r.top + r.height / 2); return r.height > 0 && !!at && e.contains(at); }).catch(() => false);
    check("the run bar says that the next Discover repeats that run, with the way out of it, whatever part of the form is in view",
      inSight && /^Discover repeats the run of /.test((await held.innerText()).trim()) && (await held.locator('[data-action="again-forget"]').isVisible()), await held.innerText().catch(() => "missing"));
  }
  check("on the collector, with no saved login chosen: the run's own, for one press", (await page.locator('[data-field="discover-engine"]').inputValue()) === "collector" && (await sshLogin.inputValue()) === "");
  check("the form shows the run's own subnets and how far it followed, not the project's",
    JSON.stringify(await limitsShown()) === JSON.stringify(["10.20.0.0/24", "10.20.1.0/24"]) && (await hopsBox.inputValue()) === "2" && /Nothing outside the subnets above is logged in to/.test(await boundary()), JSON.stringify(await formShows()));
  check("held, the scan the project keeps is still its own: neither login is forgotten, and nothing of it is written", (await scanKept()) === ownScan && (await scanWrites()) === ownWrites, await scanKept());
  // Use the form only: the run is let go of, and the form is the project's again.
  await page.locator('[data-action="again-forget"]').click();
  await settle(page);
  check("Use the form only lets go of the run and shows the project's own scan again", (await page.locator('[data-hint="collect-again-pending"]').count()) === 0 && JSON.stringify(await formShows()) === ownForm, JSON.stringify(await formShows()));
  check("with nothing sent and nothing of the scan written", (await page.evaluate(() => window.__calls.filter((c) => c.cmd === "start_collection").length)) === startsBefore && (await scanKept()) === ownScan && (await scanWrites()) === ownWrites, await scanKept());
  // A profile chosen while a run is held is another scan for the form: the
  // run is let go of, and the profile lands on the project's own form.
  {
    const panel = page.locator(".cv-panel");
    await panel.getByLabel("Profile name").fill("Kept scan");
    await panel.locator("button", { hasText: /^Save profile$/ }).click();
    await settle(page);
    await againButton.click();
    await settle(page);
    const heldNow = (await page.locator('[data-hint="collect-again-pending"]').count()) === 1 && (await discoverSeedBox.inputValue()) === "192.0.2.20";
    await panel.locator("label", { hasText: /^Profile/ }).locator("select").selectOption({ label: "Kept scan" });
    await settle(page);
    check("a profile chosen while a run is held lets go of the run and shows the profile on the project's own form",
      heldNow && (await page.locator('[data-hint="collect-again-pending"]').count()) === 0 && JSON.stringify(await formShows()) === ownForm, JSON.stringify(await formShows()));
    check("and what the profile does not hold is the project's own, not the run's: nothing of the scan is rewritten",
      (await scanKept()) === ownScan && (await scanWrites()) === ownWrites, await scanKept());
  }
  await againButton.click();
  await settle(page);
  // The login the run used may have had no password: a held run starts on
  // a user name, as the collector itself asks for no more.
  const userBox = loginsStep.locator(".cv-field", { has: page.locator('span:text-is("Username")') }).locator("input").first();
  const passBox = loginsStep.locator(".cv-field", { has: page.locator('span:text-is("Password")') }).locator("input").first();
  const discoverButton = page.locator('.cv-discover-run [data-region="crawl-start"]');
  await userBox.fill("");
  await passBox.fill("");
  await settle(page);
  check("held again, Discover waits for the login to be typed", (await discoverSeedBox.inputValue()) === "192.0.2.20" && (await discoverButton.isDisabled()));
  await userBox.fill("reader");
  await settle(page);
  check("a user name is enough for a held run", await discoverButton.isEnabled());
  await passBox.fill("not-a-real-password");
  await discoverButton.click();
  await page.waitForFunction((n) => window.__calls.filter((c) => c.cmd === "start_collection").length > n, startsBefore);
  const typedRun = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "start_collection").pop()?.args);
  check("Start sends the earlier scope with the login typed now", typedRun?.input.targets === "192.0.2.20" && typedRun.input.scanSubnets?.[0] === "10.20.1.0/24" && typedRun.input.follow?.maxHops === 2 && typedRun.input.credentialId === undefined && typedRun.credentials?.username === "reader", JSON.stringify(typedRun));
  check("and the form no longer carries it", (await page.locator('[data-hint="collect-again-pending"]').count()) === 0);
  await settle(page);
  check("started, the form shows the project's own scan again, and nothing of it was written", JSON.stringify(await formShows()) === ownForm && (await scanKept()) === ownScan && (await scanWrites()) === ownWrites, `${JSON.stringify(await formShows())} ${await scanKept()}`);

  // That run is stopped: what it did not reach would read as gone, so nothing is compared.
  const diffsBefore = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "run_diff").length);
  await page.evaluate(({ now, scope }) => {
    window.__runs = [{ id: "col-2", projectId: "collect", seed: "192.0.2.20", startedMs: now + 9000000, finishedMs: now + 9001000, status: "cancelled", planOnly: false, diagnosticDir: null, source: "live", devices: 1, scope: { ...scope, targets: "192.0.2.20", scanSubnets: ["10.20.1.0/24"] } }, ...window.__runs.filter((r) => r.id !== "col-2")];
  }, { now: NOW, scope });
  await page.evaluate(() => window.__cvEmit("corelens://collection", { kind: "finished", runId: "col-2", devices: 1, failed: 0, cancelled: true }));
  await page.waitForFunction(() => (document.querySelector('[data-hint="collect-again"]')?.textContent ?? "").includes("was stopped"));
  await settle(page);
  check("a stopped run collected again is not compared, and says why", (await page.evaluate(() => window.__calls.filter((c) => c.cmd === "run_diff").length)) === diffsBefore);

  // A run that had no boundary, collected again in a project that lists
  // subnets: the form shows none and says that only its start is logged in to, and that is
  // what is sent.
  {
    await page.evaluate(() => { window.__cvStore.getState().setDiscoverRun(null); window.__cvStore.getState().setCollectionRun({ busy: false, again: null }); });
    await page.locator('input[aria-label="Stay inside these subnets 1"]').fill("192.0.2.0/24");
    await settle(page);
    const listed = JSON.stringify(await formShows());
    const [listedScan, listedWrites] = [await scanKept(), await scanWrites()];
    await page.evaluate(({ now, scope }) => {
      const open = { ...scope, targets: "192.0.2.40", follow: { maxHops: 5, maxDevices: 500 }, scanSubnets: [] };
      delete open.credentialId;
      window.__runs = [{ id: "col-open", projectId: "collect", seed: "192.0.2.40", startedMs: now + 7300000, finishedMs: now + 7309000, status: "finished", planOnly: false, diagnosticDir: null, source: "live", devices: 1, scope: open }, ...window.__runs];
    }, { now: NOW, scope });
    await page.evaluate(() => window.__cvEmit("corelens://collection", { kind: "finished", runId: "col-open", devices: 1, failed: 0, cancelled: false }));
    await runRow("col-open").locator('.cv-timeline-run[aria-pressed="true"]').waitFor();
    await againButton.click();
    await settle(page);
    check("a run with no boundary is shown with none, in a project that lists subnets", (await limitsShown()).length === 0 && /only the addresses you start from/.test(await boundary()) && (await hopsBox.inputValue()) === "5", `${JSON.stringify(await formShows())} ${await boundary()}`);
    await userBox.fill("reader");
    await settle(page);
    const before = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "start_collection").length);
    await discoverButton.click();
    await page.waitForFunction((n) => window.__calls.filter((c) => c.cmd === "start_collection").length > n, before);
    const sentOpen = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "start_collection").pop()?.args.input);
    check("and is sent with none", sentOpen?.targets === "192.0.2.40" && !sentOpen.follow?.subnetLimit && sentOpen.follow?.maxHops === 5, JSON.stringify(sentOpen));
    await settle(page);
    check("started, the project's own subnets are in the form again, and were kept as they are all along", JSON.stringify(await formShows()) === listed && (await scanKept()) === listedScan && (await scanWrites()) === listedWrites, `${JSON.stringify(await formShows())} against ${listed}`);
    await page.evaluate(() => { window.__cvStore.getState().setDiscoverRun(null); window.__cvStore.getState().setCollectionRun({ busy: false, again: null }); window.__runs = window.__runs.filter((r) => r.id !== "col-open"); });
    await settle(page);
    await page.locator('input[aria-label="Stay inside these subnets 1"]').fill("");
    await settle(page);
    // What was typed into the form above is the project's own.
    ownWrites = await scanWrites();
  }

  // A run that was let into a public range, with a saved login: one press
  // sends nothing; the form names the range, which is kept or left out.
  await page.waitForFunction(() => window.__cvStore.getState().discoverRun === null);
  await page.evaluate(() => window.__cvStore.getState().setCollectionRun({ busy: false }));
  await page.evaluate(({ now, scope }) => {
    const open = { ...scope, targets: "192.0.2.30", follow: { ...scope.follow, subnetLimit: "10.20.0.0/24, 198.51.100.0/24" }, scanSubnets: ["198.51.100.0/24", "10.20.0.0/24"] };
    window.__runs = [{ id: "col-p", projectId: "collect", seed: "192.0.2.30", startedMs: now + 10800000, finishedMs: now + 10809000, status: "finished", planOnly: false, diagnosticDir: null, source: "live", devices: 1, scope: open }, ...window.__runs];
  }, { now: NOW, scope });
  await page.evaluate(() => window.__cvEmit("corelens://collection", { kind: "finished", runId: "col-p", devices: 1, failed: 0, cancelled: false }));
  await runRow("col-p").locator('.cv-timeline-run[aria-pressed="true"]').waitFor();
  const startsHeld = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "start_collection").length);
  await againButton.click();
  await settle(page);
  const publicNote = page.locator('[data-hint="collect-again-public"]');
  check("a run let into a public range is not collected again in one press",
    (await page.evaluate(() => window.__calls.filter((c) => c.cmd === "start_collection").length)) === startsHeld && ((await region.locator('[data-hint="collect-again"]').textContent()) ?? "").includes("public range"));
  check("the form names the range and says a neighbour there is logged in to only because it is listed, a scan's answer not",
    (await publicNote.count()) === 1 && /198\.51\.100\.0\/24, a public range/.test((await publicNote.textContent()) ?? "") && /a neighbour there is logged in to only because it is listed, and an address that only answered a scan of it is not/.test((await publicNote.textContent()) ?? ""), (await publicNote.textContent().catch(() => "")) ?? "");
  check("the note sits beside Discover, outside the runs view", await publicNote.evaluate((el) => !el.closest('[data-region="collect"]')));
  await page.locator('.cv-discover-run [data-region="crawl-start"]').click();
  await page.waitForFunction((n) => window.__calls.filter((c) => c.cmd === "start_collection").length > n, startsHeld);
  const kept = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "start_collection").pop()?.args);
  check("Discover then sends the scope as it was, the public range included",
    kept?.input.targets === "192.0.2.30" && kept.input.follow?.subnetLimit === "10.20.0.0/24, 198.51.100.0/24" && JSON.stringify(kept.input.scanSubnets) === JSON.stringify(["198.51.100.0/24", "10.20.0.0/24"]) && kept.input.credentialId === "cred-ssh", JSON.stringify(kept?.input));
  await page.evaluate(() => { window.__cvStore.getState().setDiscoverRun(null); window.__cvStore.getState().setCollectionRun({ busy: false, again: null }); });
  await settle(page);
  await chooseRun("col-p");
  await settle(page);
  const startsLeft = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "start_collection").length);
  await againButton.click();
  await settle(page);
  await page.locator('[data-action="again-leave-public"]').click();
  await settle(page);
  check("left out, the note goes and the form says what was left out",
    (await publicNote.count()) === 0 && ((await region.locator('[data-hint="collect-again"]').textContent()) ?? "").includes("Left out 198.51.100.0/24") && (await page.evaluate(() => window.__calls.filter((c) => c.cmd === "start_collection").length)) === startsLeft);
  await page.locator('.cv-discover-run [data-region="crawl-start"]').click();
  await page.waitForFunction((n) => window.__calls.filter((c) => c.cmd === "start_collection").length > n, startsLeft);
  const left = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "start_collection").pop()?.args);
  check("and Discover sends the run's other subnets only",
    left?.input.follow?.subnetLimit === "10.20.0.0/24" && JSON.stringify(left.input.scanSubnets) === JSON.stringify(["10.20.0.0/24"]) && left.input.follow?.maxHops === 2, JSON.stringify(left?.input));
  await page.evaluate(() => { window.__cvStore.getState().setDiscoverRun(null); window.__cvStore.getState().setCollectionRun({ busy: false, again: null }); });
  await settle(page);

  // Runs taken by an earlier version under a platform this one has no
  // catalog for. Collected again, that platform is left out of the form and
  // of what is sent, so each device is recognised by its own answer, and
  // the run is still compared with the one it repeats. A platform still
  // offered travels as it was.
  const platform = page.locator('[data-field="discover-os-hint"]');
  const platformShown = () => platform.evaluate((el) => `${el.value}|${el.selectedOptions[0]?.textContent ?? "no option"}`);
  const starts = () => page.evaluate(() => window.__calls.filter((c) => c.cmd === "start_collection").length);
  const lastStart = () => page.evaluate(() => window.__calls.filter((c) => c.cmd === "start_collection").pop()?.args);
  const rest = () => page.evaluate(() => { window.__cvStore.getState().setDiscoverRun(null); window.__cvStore.getState().setCollectionRun({ busy: false, again: null }); });
  check("the platforms offered are the ones a catalog reads: no ESXi, no Windows, hosts still",
    await platform.evaluate((el) => { const offered = [...el.options].map((o) => o.value); return !offered.includes("esxi") && !offered.includes("windows") && offered.includes("hosts"); }));
  await page.evaluate(({ now, scope }) => {
    const typed = { ...scope, targets: "192.0.2.42", osHint: "windows" };
    delete typed.credentialId;
    const run = (id, at, pointedAt) => ({ id, projectId: "collect", seed: pointedAt.targets, startedMs: now + at, finishedMs: now + at + 9000, status: "finished", planOnly: false, diagnosticDir: null, source: "live", devices: 1, scope: pointedAt });
    window.__runs = [
      run("col-w", 14400002, typed),
      run("col-h", 14400001, { ...scope, targets: "192.0.2.41", osHint: "hosts" }),
      run("col-e", 14400000, { ...scope, targets: "192.0.2.40", osHint: "esxi" }),
      ...window.__runs,
    ];
  }, { now: NOW, scope });

  // Its login was typed: the run is held in Discover's form without the platform, and Discover sends none.
  await page.evaluate(() => window.__cvEmit("corelens://collection", { kind: "finished", runId: "col-w", devices: 1, failed: 0, cancelled: false }));
  await runRow("col-w").locator('.cv-timeline-run[aria-pressed="true"]').waitFor();
  const startsTyped = await starts();
  await againButton.click();
  await settle(page);
  check("a run of a platform no longer offered is held in the form without it: the platform reads Recognise it",
    (await starts()) === startsTyped && (await discoverSeedBox.inputValue()) === "192.0.2.42" && (await platformShown()) === "|Recognise it", `${await discoverSeedBox.inputValue()} ${await platformShown()}`);
  await userBox.fill("reader");
  await passBox.fill("not-a-real-password");
  await discoverButton.click();
  await page.waitForFunction((n) => window.__calls.filter((c) => c.cmd === "start_collection").length > n, startsTyped);
  const typedGone = await lastStart();
  check("and Discover sends the rest of its scope with no platform", typedGone?.input.targets === "192.0.2.42" && typedGone.input.osHint === undefined && typedGone.input.follow?.maxHops === 2 && typedGone.credentials?.username === "reader", JSON.stringify(typedGone));
  await rest();
  await settle(page);

  // A platform this version offers: sent again as it was, in one press, the form left alone.
  await chooseRun("col-h");
  await runInFocus("col-h");
  const startsKept = await starts();
  await againButton.click();
  await page.waitForFunction((n) => window.__calls.filter((c) => c.cmd === "start_collection").length > n, startsKept);
  const keptHint = await lastStart();
  check("a platform still offered is sent again as it was", keptHint?.input.targets === "192.0.2.41" && keptHint.input.osHint === "hosts", JSON.stringify(keptHint?.input));
  check("and the form is left as it was: its own devices, its platform still Recognise it", JSON.stringify(await formShows()) === ownForm && (await platformShown()) === "|Recognise it", `${JSON.stringify(await formShows())} ${await platformShown()}`);
  await rest();
  await settle(page);

  // A saved login and a platform no longer offered: one press sends the scope without it.
  await page.evaluate(() => { window.__nextRun = "col-e2"; });
  await chooseRun("col-e");
  await runInFocus("col-e");
  const startsGone = await starts();
  await againButton.click();
  await page.waitForFunction((n) => window.__calls.filter((c) => c.cmd === "start_collection").length > n, startsGone);
  const goneHint = await lastStart();
  check("one press on a run of a platform no longer offered sends its scope with no platform",
    goneHint?.input.targets === "192.0.2.40" && goneHint.input.osHint === undefined && goneHint.input.credentialId === "cred-ssh" && goneHint.input.follow?.maxHops === 2 && goneHint.credentials === undefined, JSON.stringify(goneHint));
  // The run it started ends, kept with the scope it was sent: no platform.
  await page.evaluate(({ now, scope }) => {
    window.__runs = [{ id: "col-e2", projectId: "collect", seed: "192.0.2.40", startedMs: now + 18000000, finishedMs: now + 18009000, status: "finished", planOnly: false, diagnosticDir: null, source: "live", devices: 1, scope: { ...scope, targets: "192.0.2.40" } }, ...window.__runs];
  }, { now: NOW, scope });
  const comparedBefore = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "run_diff").length);
  await page.evaluate(() => window.__cvEmit("corelens://collection", { kind: "finished", runId: "col-e2", devices: 1, failed: 0, cancelled: false }));
  // Left to its full time: a comparison that never opens is a failed check below, not a stopped harness.
  await page.waitForFunction((n) => window.__calls.filter((c) => c.cmd === "run_diff").length > n, comparedBefore).catch(() => {});
  const goneCompared = (await page.evaluate((n) => window.__calls.filter((c) => c.cmd === "run_diff").slice(n).pop()?.args, comparedBefore)) ?? null;
  check("when it ends it is compared with the run it repeats, whose platform is no longer offered",
    goneCompared?.before === "col-e" && goneCompared?.after === "col-e2" && /^The run of .+ compared with the run of .+, the run before it/.test((await region.locator('[data-hint="collect-again"]').textContent()) ?? ""),
    `${JSON.stringify(goneCompared)} ${(await region.locator('[data-hint="collect-again"]').textContent().catch(() => "")) ?? ""}`);
  await page.evaluate(() => { window.__nextRun = undefined; });
  await rest();
  await settle(page);
  check("after every run collected again, the scan the project keeps is the one it had", (await scanKept()) === ownScan && (await scanWrites()) === ownWrites && JSON.stringify(await formShows()) === ownForm, `${JSON.stringify(await formShows())} ${await scanKept()}`);
  // Back to the collector and a login typed for the run, for the runs below.
  await page.locator('[data-field="discover-engine"]').selectOption("collector");
  await sshLogin.selectOption("");
  await settle(page);
  // With no run held, a typed login is a user name and its password.
  const typedPassword = await passBox.inputValue();
  await userBox.fill("reader");
  await passBox.fill("");
  await settle(page);
  check("with no run held, a user name without its password does not start a run", (await discoverSeedBox.inputValue()) !== "" && (await discoverButton.isDisabled()));
  await passBox.fill(typedPassword || "not-a-real-password");
  await settle(page);
  check("and with its password it does", await discoverButton.isEnabled());
}

// The devices of a run, live: one row a device under the default engine,
// with where it is, a bar of its commands answered against planned, and why
// it failed; written a batch at a time; still there after another tab; and
// for a run started from the Collect view as well.
{
  const list = page.locator('[data-region="discover-devices"]');
  const emit = (events) => page.evaluate((all) => { for (const e of all) window.__cvEmit("corelens://collection", e); }, events);
  const run = "col-live-1";
  const device = (id, host, phase = "connecting") => ({ kind: "device", runId: run, deviceId: id, host, phase });
  const stepDone = (id, cmd, status = "ok") => ({ kind: "step", runId: run, deviceId: id, stepId: cmd, cmd, status, rows: 1, durationMs: 5, context: null });
  const rowOf = (host) => list.locator(`[role="row"][data-address="${host}"]`);
  const ROWS = '[data-region="discover-devices"] [role="row"][data-address]';
  const rowCount = (n) => page.waitForFunction(([sel, want]) => document.querySelectorAll(sel).length === want, [ROWS, n]);
  const rowStates = () => page.locator(ROWS).evaluateAll((rows) => rows.map((r) => `${r.dataset.address} ${r.dataset.state}`));
  const cellsOf = (host) => rowOf(host).evaluate((row) => Object.fromEntries([...row.querySelectorAll("[data-cell]")].map((c) => [c.dataset.cell, c.textContent])));
  const settingWrites = () => page.evaluate(() => window.__calls.filter((c) => c.cmd === "set_setting").map((c) => c.args));

  // Typing in the form writes the setting that changed, once a character.
  const seedField = page.locator('.cv-step[data-step="seeds"]').locator("label", { hasText: "Seed devices" }).locator("input");
  await seedField.fill("");
  await settle(page);
  const writesBefore = (await settingWrites()).length;
  await seedField.pressSequentially("192.0.2.10");
  await settle(page);
  const typedWrites = (await settingWrites()).slice(writesBefore);
  check("typing a seed writes the seed only, once a character, not every setting of the form",
    typedWrites.length > 0 && typedWrites.length <= 10 && typedWrites.every((w) => w.key === "scanSeed") && typedWrites[typedWrites.length - 1].value === "192.0.2.10",
    JSON.stringify(typedWrites.map((w) => w.key)));

  await page.locator('.cv-step[data-step="logins"]').locator("label", { hasText: "Username" }).first().locator("input").fill("reader");
  await page.locator('.cv-step[data-step="logins"]').locator("label", { hasText: "Password" }).first().locator("input").fill("not-a-real-password");
  await page.evaluate((id) => { window.__nextRun = id; }, run);
  const startsBefore = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "start_collection").length);
  await page.locator('.cv-discover-run [data-region="crawl-start"]').click();
  await page.waitForFunction((n) => window.__calls.filter((c) => c.cmd === "start_collection").length > n, startsBefore);
  await emit([{ kind: "started", runId: run, targets: 1 }]);
  await list.waitFor();
  check("the list is brought into sight when the run starts", await list.evaluate((el) => { const r = el.getBoundingClientRect(); return r.top >= 0 && r.top < window.innerHeight; }));
  check("a run on the default engine has its list from the start, before any device is dialled",
    (await list.getAttribute("data-run")) === run && (await list.locator('[data-hint="discover-devices-none"]').count()) === 1);

  await emit([
    device("dev-a", "192.0.2.10"), device("dev-b", "192.0.2.11"), device("dev-c", "192.0.2.99"),
    { kind: "identified", runId: run, deviceId: "dev-a", os: "cisco_ios", probe: "show version" },
    { kind: "planned", runId: run, deviceId: "dev-a", steps: 4, skipped: 0 },
    stepDone("dev-a", "show version"), stepDone("dev-a", "show inventory", "timeout"),
    { kind: "deviceDone", runId: run, deviceId: "dev-b", host: "192.0.2.11", os: "cisco_ios", failure: null, commands: 3, unread: ["show example routes", "show example peers"] },
    { kind: "deviceDone", runId: run, deviceId: "dev-c", host: "192.0.2.99", os: null, failure: "auth", commands: 0 },
  ]);
  await rowCount(3);
  const order = await rowStates();
  check("one row a device, the one being worked on first, then the one that failed, above the one read", JSON.stringify(order) === JSON.stringify(["192.0.2.10 collecting", "192.0.2.99 failed", "192.0.2.11 collected"]), JSON.stringify(order));
  const busy = await rowOf("192.0.2.10").evaluate((row) => {
    const bar = row.querySelector(".cv-crawl-bar");
    return {
      chip: row.querySelector(".cv-crawl-state")?.className,
      bar: bar ? { done: bar.dataset.done, failed: bar.dataset.failed, remaining: bar.dataset.remaining, doneWidth: bar.querySelector(".is-done")?.style.width, failedWidth: bar.querySelector(".is-failed")?.style.width, now: bar.getAttribute("aria-valuenow"), max: bar.getAttribute("aria-valuemax") } : null,
    };
  });
  const busyCells = await cellsOf("192.0.2.10");
  check("its row says its system, its state and the command it answered last",
    busyCells.address === "192.0.2.10" && busyCells.system === "Cisco IOS / IOS-XE" && busyCells.state === "Collecting" && /is-collecting/.test(busy.chip ?? "") && busyCells.doing === "Last answered: show inventory", JSON.stringify(busyCells));
  check("its bar is the commands answered, failed and still to come, against the plan",
    busy.bar?.done === "1" && busy.bar.failed === "1" && busy.bar.remaining === "2" && busy.bar.doneWidth === "25%" && busy.bar.failedWidth === "25%" && busy.bar.now === "2" && busy.bar.max === "4" && busyCells.bar === "2 of 4", JSON.stringify({ ...busy, cells: busyCells }));
  const failedCells = await cellsOf("192.0.2.99");
  check("a device that failed says why", /is-failed/.test((await rowOf("192.0.2.99").locator(".cv-crawl-state").getAttribute("class")) ?? "") && failedCells.state === "Failed" && failedCells.doing === "The login was refused", JSON.stringify(failedCells));
  // Down the right, where the list is narrow, a reason of several words is
  // read whole.
  {
    await emit([{ ...device("dev-long", "192.0.2.98") }, { kind: "deviceDone", runId: run, deviceId: "dev-long", host: "192.0.2.98", os: null, failure: "budget", commands: 0 }]);
    await rowOf("192.0.2.98").waitFor();
    await page.evaluate(() => window.__cvStore.getState().setDockPlacement("crawl", "right"));
    await settle(page);
    const cell = await rowOf("192.0.2.98").locator('[data-cell="doing"]').evaluate((el) => ({ wide: el.scrollWidth, shown: el.clientWidth, high: el.scrollHeight, seen: el.clientHeight, list: el.closest(".cv-device-row").clientWidth, text: el.textContent }));
    check("in the right dock why a device failed is read whole, across its row", cell.wide <= cell.shown + 1 && cell.high <= cell.seen + 1 && cell.shown > cell.list * 0.8 && /Give up after/.test(cell.text), JSON.stringify(cell));
    await page.evaluate(() => {
      const s = window.__cvStore.getState();
      s.setDockPlacement("crawl", "bottom");
      // Not one of the devices the checks below count.
      const rows = new Map(s.discoverDevices.rows);
      for (const [id, row] of rows) if (row.address === "192.0.2.98") rows.delete(id);
      window.__cvStore.setState({ discoverDevices: { ...s.discoverDevices, rows } });
    });
    await settle(page);
  }
  check("a device read is marked collected, in the older table's colours", /is-collected/.test((await rowOf("192.0.2.11").locator(".cv-crawl-state").getAttribute("class")) ?? ""));
  const unreadCells = await cellsOf("192.0.2.11");
  check("and names the commands whose replies could not be read", unreadCells.doing === "2 replies could not be read: show example routes, show example peers", JSON.stringify(unreadCells));
  const chips = list.locator('[data-field="discover-device-counts"] button');
  const countsLine = (await chips.allInnerTexts()).map((x) => x.trim()).join(" · ");
  check("the heading counts the devices by state", countsLine === "1 collecting · 1 collected · 1 failed", countsLine);
  // Each count is a chip that filters the list by that state.
  {
    const shownNow = () => list.locator(".cv-device-row[data-address]").evaluateAll((rows) => rows.map((r) => r.dataset.address).sort());
    const failedChip = list.locator('[data-field="discover-device-counts"] button[data-state="failed"]');
    await failedChip.click();
    check("a press on a count lists only the devices in that state", JSON.stringify(await shownNow()) === JSON.stringify(["192.0.2.99"]) && (await failedChip.getAttribute("aria-pressed")) === "true", JSON.stringify(await shownNow()));
    check("and leaves the list open", await list.evaluate((el) => el.open));
    await list.locator('[data-field="discover-device-counts"] button[data-state="collecting"]').click();
    check("a second count adds its devices", JSON.stringify(await shownNow()) === JSON.stringify(["192.0.2.10", "192.0.2.99"]), JSON.stringify(await shownNow()));
    check("the counts stay those of the whole run", (await chips.allInnerTexts()).map((x) => x.trim()).join(" · ") === "1 collecting · 1 collected · 1 failed");
    await failedChip.click();
    await list.locator('[data-field="discover-device-counts"] button[data-state="collecting"]').click();
    check("pressed again, every device is listed", JSON.stringify(await shownNow()) === JSON.stringify(["192.0.2.10", "192.0.2.11", "192.0.2.99"]) && (await failedChip.getAttribute("aria-pressed")) === "false", JSON.stringify(await shownNow()));
  }

  // A burst of events is one write to the store, not one each.
  await page.evaluate(() => {
    window.__listWrites = 0;
    window.__stopCounting = window.__cvStore.subscribe((now, before) => { if (now.discoverDevices !== before.discoverDevices) window.__listWrites += 1; });
  });
  await emit(Array.from({ length: 150 }, (_, n) => stepDone("dev-a", `show thing ${n}`)));
  await page.waitForFunction(() => document.querySelector('[data-region="discover-devices"] [data-address="192.0.2.10"] .cv-crawl-bar')?.dataset.done === "151");
  const listWrites = await page.evaluate(() => { window.__stopCounting(); return window.__listWrites; });
  check("150 events heard together are written to the store once", listWrites === 1, String(listWrites));
  check("a device that answered more than its plan held is measured against what it was asked", (await cellsOf("192.0.2.10")).bar === "152 of 152");

  // Stop stops the engine that is running, whatever the form's engine says.
  const cancelsBefore = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "cancel_collection").length);
  await page.locator(".cv-discover-run .cv-btn-stop").click();
  await settle(page);
  check("Stop shows that it was pressed, on itself and in the line beside it, while the devices being read end",
    (await page.locator(".cv-discover-run .cv-btn-stop").innerText()).trim() === "Stopping…" && (await page.locator(".cv-discover-run .cv-btn-stop").isDisabled()) && (await page.locator(".cv-discover-status").innerText()).trim() === "Stopping…", await page.locator(".cv-discover-run").innerText());
  check("Stop stops the collection that is running", (await page.evaluate(() => window.__calls.filter((c) => c.cmd === "cancel_collection").length)) === cancelsBefore + 1 && !(await page.evaluate(() => window.__calls.some((c) => c.cmd === "cancel_crawl"))));

  // The list is the run's, not the panel's: what happens while another tab is shown is there on return.
  await page.locator(".cv-panel .cv-tabs button", { hasText: "Backups" }).click();
  await settle(page);
  await emit([{ kind: "deviceDone", runId: run, deviceId: "dev-a", host: "192.0.2.10", os: "cisco_ios", failure: null, commands: 151, name: "core-example-1" }, { ...device("dev-d", "192.0.2.12"), name: "edge-example-4" }]);
  await page.locator(".cv-panel .cv-tabs button", { hasText: "Discover devices" }).click();
  await list.waitFor();
  await rowOf("192.0.2.12").waitFor();
  const afterAway = await rowStates();
  check("a device is named as soon as the collector says what it is called", (await cellsOf("192.0.2.12")).name === "edge-example-4" && (await cellsOf("192.0.2.10")).name === "core-example-1");
  check("and its platform is shown by name", (await cellsOf("192.0.2.10")).system === "Cisco IOS / IOS-XE", JSON.stringify(await cellsOf("192.0.2.10")));
  check("the list goes on while the tab is away, and the device now being dialled is first", JSON.stringify(afterAway) === JSON.stringify(["192.0.2.12 dialling", "192.0.2.99 failed", "192.0.2.10 collected", "192.0.2.11 collected"]), JSON.stringify(afterAway));

  // Several hundred devices: every one listed, the list inside its own scroller, the rows filtered as typed.
  await emit(Array.from({ length: 400 }, (_, n) => device(`dev-many-${n}`, `198.51.${100 + Math.floor(n / 200)}.${(n % 200) + 1}`)));
  await rowCount(404);
  const many = await list.evaluate((el) => ({ height: el.clientHeight, scrolls: el.scrollHeight > el.clientHeight, first: el.querySelector("[data-address]")?.dataset.state, last: [...el.querySelectorAll("[data-address]")].slice(-3).map((r) => r.dataset.state) }));
  check("four hundred devices are all listed, inside the list's own scroller", many.height < 420 && many.scrolls, JSON.stringify(many));
  check("with the finished ones after every device still being worked on, the one that failed first among them", many.first === "dialling" && JSON.stringify(many.last) === JSON.stringify(["failed", "collected", "collected"]), JSON.stringify(many));
  // A row that did not change is not drawn again: its element is the one it was.
  await page.evaluate(() => { window.__keptRow = document.querySelector('[data-region="discover-devices"] [data-address="198.51.100.7"]'); window.__keptRow.dataset.seen = "1"; });
  await emit([{ kind: "identified", runId: run, deviceId: "dev-many-0", os: "cisco_ios", probe: "show version" }]);
  await page.waitForFunction(() => document.querySelector('[data-region="discover-devices"] [data-address="198.51.100.1"]')?.dataset.state === "collecting");
  check("a row that did not change keeps its element when another one moves", await page.evaluate(() => document.querySelector('[data-region="discover-devices"] [data-address="198.51.100.7"]') === window.__keptRow && window.__keptRow.dataset.seen === "1"));
  await list.locator(".cv-list-filter").fill("refused");
  await rowCount(1);
  check("the filter finds a device by why it failed", (await page.locator(ROWS).first().getAttribute("data-address")) === "192.0.2.99");
  await list.locator(".cv-list-filter").fill("");

  // The run ends: nothing is left looking busy, the rows take the names the run read, and the result goes to the review.
  await emit([{ kind: "finished", runId: run, devices: 3, failed: 1, cancelled: true }]);
  await page.waitForFunction(() => document.querySelector('[data-region="discover-devices"]')?.dataset.ended === "true" && document.querySelector('[data-region="discover-devices"] [data-address="192.0.2.10"] [data-cell="name"]')?.textContent === "SW-A");
  const ended = await page.locator(ROWS).evaluateAll((rows) => ({ states: [...new Set(rows.map((r) => r.dataset.state))].sort(), names: rows.map((r) => [r.dataset.address, r.querySelector('[data-cell="name"]').textContent]).filter(([, name]) => name).map((pair) => pair.join(" ")).sort() }));
  check("when the run ends no device is left looking at work", JSON.stringify(ended.states) === JSON.stringify(["collected", "failed", "skipped"]), JSON.stringify(ended.states));
  check("and each device read has the name the run read, over the one its session showed; one not read keeps what it was called", JSON.stringify(ended.names) === JSON.stringify(["192.0.2.10 SW-A", "192.0.2.11 SW-B", "192.0.2.12 edge-example-4"]), JSON.stringify(ended.names));
  await page.waitForFunction(() => window.__cvStore.getState().discoverRun === null);
  // Three addresses ended, one of them failed: two devices were read. The run was stopped, and says so.
  check("the finished run is handed to the review, and its list stays until the next run", /Stopped before it finished: 2 devices read in full, 0 stopped part-way, 1 failed/.test(await page.locator(".cv-discover-status").innerText()) && (await list.count()) === 1, await page.locator(".cv-discover-status").innerText());

  // A run collected again from the run timeline is listed the same way, in a list of its own.
  await advanced();
  await chooseRun("col-1");
  await runInFocus("col-1");
  await page.evaluate(() => { window.__nextRun = "col-live-2"; });
  const collectStarts = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "start_collection").length);
  await region.locator('[data-action="collect-again"]').click();
  await page.waitForFunction((n) => window.__calls.filter((c) => c.cmd === "start_collection").length > n, collectStarts);
  await emit([{ kind: "started", runId: "col-live-2", targets: 1 }, { kind: "device", runId: "col-live-2", deviceId: "dev-a", host: "192.0.2.10", phase: "connecting" }]);
  await page.waitForFunction(() => document.querySelector('[data-region="discover-devices"]')?.dataset.run === "col-live-2");
  await rowCount(1);
  check("a run collected again from the timeline has a list of its own, with none of the run before", (await page.locator(ROWS).first().getAttribute("data-state")) === "dialling");
  await emit([{ kind: "finished", runId: "col-live-2", devices: 0, failed: 0, cancelled: true }]);
  await page.waitForFunction(() => window.__cvStore.getState().discoverRun === null);
  await page.evaluate(() => { window.__nextRun = undefined; window.__cvStore.getState().setCollectionRun({ busy: false, again: null }); });

  // A Discover run from the form, its devices dialled; its topology is held until released.
  const begin = async (id, targets) => {
    await page.locator('.cv-step[data-step="logins"]').locator("label", { hasText: "Username" }).first().locator("input").fill("reader");
    await page.locator('.cv-step[data-step="logins"]').locator("label", { hasText: "Password" }).first().locator("input").fill("not-a-real-password");
    await page.evaluate((run) => { window.__nextRun = run; window.__holdTopology = true; window.__releaseTopology = undefined; }, id);
    const before = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "start_collection").length);
    await page.locator('.cv-discover-run [data-region="crawl-start"]').click();
    await page.waitForFunction((n) => window.__calls.filter((c) => c.cmd === "start_collection").length > n, before);
    await emit([{ kind: "started", runId: id, targets }]);
    await page.waitForFunction((run) => document.querySelector('[data-region="discover-devices"]')?.dataset.run === run, id);
  };
  const built = async () => {
    await page.waitForFunction(() => typeof window.__releaseTopology === "function");
    await page.evaluate(() => { window.__releaseTopology(); window.__holdTopology = false; });
    await page.waitForFunction(() => window.__cvStore.getState().discoverRun === null);
    await settle(page);
  };
  const statusNow = async () => ((await page.locator(".cv-discover-status").innerText()) ?? "").trim();

  // A run that ended by itself: one device answered, four addresses did
  // not. The headline counts as the chips do, the addresses that failed are
  // listed above the device read, and once the last device has ended the
  // status says the result is being built, not that a device is collected.
  {
    const r = "col-live-3";
    await begin(r, 5);
    const failedHosts = ["192.0.2.21", "192.0.2.22", "192.0.2.23", "192.0.2.24"];
    await emit([
      { kind: "device", runId: r, deviceId: "dev-a", host: "192.0.2.10", phase: "connecting" },
      { kind: "step", runId: r, deviceId: "dev-a", stepId: "show running-config", cmd: "show running-config", status: "ok", rows: 1, durationMs: 5, context: null },
      { kind: "deviceDone", runId: r, deviceId: "dev-a", host: "192.0.2.10", os: "cisco_ios", failure: null, commands: 1 },
      ...failedHosts.flatMap((host, n) => [
        { kind: "device", runId: r, deviceId: `dev-f${n}`, host, phase: "connecting" },
        { kind: "deviceDone", runId: r, deviceId: `dev-f${n}`, host, os: null, failure: "timeout", commands: 0 },
      ]),
      { kind: "finished", runId: r, devices: 5, failed: 4, cancelled: false },
    ]);
    await page.waitForFunction(() => document.querySelector('[data-region="discover-devices"]')?.dataset.ended === "true");
    await page.waitForFunction(() => typeof window.__releaseTopology === "function");
    const building = await statusNow();
    check("once the last device has ended the status says the result is being built, and names no device as being collected", building === "Every device has ended. Building the result…" && !/Collecting|192\.0\.2\./.test(building), building);
    await built();
    const headline = await statusNow();
    const chipsSaid = (await list.locator('[data-field="discover-device-counts"] button').allInnerTexts()).map((x) => x.trim()).join(" · ");
    check("the headline counts the device read apart from the addresses that failed, as the chips do", /^Collected 1 device, 4 failed/.test(headline) && chipsSaid === "1 collected · 4 failed", `${headline} | ${chipsSaid}`);
    const listed = await rowStates();
    check("the addresses that failed are listed above the device that was read", JSON.stringify(listed) === JSON.stringify([...failedHosts.map((h) => `${h} failed`), "192.0.2.10 collected"]), JSON.stringify(listed));
  }

  // Stopped while it is still starting: the press shows at once, the start
  // ends as stopped, and the devices of the run before are not left standing
  // beside a run that contacted none.
  {
    check("the run before has its devices listed", (await list.count()) === 1);
    await page.evaluate(() => { window.__holdStart = true; });
    await page.locator('.cv-discover-run [data-region="crawl-start"]').click();
    await page.waitForFunction(() => Boolean(window.__stopStart));
    await settle(page);
    check("a run that is starting says so, and lists nothing of the run before", (await page.locator(".cv-discover-status").innerText()).trim() === "Starting…" && (await list.count()) === 0, await page.locator(".cv-discover-status").innerText());
    const stop = page.locator(".cv-discover-run .cv-btn-stop");
    await stop.click();
    await settle(page);
    check("Stop shows that it was pressed while the run is starting", (await stop.innerText()).trim() === "Stopping…" && (await stop.isDisabled()), await stop.innerText());
    await page.evaluate(() => { window.__holdStart = false; window.__stopStart(); });
    await page.locator('.cv-discover-run [data-region="crawl-start"]').waitFor();
    check("and it ends as stopped, with no device contacted and none listed", /stopped before it began. No device was contacted/.test(await page.locator(".cv-discover-status").innerText()) && (await list.count()) === 0, await page.locator(".cv-discover-status").innerText());
  }

  // A run stopped part-way keeps what its devices had answered: each is
  // listed as not finished with what is kept, the status counts them apart
  // from the devices read and from failures, the review marks the device
  // read in part with what was not read, and the result is not called clean.
  {
    const r = "col-live-4";
    await page.evaluate(() => { window.__partial = true; });
    await begin(r, 3);
    await emit([
      { kind: "device", runId: r, deviceId: "dev-a", host: "192.0.2.10", phase: "connecting" },
      { kind: "identified", runId: r, deviceId: "dev-a", os: "cisco_ios", probe: "show version" },
      { kind: "planned", runId: r, deviceId: "dev-a", steps: 53, skipped: 30 },
      { kind: "step", runId: r, deviceId: "dev-a", stepId: "show version", cmd: "show version", status: "ok", rows: 1, durationMs: 5, context: null },
      { kind: "step", runId: r, deviceId: "dev-a", stepId: "show vlan brief", cmd: "show vlan brief", status: "ok", rows: 4, durationMs: 5, context: null },
      { kind: "device", runId: r, deviceId: "dev-c", host: "192.0.2.12", phase: "connecting" },
    ]);
    await rowCount(2);
    await page.locator(".cv-discover-run .cv-btn-stop").click();
    await emit([
      { kind: "deviceDone", runId: r, deviceId: "dev-a", host: "192.0.2.10", os: "cisco_ios", failure: "stopped", commands: 2 },
      // Its platform is known from its last run; it had answered nothing in this one.
      { kind: "deviceDone", runId: r, deviceId: "dev-c", host: "192.0.2.12", os: "cisco_ios", failure: "stopped", commands: 0, answered: false },
      { kind: "finished", runId: r, devices: 2, failed: 0, stopped: 2, cancelled: true },
    ]);
    await page.waitForFunction(() => document.querySelector('[data-region="discover-devices"]')?.dataset.ended === "true");
    const kept = await cellsOf("192.0.2.10");
    const early = await cellsOf("192.0.2.12");
    const states = await rowStates();
    check("a device the run was stopped on is not finished, with what it had answered counted and said to be kept",
      JSON.stringify(states) === JSON.stringify(["192.0.2.10 skipped", "192.0.2.12 skipped"]) && kept.state === "Not finished" && kept.bar === "2 of 53" && kept.doing === "The run was stopped while it was being read; what it had answered is kept", JSON.stringify({ states, kept }));
    check("one stopped before it had answered says nothing was read from it, though its platform is known", early.state === "Not finished" && early.doing === "The run was stopped before it had answered anything; nothing was read from it", JSON.stringify(early));
    await built();
    const headline = await statusNow();
    check("a stopped run says it was stopped and what it kept, never that it reached no device",
      /^Stopped before it finished: 0 devices read in full, 2 stopped part-way, 0 failed/.test(headline) && /marked Read in part/.test(headline) && !/reached no device/.test(headline), headline);
    check("a device the run was stopped on is not listed as one that failed", (await page.locator('.cv-panel [data-region="discover-failed"]').count()) === 0);
    const reviewed = ((await page.locator(".cv-panel .cv-discover-table").textContent()) ?? "");
    check("the device is offered to the review, marked as read in part with what was not read", reviewed.includes("SW-A") && reviewed.includes("Read in part: the run was stopped."), reviewed.slice(0, 300));
    const common = await page.locator('.cv-panel [data-hint="part-common"]').allInnerTexts();
    check("what neither of the two was read for is said once, above the table, and on a row only what is its own",
      common.length === 1 && common[0] === "Not read on any of the 2 devices read in part: routes, spanning tree." && !/routes/.test(reviewed)
        && reviewed.includes("Read in part: the run was stopped. Also not read: VRFs."), JSON.stringify({ common, reviewed: reviewed.slice(0, 400) }));
    const refusedRow = page.locator(".cv-panel .cv-discover-table tbody tr", { hasText: "FW-EXAMPLE-1" });
    const how = refusedRow.locator('[data-cell="how"]');
    check("a device that refused the enable password is listed as that, unticked, and never as logged in to",
      (await how.innerText()).trim() === "Enable password refused" && /Nothing here was read from it/.test((await how.getAttribute("title")) ?? "") && !(await refusedRow.locator('input[type="checkbox"]').isChecked()) && !(await how.evaluate((el) => el.classList.contains("cv-reached"))), await refusedRow.innerText().catch(() => "missing"));
    const said = (await page.locator(".cv-discover").first().textContent()) ?? "";
    check("and nothing flagged is not called a clean result",
      !said.includes("Nothing found to flag.") && said.includes("Nothing flagged in what was read.") && said.includes("The run was stopped before it finished, so this is not a clean result"),
      ((await page.locator(".cv-discover .cv-empty, .cv-discover .cv-findings").allInnerTexts()).join(" | ")).slice(0, 300));
    await page.evaluate(() => { window.__partial = false; window.__holdTopology = false; window.__nextRun = undefined; });
  }
}

// ------------------------------------------------ the last run's result, one press away
// A run's result is kept in memory until the project is closed. Opened
// again later the tab is empty, while the run itself is kept with the
// project: the newest run that has a result is named above the form, and
// one press builds it into the review, with the device that failed.
{
  await page.reload({ waitUntil: "networkidle" });
  await settle(page);
  await page.evaluate(({ r, d }) => {
    // Newer than both kept runs: a preview of a plan, and a run still going. Neither has a result to open.
    // The run itself says what its devices came to: one read, three that failed.
    window.__runs = [
      { ...r[0], id: "col-going", startedMs: r[0].startedMs + 120000, finishedMs: null, status: "running" },
      { ...r[0], id: "col-plan", startedMs: r[0].startedMs + 60000, finishedMs: r[0].startedMs + 61000, planOnly: true },
      { ...r[0], read: 1, failed: 3, stopped: 0 },
      ...r.slice(1),
    ];
    // Three devices of the run failed: two refused the login, one timed out.
    const failed = (host, failure) => ({ ...d.devices[0], deviceId: `dev-${host}`, host, os: null, failure, plan: null });
    window.__detail = { ...d, devices: [...d.devices, failed("192.0.2.99", "auth"), failed("192.0.2.98", "timeout"), failed("192.0.2.97", "auth")] };
  }, { r: runs, d: detail });
  await page.locator(".cv-project-open").first().click();
  await settle(page);
  await page.locator(".cv-panel .cv-tabs button", { hasText: "Discover devices" }).click();
  const last = page.locator('.cv-panel [data-region="discover-last-run"]');
  await last.waitFor();
  const said = (await last.innerText()).replace(/\s+/g, " ");
  check("an empty Discover tab names the newest run that has a result, not a preview or a run still going",
    (await last.getAttribute("data-run")) === "col-1" && /^Run of .+: 1 device, 3 failed\. Open its result$/.test(said.trim()), said);
  // Named as the run is named everywhere: by when it began, to the second.
  const col1Name = await page.evaluate(async (ms) => (await import("/src/lib/runName.ts")).runName(ms), runs[0].startedMs);
  const toTheMinute = await page.evaluate(async (ms) => (await import("/src/lib/timeFormat.ts")).formatTime(ms, window.__cvStore.getState().settings.timeFormat, false), runs[0].startedMs);
  check("the run is offered by the name it has on the timeline, which is to the second", said.trim().startsWith(`Run of ${col1Name}: `) && col1Name !== toTheMinute && col1Name.length > toTheMinute.length, `${said} | ${col1Name} | ${toTheMinute}`);
  check("above the form", await last.evaluate((el) => Boolean(el.compareDocumentPosition(document.querySelector('.cv-discover [data-step="seeds"]')) & Node.DOCUMENT_POSITION_FOLLOWING)));
  // A run that ends while the tab is empty, as one collected from Advanced
  // does without filling the review, is the one named from then on.
  await page.evaluate(() => {
    window.__runsBefore = window.__runs;
    window.__runs = [{ ...window.__runs.find((x) => x.id === "col-1"), id: "col-newer", startedMs: Date.now(), finishedMs: Date.now() + 1000 }, ...window.__runs];
    window.__cvStore.setState((s) => ({ runsEnded: s.runsEnded + 1 }));
  });
  await page.waitForFunction(() => document.querySelector('.cv-panel [data-region="discover-last-run"]')?.dataset.run === "col-newer", null, { timeout: 10_000 }).catch(() => {});
  check("a run that ends while the tab is empty is the one named next", (await last.getAttribute("data-run")) === "col-newer", await last.getAttribute("data-run"));
  await page.evaluate(() => {
    window.__runs = window.__runsBefore;
    window.__cvStore.setState((s) => ({ runsEnded: s.runsEnded + 1 }));
  });
  await page.waitForFunction(() => document.querySelector('.cv-panel [data-region="discover-last-run"]')?.dataset.run === "col-1", null, { timeout: 10_000 });
  const callsBefore = await page.evaluate(() => window.__calls.length);
  await last.locator('[data-action="open-last-run"]').click();
  await page.locator(".cv-panel .cv-discover-table tbody tr").first().waitFor();
  const sent = await page.evaluate((n) => window.__calls.slice(n).map((c) => ({ cmd: c.cmd, args: c.args })), callsBefore);
  const builtAgain = sent.find((c) => c.cmd === "collection_topology");
  check("one press builds that run's whole topology",
    builtAgain?.args.runId === "col-1" && builtAgain.args.options.collapseBundles === true && builtAgain.args.options.collapseStacks === true && builtAgain.args.options.placeholders === true && builtAgain.args.options.minConfidence === 0,
    JSON.stringify(builtAgain?.args ?? null));
  check("and sends nothing to the network", !sent.some((c) => /^(start_|cancel_|ssh_)/.test(c.cmd)), sent.map((c) => c.cmd).join(","));
  const tableText = (await page.locator(".cv-panel .cv-discover-table").textContent()) ?? "";
  check("its devices are in the review's table", tableText.includes("SW-A") && tableText.includes("SW-B"), tableText.slice(0, 200));
  const status = await page.locator(".cv-discover-status").innerText();
  // Counted as the line that offered it counts the run: the devices it reached.
  // The result is drawn far below the form it was asked for from: the panel
  // goes to it, the keyboard with it, and the bar in sight says what opened.
  const went = await page.evaluate(() => {
    const body = document.querySelector(".cv-panel .cv-discover-scroll").getBoundingClientRect();
    const at = document.querySelector('[data-region="discover-result"]').getBoundingClientRect();
    const bar = document.querySelector(".cv-discover-run-summary");
    return { top: at.top - body.top, high: body.height, focused: document.activeElement?.getAttribute("data-region"), bar: bar.textContent, barIn: bar.getBoundingClientRect().bottom <= window.innerHeight };
  });
  check("the panel goes to the result, and the bar in sight says which run was opened",
    went.top >= -1 && went.top < went.high && went.focused === "discover-result" && went.barIn && /opened again/.test(went.bar), JSON.stringify(went));
  check("the status says which run it is and that it was opened again, named and counted as it was offered", status.startsWith(`The run of ${col1Name}, opened again: 1 device, 3 failed. Nothing was sent to the network.`) && !status.includes("col-1"), status);
  const failedList = page.locator('.cv-panel [data-region="discover-failed"]');
  const failedText = (await failedList.textContent()) ?? "";
  check("the devices that failed are listed, with why", /3 devices could not be read/.test(failedText) && failedText.includes("192.0.2.99") && /login was refused/i.test(failedText), failedText.slice(0, 200));
  check("and the line goes once there is a result to look at", (await last.count()) === 0);

  // The devices that failed, by cause; a cause's addresses, or all of them,
  // become the seeds of the next run or are copied. Nothing is started.
  await failedList.locator("summary").click();
  const causes = (await failedList.locator(".cv-failure-group h5").evaluateAll((hs) => hs.map((h) => h.firstChild.textContent.trim() + " " + h.querySelector(".cv-muted").textContent)));
  check("they are grouped by why, each cause counted", JSON.stringify(causes) === JSON.stringify(["The login was refused (2)", "A command timed out and the session closed (1)"]), JSON.stringify(causes));
  const refused = failedList.locator(".cv-failure-group", { hasText: "The login was refused" });
  check("a device's line does not repeat the reason its group is headed by", (await refused.locator('li[data-address="192.0.2.99"]').innerText()).trim() === "192.0.2.99");
  const seedBox = page.locator('section[data-step="seeds"] input.cv-input').first();
  await seedBox.fill("198.51.100.1");
  const startsBefore = await page.evaluate(() => window.__calls.filter((c) => /^start_/.test(c.cmd)).length);
  const groupSeed = refused.locator('[data-scope="group"] [data-action="failed-as-seeds"]');
  check("one cause among several has its own buttons, counting its devices", (await groupSeed.innerText()).trim() === "Use these 2 as the seeds", await groupSeed.innerText().catch(() => "missing"));
  await groupSeed.click();
  check("pressed, that cause's addresses are the seeds, in place of what was there", (await seedBox.inputValue()) === "192.0.2.99, 192.0.2.97", await seedBox.inputValue());
  check("and the list says so", /Seed devices now holds these 2 addresses/.test(await failedList.locator('[data-hint="failed-note"]').innerText().catch(() => "")));
  const allSeed = failedList.locator('[data-scope="all"] [data-action="failed-as-seeds"]');
  check("the whole list has the same button, counting every device", (await allSeed.innerText()).trim() === "Use these 3 as the seeds", await allSeed.innerText().catch(() => "missing"));
  await allSeed.click();
  check("pressed, every address that failed is a seed", (await seedBox.inputValue()) === "192.0.2.99, 192.0.2.98, 192.0.2.97", await seedBox.inputValue());
  check("and nothing is started: the person still presses Discover", (await page.evaluate(() => window.__calls.filter((c) => /^start_/.test(c.cmd)).length)) === startsBefore);
  // The clipboard, stood in for: what is written is what is checked.
  await page.evaluate(() => {
    window.__copied = [];
    Object.defineProperty(navigator, "clipboard", { value: { writeText: (x) => { window.__copied.push(x); return Promise.resolve(); } }, configurable: true });
  });
  await failedList.locator(".cv-failure-group", { hasText: "A command timed out" }).locator('[data-action="failed-copy"]').click();
  await failedList.locator('[data-scope="all"] [data-action="failed-copy"]').click();
  await page.waitForFunction(() => window.__copied.length === 2);
  const copied = await page.evaluate(() => window.__copied);
  check("Copy addresses copies a cause's addresses, or all of them, one a line", JSON.stringify(copied) === JSON.stringify(["192.0.2.98", "192.0.2.99\n192.0.2.98\n192.0.2.97"]), JSON.stringify(copied));
  check("and says how many", /3 addresses copied/.test(await failedList.locator('[data-hint="failed-note"]').innerText().catch(() => "")));

  // One run is one reading, however its result comes to the review. The
  // result opened from the kept run is added to the diagram; the same run
  // then hands its result over as it does when it ends by itself, told
  // with when it ended as it is kept. No device is then said to have had
  // its tables read again: nothing was.
  await page.locator("button", { hasText: /^Select all \d+$/ }).first().click();
  await settle(page);
  await page.locator("button").filter({ hasText: /^Add .* to diagram$/ }).last().click();
  const review = page.locator(".cv-reconcile");
  await review.waitFor();
  await review.locator("button", { hasText: /^Apply \d+ changes?$/ }).click();
  await settle(page);
  await page.waitForFunction(() => document.querySelector(".cv-change")?.dataset.state === "same", null, { timeout: 10_000 }).catch(() => {});
  const report = page.locator(".cv-change");
  check("the kept run's result, added to the diagram, leaves the diagram matching the run", (await report.getAttribute("data-state")) === "same" && (await report.getAttribute("data-applied")) === "true", await report.innerText().catch(() => "missing"));
  const kept = await page.evaluate(() => window.__runs.find((x) => x.id === "col-1"));
  await page.evaluate((run) => {
    window.__cvStore.getState().setDiscoverRun({ runId: run.id, status: "", failures: [], startedMs: run.startedMs });
    window.__cvEmit("corelens://collection", { kind: "finished", runId: run.id, devices: 4, failed: 3, cancelled: false, finishedMs: run.finishedMs });
  }, kept);
  await page.waitForFunction(() => /^Collected /.test(document.querySelector(".cv-discover-status")?.textContent ?? ""), null, { timeout: 10_000 }).catch(() => {});
  await settle(page);
  const liveStatus = await page.locator(".cv-discover-status").innerText();
  check("the same run's result as it ends by itself is named by the same name", liveStatus.includes(`the run of ${col1Name}`), liveStatus);
  const afterLive = (await report.count()) ? (await report.innerText()).replace(/\s+/g, " ") : "missing";
  check("and is the same reading: no device is said to have had its tables read again",
    (await report.locator('[data-hint="change-reread"]').count()) === 0 && !/read again/i.test(afterLive) && (await report.getAttribute("data-state")) === "same", afterLive.slice(0, 300));
}

// However many runs a project keeps, what is done with them is in reach of
// the rows; and a run that only planned read no device.
{
  await page.evaluate(() => {
    const one = window.__runs?.[0] ?? { id: "col-1", projectId: "collect", seed: "192.0.2.10", startedMs: 1756000000000, finishedMs: 1756000009000, status: "finished", planOnly: false, diagnosticDir: null, source: "live", devices: 7 };
    window.__runs = Array.from({ length: 50 }, (_, i) => ({ ...one, id: `col-${i}`, startedMs: one.startedMs - i * 60000, devices: 7, read: 7, failed: 0, stopped: 0, planOnly: i === 1 }));
    window.__cvStore.setState((s) => ({ runsEnded: s.runsEnded + 1 }));
  });
  await page.locator(".cv-panel .cv-tabs button", { hasText: "Discover devices" }).click();
  await advanced();
  await page.waitForFunction(() => document.querySelectorAll('[data-region="run-timeline"] li[data-run]').length === 50, null, { timeout: 10_000 }).catch(() => {});
  const reach = await timelineRegion.evaluate((el) => {
    const rows = [...el.querySelectorAll("li[data-run]")];
    return { runs: rows.length, away: Math.round(el.querySelector('[data-action="compare-picked"]').getBoundingClientRect().top - rows[0].getBoundingClientRect().top), window: innerHeight, plan: rows[1].querySelector('[data-field="run-counts"]').textContent };
  });
  check("with fifty runs listed, Compare is still within half a window of the newest", reach.runs === 50 && reach.away < reach.window * 0.6, JSON.stringify(reach));
  check("and the run that only planned says its devices were planned, not read", /7 devices planned/.test(reach.plan) && !/read/.test(reach.plan), reach.plan);
  await page.evaluate(() => { window.__runs = null; window.__cvStore.setState((s) => ({ runsEnded: s.runsEnded + 1 })); });
  await page.waitForFunction(() => document.querySelectorAll('[data-region="run-timeline"] li[data-run]').length === 2, null, { timeout: 10_000 }).catch(() => {});
}

// Where a run kept every reply, the window names that folder and shows it;
// the folder of captures to import is picked rather than only typed.
{
  await page.evaluate(() => { window.__detail = null; window.__runs = null; });
  await page.locator(".cv-panel .cv-tabs button", { hasText: "Discover devices" }).click();
  await advanced();
  await settle(page);
  await runRow("col-1").locator(".cv-timeline-run").click();
  await settle(page);
  const kept = page.locator('[data-region="collect"] [data-region="collect-replies-folder"]');
  check("a run that kept its replies names their folder", (await kept.count()) === 1 && /\/tmp\/diag/.test(await kept.innerText()), await kept.innerText().catch(() => "missing"));
  const show = kept.locator('[data-action="show-in-folder"]');
  await show.click();
  await settle(page);
  const opened = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "open_attachment").at(-1)?.args ?? null);
  check("with Show in folder beside it, which shows that folder", (await show.innerText()) === "Show in folder" && opened?.path === "/tmp/diag" && opened.reveal === true, JSON.stringify(opened));
  await runRow("col-0").locator(".cv-timeline-run").click();
  await settle(page);
  check("a run that kept none names no folder", (await kept.count()) === 0);

  const importBox = page.locator('[data-region="import-captures"]');
  await page.evaluate(() => { window.__picked = "/captures/branch"; });
  await importBox.locator('[data-action="import-captures-browse"]').click();
  await settle(page);
  const asked = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "plugin:dialog|open").at(-1)?.args?.options ?? null);
  check("Browse beside the folder of captures asks for a folder and puts it in the field",
    (await importBox.locator('[data-field="import-captures-folder"]').inputValue()) === "/captures/branch" && asked?.directory === true && !(await importBox.locator('[data-action="import-captures"]').isDisabled()),
    JSON.stringify(asked));
  await page.evaluate(() => { window.__picked = null; });
  await importBox.locator('[data-action="import-captures-browse"]').click();
  await settle(page);
  check("and a picker closed without a folder leaves the field as it was", (await importBox.locator('[data-field="import-captures-folder"]').inputValue()) === "/captures/branch");
  await importBox.locator('[data-field="import-captures-folder"]').fill("");

  // A run started here with the diagnostic tick: when it ends, its folder is named under the tick.
  await page.evaluate(() => {
    window.__cvStore.getState().setDiscoverRun({ runId: "col-1", status: "", failures: [], planOnly: true, keepDiagnostic: true });
    window.__cvEmit("corelens://collection", { kind: "finished", runId: "col-1", devices: 1, failed: 0, cancelled: false });
  });
  const named = page.locator(".cv-support-result");
  await named.waitFor({ timeout: 5000 }).catch(() => {});
  check("a run that kept every reply names their folder when it ends", (await named.count()) === 1 && /\/tmp\/diag/.test(await named.innerText()) && /replies/.test(await named.innerText()), await named.innerText().catch(() => "missing"));
  await named.locator('[data-action="show-in-folder"]').click();
  await settle(page);
  const shown = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "open_attachment").at(-1)?.args ?? null);
  check("and Show in folder there shows it", shown?.path === "/tmp/diag" && shown.reveal === true, JSON.stringify(shown));
}

await browser.close();
console.log(failures ? `\n${failures} failed` : "\nall passed");
process.exit(failures ? 1 : 0);
