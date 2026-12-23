// The Collect tab — the plan preview per device (recognised as,
// each command with its gate, parser and tables; each skip with its
// reason), the command log with status, duration and rows, a kept reply,
// and the tables a run filled. Stubbed backend. Invented names and
// documentation addresses.
import { chromium, settle, openSettingsSection } from "./harness.mjs";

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
// What collection_diff answers for col-0 → col-1.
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
const shadowLines = [
  { os: "cisco_ios", cmd: "show ip arp", parser: "textfsm:cisco_ios_show_ip_arp", compared: 12, mismatches: 0, errors: 0, lastDetail: null },
  { os: "cisco_ios", cmd: "show version", parser: "textfsm:cisco_ios_show_version", compared: 3, mismatches: 1, errors: 0, lastDetail: "row 0 field uptime: \"3 weeks\" vs \"3 weeks, 2 days\"" },
];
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
// Discover's form is four steps; the engine, a dry run, the SNMP walks
// and the engine's own view (the old Collect tab) are under Advanced, folded.
const advanced = async () => {
  const d = page.locator("details.cv-discover-advanced");
  if (!(await d.evaluate((el) => el.open))) { await d.locator("summary").click(); await settle(page); }
};
await page.addInitScript(({ p, r, d, a, sh, tp, rd }) => {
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
      if (cmd === "get_settings") return Promise.resolve({ ...window.__settings, ...(window.__shadowSetting ? { collectorShadow: "true" } : {}) });
      // The switch that lets the two session engines be compared: off unless a check below turns it on.
      if (cmd === "app_info") return Promise.resolve({ version: "2.24.0", dataDir: "/nowhere", documentVersion: 1, sessionEngine: "sidecar", sessionEngines: window.__enginesOn === true });
      // The switch in force: Settings → Session engines, turned on below
      // by a click there or by a check.
      if (cmd === "session_engine_switch") return Promise.resolve({ on: window.__enginesOn === true, setting: window.__enginesOn === true, variable: null });
      if (cmd === "session_engine_switch_set") { window.__enginesOn = args.on === true; return Promise.resolve({ on: window.__enginesOn, setting: window.__enginesOn, variable: null }); }
      if (cmd === "session_engines") {
        window.__chosen = window.__chosen ?? {};
        return Promise.resolve(["cisco_asa", "cisco_ios"].map((os) => {
          const chosen = window.__chosen[os] ?? null;
          return { os, vendor: "Cisco", name: os, catalog: "sidecar", chosen, engine: window.__enginesOn ? chosen ?? "sidecar" : "sidecar", rustSession: "unverified", environment: false };
        }));
      }
      if (cmd === "session_engine_set") {
        window.__chosen = window.__chosen ?? {};
        if (args.engine) window.__chosen[args.os] = args.engine; else delete window.__chosen[args.os];
        return Promise.resolve(["cisco_asa", "cisco_ios"].map((os) => ({ os, vendor: "Cisco", name: os, catalog: "sidecar", chosen: window.__chosen[os] ?? null, engine: window.__chosen[os] ?? "sidecar", rustSession: "unverified", environment: false })));
      }
      if (cmd === "set_setting") {
        if (args.key === "collectorShadow") window.__shadowSetting = args.value === "true";
        else if (args.value === null || args.value === undefined) delete window.__settings[args.key];
        else window.__settings[args.key] = args.value;
        return Promise.resolve();
      }
      if (cmd === "shadow_report") return Promise.resolve(sh);
      // Built again once a link was entered by hand: the builder draws it
      // over the CDP cable on that port, marked as entered by hand.
      if (cmd === "collection_topology") return Promise.resolve(window.__settings.manualLinks ? { ...tp, graph: { ...tp.graph, links: [{ a: { node: "n-a", port: "GigabitEthernet1/0/1" }, b: { node: "n-fw", port: "GigabitEthernet1/2" }, kind: "manual", confidence: 1.0, both_directions: true, bundle: null, evidence: [{ device: "", command: "", note: "Entered by hand; it replaces what discovery drew on these ports" }] }, tp.graph.links[1]] } } : tp);
      if (cmd === "collection_diff") return Promise.resolve(rd);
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
      if (cmd === "run_diff") return Promise.resolve({ before: { id: args.before, source: "live", atKind: "reply" }, after: { id: args.after, source: "live", atKind: "reply" }, citedTo: "command", changes: [], counts: [], facts: [], notVisited: [] });
      if (cmd === "run_timeline") return Promise.resolve({ runs: [], pinned: 0, maxPinned: 10, keptRuns: 0 });
      if (cmd === "collection_run") return Promise.resolve(d);
      if (cmd === "collection_table") return Promise.resolve(args.table === "arp" ? a : []);
      if (cmd === "collection_raw") return Promise.resolve("Cisco IOS Software, C2960X Software\nnot-a-real-secret was <removed-by-corelens>");
      // A run id of its own where a check below asks for one.
      if (cmd === "start_collection") return Promise.resolve(window.__nextRun ?? "col-2");
      return Promise.resolve([]);
    },
  };
}, { p: project, r: runs, d: detail, a: arpRows, sh: shadowLines, tp: topology, rd: runDiff });

page.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));
await page.goto(URL, { waitUntil: "networkidle" });
await settle(page);
await page.locator(".cv-project-open").first().click();
await settle(page);
await page.locator(".cv-panel .cv-tabs button", { hasText: "Discover devices" }).click();
await advanced();
await page.waitForSelector('[data-region="collect"]');
const region = page.locator('[data-region="collect"]');
check("the Collect tab opens with its help and a run to pick", await region.locator("p.cv-help").first().isVisible() && (await region.locator('[data-region="collect-runs"] select option').count()) === 3);

await region.locator('[data-region="collect-runs"] select').selectOption("col-1");
await page.waitForSelector('[data-region="collect-devices"]');
const deviceRow = region.locator('[data-region="collect-devices"] tbody tr').first();
check("the device row says what it was recognised as and what it can do", (await deviceRow.textContent()).includes("cisco_ios") && (await deviceRow.textContent()).includes("ospf"));

const plan = region.locator('[data-region="collect-plan"]');
check("the plan preview lists each command with its gate, parser and tables", (await plan.locator(":scope > table tbody tr").count()) === 3 && (await plan.textContent()).includes("cap.ospf") && (await plan.textContent()).includes("textfsm:cisco_ios_show_version") && (await plan.textContent()).includes("routing_neighbor"));
check("the plan preview counts what will be sent and what was skipped", (await plan.locator("p.cv-help").textContent()).includes("3 commands will be sent") && (await plan.locator("p.cv-help").textContent()).includes("1 skipped"));
await plan.locator("details summary").click();
check("a skipped command says why", (await plan.locator("details").textContent()).includes("gate `cap.bgp` is not met"));
check("light before heavy in the preview", (await plan.locator(":scope > table tbody tr").nth(2).textContent()).includes("show running-config"));

const log = region.locator('[data-region="collect-log"]');
check("the command log shows status, rows and duration per command", (await log.locator("tbody tr").count()) === 3 && (await log.locator("tbody tr").nth(1).textContent()).includes("120 ms") && (await log.locator("tbody tr").nth(2).textContent()).includes("unsupported"));
check("a failure keeps its reason", (await log.locator("tbody tr").nth(2).textContent()).includes("rejected by device"));
check("a reply that was not kept says so", (await log.locator("tbody tr").nth(2).textContent()).includes("not kept"));
await log.locator("tbody tr").nth(1).getByRole("button", { name: "Show reply" }).click();
await page.waitForSelector('[data-region="collect-raw"]');
check("a kept reply is read from the run's folder by its reference",
  (await region.locator('[data-region="collect-raw"] pre').textContent()).includes("<removed-by-corelens>")
  && (await page.evaluate(() => window.__calls.some((c) => c.cmd === "collection_raw" && c.args.runId === "col-1" && c.args.rawRef === "192.0.2.10/002-show-version.txt"))));

const tables = region.locator('[data-region="collect-tables"]');
check("only tables with rows are offered", (await tables.locator("button").count()) === 2 && (await tables.textContent()).includes("arp · 3 rows"));
await tables.getByRole("button", { name: /^arp/ }).click();
await page.waitForSelector('[data-region="collect-table"]');
check("a table shows its rows by column", (await region.locator('[data-region="collect-table"] tbody tr').count()) === 3 && (await region.locator('[data-region="collect-table"] thead').textContent()).includes("mac"));

// Shadow mode — the tick is a project setting, the log shows each verdict, the report counts per platform and command.
const shadowTick = region.locator("label.cv-check", { hasText: "Shadow the Rust parser" }).locator("input");
check("the shadow tick starts off", !(await shadowTick.isChecked()));
await shadowTick.check();
await page.waitForFunction(() => window.__calls.some((c) => c.cmd === "set_setting" && c.args.key === "collectorShadow")).catch(() => {});
check("ticking it stores the project setting", await page.evaluate(() => window.__calls.some((c) => c.cmd === "set_setting" && c.args.key === "collectorShadow" && c.args.value === "true")));
const versionRow = region.locator('[data-region="collect-log"] tbody tr').nth(1);
check("the log shows a mismatch, with what differed on hover", (await versionRow.textContent()).includes("mismatch") && (await versionRow.locator("td[title]").getAttribute("title")).includes("field uptime"));
const report = region.locator('[data-region="collect-shadow"]');
check("the report lists each command both parsers read", (await report.locator("tbody tr").count()) === 2);
check("a command with a mismatch is marked, one with none is not", (await report.locator("tbody tr").nth(1).getAttribute("class")).includes("is-warning") && !((await report.locator("tbody tr").nth(0).getAttribute("class")) ?? "").includes("is-warning"));

// The topology — built with the toggles, summarised, its links with evidence, handed to Discover devices.
const topoRegion = region.locator('[data-region="collect-topology"]');
await topoRegion.locator("label.cv-check", { hasText: "Stacks as one node" }).locator("input").uncheck();
await topoRegion.locator("select").selectOption("0.7");
await topoRegion.getByRole("button", { name: "Build topology" }).click();
await page.waitForSelector('[data-region="collect-topology-summary"]');
const built = await page.evaluate(() => window.__calls.find((c) => c.cmd === "collection_topology"));

// The built topology written out, three ways.
for (const [label, ext, needle] of [["Export JSON", "json", '"links"'], ["Export CSV", "csv", "a_device,a_port,b_device"], ["Export markdown", "md", "# Topology from collection col-1"]]) {
  await region.locator('[data-region="collect-topology-export"] button', { hasText: label }).click();
  await settle(page);
  const saved = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "save_export").at(-1)?.args ?? null);
  const target = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "pick_export_target").at(-1)?.args ?? null);
  const body = saved ? Buffer.from(saved.contentsB64, "base64").toString("utf8") : "";
  check(`the topology's ${label} writes a .${ext}`, target?.filename === `topology-col-1.${ext}` && body.includes(needle), `${target?.filename} ${body.slice(0, 80)}`);
}

// The selected run against an earlier one.
{
  const diff = region.locator('[data-region="collect-diff"]');
  const against = diff.locator("select");
  check("the comparison offers the earlier run and not the one selected", (await against.locator('option[value="col-0"]').count()) === 1 && (await against.locator('option[value="col-1"]').count()) === 0);
  await against.selectOption("col-0");
  await diff.getByRole("button", { name: "Compare" }).click();
  await settle(page);
  const asked = await page.evaluate(() => window.__calls.find((c) => c.cmd === "collection_diff")?.args ?? null);
  check("Compare asks for the earlier run against this one", asked?.before === "col-0" && asked?.after === "col-1", JSON.stringify(asked));
  const counts = (await diff.locator('[data-region="collect-diff-counts"]').textContent()) ?? "";
  check("the counts say what changed, kind by kind", counts.includes("device: 1 new, 0 gone, 0 changed") && counts.includes("link: 0 new, 1 gone") && !counts.includes("overlay"), counts);
  const rows = diff.locator('[data-region="collect-diff-table"] tbody tr');
  check("each change is a row, a lost one marked", (await rows.count()) === 3 && ((await rows.nth(1).getAttribute("class")) ?? "").includes("is-warning") && ((await rows.nth(1).textContent()) ?? "").includes("link gone"));
  check("a changed route shows before and after", ((await rows.nth(2).textContent()) ?? "").includes("198.51.100.9") && ((await rows.nth(2).textContent()) ?? "").includes("198.51.100.13"));
  await diff.getByRole("button", { name: "Export markdown" }).click();
  await settle(page);
  const saved = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "save_export").at(-1)?.args ?? null);
  const body = saved ? Buffer.from(saved.contentsB64, "base64").toString("utf8") : "";
  check("the comparison exports as markdown", body.includes("# Collection runs compared") && body.includes("SW-A Gi1/0/1"), body.slice(0, 120));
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
  await region.locator('textarea[data-field="collect-targets"]').fill("192.0.2.10");
  await unreached.locator('li[data-address="192.0.2.7"] input').check();
  await unreached.locator('li[data-address="192.0.2.30"] input').check();
  await addButton.click();
  const typed = await region.locator('textarea[data-field="collect-targets"]').inputValue();
  check("Add as seeds puts the ticked addresses after the devices typed, and starts nothing", typed === "192.0.2.10\n192.0.2.7\n192.0.2.30" && !(await page.evaluate(() => window.__calls.some((c) => c.cmd === "start_collection"))), typed);
  check("and says so", ((await unreached.locator('[data-hint="seeds-added"]').textContent()) ?? "").includes("2 addresses added to the seeds"));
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
  check("built again, the link entered by hand is marked as such and the CDP cable on its port is gone", kinds.some((k) => k.startsWith("entered by hand")) && !kinds.some((k) => k.startsWith("cdp")), kinds.join(" | "));
  await last.locator('[data-region="collect-manual-links"] button', { hasText: "Remove" }).click();
  await settle(page);
  check("removing the last one clears the setting", !(await page.evaluate(() => "manualLinks" in window.__settings)));
}
await topoRegion.getByRole("button", { name: "Review and draw" }).click();
await settle(page);
const crawlPanelText = (await page.locator(".cv-panel").textContent()) ?? "";
check("Review and draw opens Discover devices with the built devices", crawlPanelText.includes("Topology from collection run col-1: 3 devices") && crawlPanelText.includes("SW-A") && crawlPanelText.includes("SW-B"));
{
  // Handed over as a crawl hands them over: the way out a row of its own,
  // named by a default route and unticked, and nothing chosen by role ticks it.
  const rows = page.locator(".cv-panel .cv-discover-table tbody tr");
  const out = rows.filter({ hasText: "203.0.113.1" });
  check("the review lists the way out as one, unticked", (await out.count()) === 1 && /The way out: named by a default route/.test(await out.innerText()) && !(await out.locator('input[type="checkbox"]').isChecked()), await out.innerText().catch(() => "missing"));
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
await region.locator('[data-region="collect-runs"] select').selectOption("col-1");
await page.waitForSelector('[data-region="collect-log"]');

// Starting a preview sends exactly the declared input, with the saved login and no typed one.
await region.locator('textarea[data-field="collect-targets"]').fill("192.0.2.10\n192.0.2.11");
await region.locator("select", { has: page.locator('option[value="cred-ssh"]') }).first().selectOption("cred-ssh");
// An API login and the FMC that manages the FTDs.
const apiSelect = region.locator('select[aria-label="API login"]');
check("the API login offers only API logins", (await apiSelect.locator('option[value="cred-api"]').count()) === 1 && (await apiSelect.locator('option[value="cred-ssh"]').count()) === 0);
check("and the SSH login does not offer an API one", (await region.locator('select', { has: page.locator('option[value="cred-ssh"]') }).first().locator('option[value="cred-api"]').count()) === 0);
await apiSelect.selectOption("cred-api");
await region.locator(".cv-field", { has: page.locator('span:text-is("FMC for FTDs")') }).locator("input").fill("192.0.2.5");
await region.locator('select[aria-label="SNMP if SSH fails"]').selectOption("cred-snmp");
// With the switch off, the default, the two session engines cannot be compared: nothing offers it.
const sessionTick = region.locator('input[data-field="session-shadow"]');
check("with the session-engine switch off, no comparison is offered", (await sessionTick.count()) === 0 && (await region.locator('[data-hint="session-shadow-logins"]').count()) === 0);
await region.getByRole("button", { name: "Preview plan" }).click();
await settle(page);
const started = await page.evaluate(() => window.__calls.find((c) => c.cmd === "start_collection"));
check("a run not ticked asks for no comparison", !!started && started.args.input.sessionShadow === undefined, JSON.stringify(started?.args.input));
check("Preview plan sends the input with planOnly and the saved login", !!started && started.args.input.planOnly === true && started.args.input.credentialId === "cred-ssh" && started.args.input.targets.includes("192.0.2.11") && started.args.credentials === undefined);
check("the SNMP fallback login travels with the input", !!started && started.args.input.snmpCredentialId === "cred-snmp");
check("the API login and the FMC travel with the input", !!started && started.args.input.apiCredentialId === "cred-api" && started.args.input.fmcHost === "192.0.2.5");
check("nothing typed travels when a saved login is chosen", !!started && !("password" in (started.args.credentials ?? {})));

// The run outlives the tab. A step the collector reports while
// another tab is shown is in the live log when Collect is shown again, and
// the finish is still acted on.
await page.evaluate(() => window.__cvEmit("corelens://collection", { kind: "started", runId: "col-2" }));
await page.evaluate(() => window.__cvEmit("corelens://collection", { kind: "device", runId: "col-2", deviceId: "dev-9", host: "192.0.2.11" }));
// The switch turned on for the copy: the form, shown again, offers the comparison.
await page.evaluate(() => { window.__enginesOn = true; });
await page.locator(".cv-panel .cv-tabs button", { hasText: "Backups" }).click();
await settle(page);
await page.evaluate(() => window.__cvEmit("corelens://collection", { kind: "step", runId: "col-2", deviceId: "dev-9", cmd: "show version", context: null, status: "ok", rows: 1, durationMs: 42 }));
await page.locator(".cv-panel .cv-tabs button", { hasText: "Discover devices" }).click();
await advanced();
await settle(page);
check("a run keeps going while the tab is away: the step reported meanwhile is in the live log", /show version/.test(await page.locator('[data-region="collect"]').innerText()) && (await page.evaluate(() => window.__cvStore.getState().collectionRun.busy)) === true, (await page.locator('[data-region="collect"]').innerText()).slice(0, 200));
await page.evaluate(() => window.__cvEmit("corelens://collection", { kind: "finished", runId: "col-2", devices: 1, failed: 0, cancelled: false }));
await settle(page);
check("and its finish is acted on when the tab is back", (await page.evaluate(() => window.__cvStore.getState().collectionRun.busy)) === false && (await page.evaluate(() => window.__calls.filter((c) => c.cmd === "list_collection_runs").length)) >= 2);

// The two session engines compared on the next run: the note says every
// device gets two logins, one after the other, and the input asks for it;
// the tick is not kept anywhere. The tab was shown again, so its form is new.
await region.locator('textarea[data-field="collect-targets"]').fill("192.0.2.10");
await region.locator("select", { has: page.locator('option[value="cred-ssh"]') }).first().selectOption("cred-ssh");
check("with the switch on, a form shown again offers the comparison, off, with no note", (await sessionTick.count()) === 1 && !(await sessionTick.isChecked()) && (await region.locator('[data-hint="session-shadow-logins"]').count()) === 0);
await sessionTick.check();
const loginsNote = region.locator('[data-hint="session-shadow-logins"]');
check("ticked, it says every device gets two logins, one after the other", (await loginsNote.count()) === 1 && /Every device gets two logins/.test(await loginsNote.innerText()) && /once that has closed/.test(await loginsNote.innerText()) && /never a reply/.test(await loginsNote.innerText()), await loginsNote.innerText().catch(() => ""));
await region.getByRole("button", { name: "Start collection" }).click();
await page.waitForTimeout(200);
const compared = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "start_collection").pop());
check("the run asks for the comparison", !!compared && compared.args.input.sessionShadow === true && compared.args.input.planOnly === false, JSON.stringify(compared?.args.input));
check("and the tick is not stored as a setting", !(await page.evaluate(() => window.__calls.some((c) => c.cmd === "set_setting" && /session/i.test(String(c.args.key))))));

// The switch is a setting: with no start-up variable, turned on in
// Settings → Session engines, the Collect form offers the comparison;
// turned off there, it is gone.
const engineSwitch = page.locator('[data-region="session-engines"] input[data-field="session-engine-switch"]');
const openCollect = async () => {
  await page.locator('[data-action="app-settings"]').click();
  await page.locator(".cv-project-open").first().click();
  await page.locator(".cv-panel .cv-tabs button", { hasText: "Discover devices" }).click();
  await advanced();
  await region.locator('textarea[data-field="collect-targets"]').waitFor();
};
const toSettings = async () => {
  await page.evaluate(() => window.__cvStore.getState().closeProject());
  await page.locator('[data-action="app-settings"]').click();
  await openSettingsSection(page, "engines");
  await engineSwitch.waitFor();
};
await page.evaluate(() => { window.__enginesOn = false; });
await toSettings();
await page.waitForFunction(() => document.querySelector('[data-region="session-engines"] input[data-field="session-engine-switch"]')?.checked === false);
check("Settings has the session-engine switch, off, without any start-up variable", !(await engineSwitch.isChecked()) && !(await engineSwitch.isDisabled()));
await engineSwitch.check();
const asaEngine = page.locator('[data-region="session-engine-list"] tr[data-os="cisco_asa"] select');
await page.waitForFunction(() => !document.querySelector('[data-region="session-engine-list"] tr[data-os="cisco_asa"] select')?.disabled);
await asaEngine.selectOption("rust");
await page.locator('[data-region="session-engine-list"] tr[data-os="cisco_asa"][data-engine="rust"]').waitFor();
check("switched on in Settings, the Rust engine can be chosen for one OS", (await page.evaluate(() => window.__calls.filter((c) => c.cmd === "session_engine_set").pop()?.args.os)) === "cisco_asa");
await openCollect();
await sessionTick.waitFor();
check("and the Collect form offers the comparison, off", (await sessionTick.count()) === 1 && !(await sessionTick.isChecked()));
await toSettings();
await engineSwitch.uncheck();
await page.locator('[data-hint="engines-off"]').waitFor();
await openCollect();
await page.waitForFunction(() => window.__calls.filter((c) => c.cmd === "session_engine_switch").length > 0);
check("switched off in Settings, the Collect form offers no comparison", (await sessionTick.count()) === 0 && (await region.locator('[data-hint="session-shadow-logins"]').count()) === 0);

// Collect again: the chosen run's scope sent once more in one press with
// its saved login, and when that run ends, the plain comparison opens with
// the run before it of the same scope.
{
  await page.evaluate(() => window.__cvStore.getState().setCollectionRun({ busy: false }));
  const runsSelect = region.locator('[data-region="collect-runs"] select');
  await runsSelect.selectOption("col-1");
  const againButton = region.locator('[data-action="collect-again"]');
  await againButton.waitFor();
  const before = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "start_collection").length);
  await againButton.click();
  await page.waitForFunction((n) => window.__calls.filter((c) => c.cmd === "start_collection").length > n, before);
  const sent = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "start_collection").pop()?.args);
  check("Collect again sends the run's own scope: devices, limits, subnets and saved logins by id", sent?.input.targets === "192.0.2.10" && sent.input.follow?.maxHops === 2 && sent.input.follow?.subnetLimit === "10.20.0.0/24" && sent.input.bindings?.[0]?.credentialId === "cred-ssh" && sent.input.credentialId === "cred-ssh" && sent.input.planOnly === false && sent.input.projectId === "collect", JSON.stringify(sent?.input));
  check("with a saved login nothing typed travels", sent?.credentials === undefined);
  check("the form shows what was collected", (await region.locator('textarea[data-field="collect-targets"]').inputValue()) === "192.0.2.10");
  // The run ends; it is now the newest of that scope, and an import with no scope sits between.
  await page.evaluate(({ now, scope }) => {
    window.__runs = [
      { id: "col-2", projectId: "collect", seed: "192.0.2.10", startedMs: now + 3600000, finishedMs: now + 3609000, status: "finished", planOnly: false, diagnosticDir: null, source: "live", devices: 1, scope },
      { id: "imp-1", projectId: "collect", seed: "/captures", startedMs: now + 1800000, finishedMs: now + 1801000, status: "finished", planOnly: false, diagnosticDir: "/captures", source: "import", devices: 1, scope: null },
      { id: "col-1", projectId: "collect", seed: "192.0.2.10", startedMs: now, finishedMs: now + 9000, status: "finished", planOnly: false, diagnosticDir: "/tmp/diag", source: "live", devices: 1, scope },
      { id: "col-0", projectId: "collect", seed: "192.0.2.10", startedMs: now - 86400000, finishedMs: now - 86391000, status: "finished", planOnly: false, diagnosticDir: null, source: "live", devices: 1, scope },
    ];
  }, { now: NOW, scope });
  await page.evaluate(() => window.__cvEmit("corelens://collection", { kind: "finished", runId: "col-2", devices: 1, failed: 0, cancelled: false }));
  await page.waitForFunction(() => window.__calls.some((c) => c.cmd === "run_diff"));
  const diffAsked = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "run_diff").pop()?.args);
  check("when it ends, the plain comparison opens with the run before it of the same scope", diffAsked?.before === "col-1" && diffAsked?.after === "col-2", JSON.stringify(diffAsked));
  check("never the known-good comparison", !(await page.evaluate(() => window.__calls.some((c) => c.cmd === "what_changed"))));
  await page.locator('[data-region="run-timeline-diff"]').waitFor();
  check("the comparison is shown and says which two runs", ((await page.locator('[data-region="run-timeline-diff"]').textContent()) ?? "").includes("col-1") && ((await region.locator('[data-hint="collect-again"]').textContent()) ?? "").includes("Run col-2 compared with col-1"));
  check("the finished run is the one in focus", (await runsSelect.inputValue()) === "col-2");

  // An import kept no scope: nothing to collect again.
  await runsSelect.selectOption("imp-1");
  check("a run that kept no scope cannot be collected again, and says why", (await againButton.isDisabled()) && ((await againButton.getAttribute("title")) ?? "").includes("did not keep what it was pointed at"));

  // A run that used a typed login: the form is filled, the login is typed, Start sends the whole scope.
  await page.evaluate(({ now, scope }) => {
    const typed = { ...scope, targets: "192.0.2.20", scanSubnets: ["10.20.1.0/24"] };
    delete typed.credentialId;
    window.__runs = [{ id: "col-t", projectId: "collect", seed: "192.0.2.20", startedMs: now + 7200000, finishedMs: now + 7209000, status: "finished", planOnly: false, diagnosticDir: null, source: "live", devices: 1, scope: typed }, ...window.__runs];
  }, { now: NOW, scope });
  await page.evaluate(() => window.__cvEmit("corelens://collection", { kind: "finished", runId: "col-t", devices: 1, failed: 0, cancelled: false }));
  await page.waitForFunction(() => document.querySelector('[data-region="collect-runs"] select')?.value === "col-t");
  const startsBefore = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "start_collection").length);
  await againButton.click();
  await settle(page);
  check("with a typed login nothing is sent until it is typed again", (await page.evaluate(() => window.__calls.filter((c) => c.cmd === "start_collection").length)) === startsBefore && ((await region.locator('[data-hint="collect-again"]').textContent()) ?? "").includes("type it again"));
  check("the form holds the run's devices, and says the next start repeats its scope", (await region.locator('textarea[data-field="collect-targets"]').inputValue()) === "192.0.2.20" && (await region.locator('[data-hint="collect-again-pending"]').count()) === 1);
  await region.locator(".cv-field", { has: page.locator('span:text-is("Username")') }).locator("input").fill("reader");
  await region.locator(".cv-field", { has: page.locator('span:text-is("Password")') }).locator("input").fill("not-a-real-password");
  await region.getByRole("button", { name: "Start collection" }).click();
  await page.waitForFunction((n) => window.__calls.filter((c) => c.cmd === "start_collection").length > n, startsBefore);
  const typedRun = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "start_collection").pop()?.args);
  check("Start sends the earlier scope with the login typed now", typedRun?.input.targets === "192.0.2.20" && typedRun.input.scanSubnets?.[0] === "10.20.1.0/24" && typedRun.input.follow?.maxHops === 2 && typedRun.input.credentialId === undefined && typedRun.credentials?.username === "reader", JSON.stringify(typedRun));
  check("and the form no longer carries it", (await region.locator('[data-hint="collect-again-pending"]').count()) === 0);

  // That run is stopped: what it did not reach would read as gone, so nothing is compared.
  const diffsBefore = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "run_diff").length);
  await page.evaluate(({ now, scope }) => {
    window.__runs = [{ id: "col-2", projectId: "collect", seed: "192.0.2.20", startedMs: now + 9000000, finishedMs: now + 9001000, status: "cancelled", planOnly: false, diagnosticDir: null, source: "live", devices: 1, scope: { ...scope, targets: "192.0.2.20", scanSubnets: ["10.20.1.0/24"] } }, ...window.__runs.filter((r) => r.id !== "col-2")];
  }, { now: NOW, scope });
  await page.evaluate(() => window.__cvEmit("corelens://collection", { kind: "finished", runId: "col-2", devices: 1, failed: 0, cancelled: true }));
  await page.waitForFunction(() => (document.querySelector('[data-hint="collect-again"]')?.textContent ?? "").includes("was stopped"));
  await settle(page);
  check("a stopped run collected again is not compared, and says why", (await page.evaluate(() => window.__calls.filter((c) => c.cmd === "run_diff").length)) === diffsBefore);

  // A run that was let into a public range, with a saved login: one press
  // sends nothing; the form names the range, which is kept or left out.
  await page.evaluate(() => window.__cvStore.getState().setCollectionRun({ busy: false }));
  await page.evaluate(({ now, scope }) => {
    const open = { ...scope, targets: "192.0.2.30", follow: { ...scope.follow, subnetLimit: "10.20.0.0/24, 198.51.100.0/24" }, scanSubnets: ["198.51.100.0/24", "10.20.0.0/24"] };
    window.__runs = [{ id: "col-p", projectId: "collect", seed: "192.0.2.30", startedMs: now + 10800000, finishedMs: now + 10809000, status: "finished", planOnly: false, diagnosticDir: null, source: "live", devices: 1, scope: open }, ...window.__runs];
  }, { now: NOW, scope });
  await page.evaluate(() => window.__cvEmit("corelens://collection", { kind: "finished", runId: "col-p", devices: 1, failed: 0, cancelled: false }));
  await page.waitForFunction(() => document.querySelector('[data-region="collect-runs"] select')?.value === "col-p");
  const startsHeld = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "start_collection").length);
  await againButton.click();
  await settle(page);
  const publicNote = region.locator('[data-hint="collect-again-public"]');
  check("a run let into a public range is not collected again in one press",
    (await page.evaluate(() => window.__calls.filter((c) => c.cmd === "start_collection").length)) === startsHeld && ((await region.locator('[data-hint="collect-again"]').textContent()) ?? "").includes("public range"));
  check("the form names the range and says a neighbour there is logged in to only because it is listed, a scan's answer not",
    (await publicNote.count()) === 1 && /198\.51\.100\.0\/24, a public range/.test((await publicNote.textContent()) ?? "") && /a neighbour there is logged in to only because it is listed, and an address that only answered a scan of it is not/.test((await publicNote.textContent()) ?? ""), (await publicNote.textContent().catch(() => "")) ?? "");
  await region.getByRole("button", { name: "Start collection" }).click();
  await page.waitForFunction((n) => window.__calls.filter((c) => c.cmd === "start_collection").length > n, startsHeld);
  const kept = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "start_collection").pop()?.args);
  check("Start collection then sends the scope as it was, the public range included",
    kept?.input.targets === "192.0.2.30" && kept.input.follow?.subnetLimit === "10.20.0.0/24, 198.51.100.0/24" && JSON.stringify(kept.input.scanSubnets) === JSON.stringify(["198.51.100.0/24", "10.20.0.0/24"]) && kept.input.credentialId === "cred-ssh", JSON.stringify(kept?.input));
  await page.evaluate(() => window.__cvStore.getState().setCollectionRun({ busy: false, again: null }));
  await settle(page);
  await runsSelect.selectOption("col-p");
  await settle(page);
  const startsLeft = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "start_collection").length);
  await againButton.click();
  await settle(page);
  await region.locator('[data-action="again-leave-public"]').click();
  await settle(page);
  check("left out, the note goes and the form says what was left out",
    (await publicNote.count()) === 0 && ((await region.locator('[data-hint="collect-again"]').textContent()) ?? "").includes("Left out 198.51.100.0/24") && (await page.evaluate(() => window.__calls.filter((c) => c.cmd === "start_collection").length)) === startsLeft);
  await region.getByRole("button", { name: "Start collection" }).click();
  await page.waitForFunction((n) => window.__calls.filter((c) => c.cmd === "start_collection").length > n, startsLeft);
  const left = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "start_collection").pop()?.args);
  check("and Start collection sends the run's other subnets only",
    left?.input.follow?.subnetLimit === "10.20.0.0/24" && JSON.stringify(left.input.scanSubnets) === JSON.stringify(["10.20.0.0/24"]) && left.input.follow?.maxHops === 2, JSON.stringify(left?.input));
  await page.evaluate(() => window.__cvStore.getState().setCollectionRun({ busy: false, again: null }));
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
    { kind: "deviceDone", runId: run, deviceId: "dev-b", host: "192.0.2.11", os: "cisco_ios", failure: null, commands: 3 },
    { kind: "deviceDone", runId: run, deviceId: "dev-c", host: "192.0.2.99", os: null, failure: "auth", commands: 0 },
  ]);
  await rowCount(3);
  const order = await rowStates();
  check("one row a device, the one being worked on first", JSON.stringify(order) === JSON.stringify(["192.0.2.10 collecting", "192.0.2.11 collected", "192.0.2.99 failed"]), JSON.stringify(order));
  const busy = await rowOf("192.0.2.10").evaluate((row) => {
    const bar = row.querySelector(".cv-crawl-bar");
    return {
      chip: row.querySelector(".cv-crawl-state")?.className,
      bar: bar ? { done: bar.dataset.done, failed: bar.dataset.failed, remaining: bar.dataset.remaining, doneWidth: bar.querySelector(".is-done")?.style.width, failedWidth: bar.querySelector(".is-failed")?.style.width, now: bar.getAttribute("aria-valuenow"), max: bar.getAttribute("aria-valuemax") } : null,
    };
  });
  const busyCells = await cellsOf("192.0.2.10");
  check("its row says its system, its state and the command it answered last",
    busyCells.address === "192.0.2.10" && busyCells.system === "cisco_ios" && busyCells.state === "Collecting" && /is-collecting/.test(busy.chip ?? "") && busyCells.doing === "Last answered: show inventory", JSON.stringify(busyCells));
  check("its bar is the commands answered, failed and still to come, against the plan",
    busy.bar?.done === "1" && busy.bar.failed === "1" && busy.bar.remaining === "2" && busy.bar.doneWidth === "25%" && busy.bar.failedWidth === "25%" && busy.bar.now === "2" && busy.bar.max === "4" && busyCells.bar === "2 of 4", JSON.stringify({ ...busy, cells: busyCells }));
  const failedCells = await cellsOf("192.0.2.99");
  check("a device that failed says why", /is-failed/.test((await rowOf("192.0.2.99").locator(".cv-crawl-state").getAttribute("class")) ?? "") && failedCells.state === "Failed" && failedCells.doing === "The login was refused", JSON.stringify(failedCells));
  check("a device read is marked collected, in the older table's colours", /is-collected/.test((await rowOf("192.0.2.11").locator(".cv-crawl-state").getAttribute("class")) ?? ""));
  const countsLine = await list.locator('[data-field="discover-device-counts"]').innerText();
  check("the heading counts the devices by state", countsLine === "1 collecting · 1 collected · 1 failed", countsLine);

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
  check("the list goes on while the tab is away, and the device now being dialled is first", JSON.stringify(afterAway) === JSON.stringify(["192.0.2.12 dialling", "192.0.2.10 collected", "192.0.2.11 collected", "192.0.2.99 failed"]), JSON.stringify(afterAway));

  // Several hundred devices: every one listed, the list inside its own scroller, the rows filtered as typed.
  await emit(Array.from({ length: 400 }, (_, n) => device(`dev-many-${n}`, `198.51.${100 + Math.floor(n / 200)}.${(n % 200) + 1}`)));
  await rowCount(404);
  const many = await list.evaluate((el) => ({ height: el.clientHeight, scrolls: el.scrollHeight > el.clientHeight, first: el.querySelector("[data-address]")?.dataset.state, last: [...el.querySelectorAll("[data-address]")].slice(-3).map((r) => r.dataset.state) }));
  check("four hundred devices are all listed, inside the list's own scroller", many.height < 420 && many.scrolls, JSON.stringify(many));
  check("with the finished ones after every device still being worked on", many.first === "dialling" && JSON.stringify(many.last) === JSON.stringify(["collected", "collected", "failed"]), JSON.stringify(many));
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
  check("the finished run is handed to the review, and its list stays until the next run", /Collected 3 devices, 1 failed/.test(await page.locator(".cv-discover-status").innerText()) && (await list.count()) === 1, await page.locator(".cv-discover-status").innerText());

  // A run started from the Collect view is listed the same way, in a list of its own.
  await advanced();
  await region.locator('textarea[data-field="collect-targets"]').fill("192.0.2.10");
  await region.locator("select", { has: page.locator('option[value="cred-ssh"]') }).first().selectOption("cred-ssh");
  await page.evaluate(() => { window.__nextRun = "col-live-2"; });
  const collectStarts = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "start_collection").length);
  await region.getByRole("button", { name: "Start collection" }).click();
  await page.waitForFunction((n) => window.__calls.filter((c) => c.cmd === "start_collection").length > n, collectStarts);
  await emit([{ kind: "started", runId: "col-live-2", targets: 1 }, { kind: "device", runId: "col-live-2", deviceId: "dev-a", host: "192.0.2.10", phase: "connecting" }]);
  await page.waitForFunction(() => document.querySelector('[data-region="discover-devices"]')?.dataset.run === "col-live-2");
  await rowCount(1);
  check("a run started from the Collect view has a list of its own, with none of the run before", (await page.locator(ROWS).first().getAttribute("data-state")) === "dialling");
  await emit([{ kind: "finished", runId: "col-live-2", devices: 0, failed: 0, cancelled: true }]);
  await page.waitForFunction(() => window.__cvStore.getState().collectionRun.busy === false);
  await page.evaluate(() => { window.__nextRun = undefined; window.__cvStore.getState().setCollectionRun({ busy: false, again: null }); });
}

await browser.close();
console.log(failures ? `\n${failures} failed` : "\nall passed");
process.exit(failures ? 1 : 0);
