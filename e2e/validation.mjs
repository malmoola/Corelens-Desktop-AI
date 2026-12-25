// Validation and live operations, driven through the real app with the Tauri
// bridge stubbed (Phase 3): UDP, DNS-server and SNMP uptime probes,
// probe templates, history sparklines, path checks and comparing two
// sessions or two crawls, saved as Markdown or CSV.
// Invented names, documentation addresses.
//
//     npm run dev            # in another terminal
//     node e2e/validation.mjs
import { chromium, settle } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const dev = (id, label, x, address) => ({
  id, type: "device", position: { x, y: 0 }, width: 76, height: 76,
  data: { label, deviceType: "access-switch", tags: [], locked: false, maintenance: false, showDetails: true,
    addresses: address ? [{ id: `${id}-a`, label: "Management", address, isPrimary: true }] : [] },
});
const project = {
  meta: { id: "validation", name: "Validation", createdAt: NOW, updatedAt: NOW },
  documentVersion: 1,
  document: {
    activePageId: "p1", probes: [],
    pages: [{ id: "p1", name: "P", canvas: { gridEnabled: true, snapEnabled: true, minimap: false, nodeStyle: "glyph" }, edges: [
        { id: "ab", source: "a", target: "b", type: "live", data: { sourcePortLabel: "", targetPortLabel: "", label: "", enabled: true, maintenance: false, healthRule: { type: "manual", manualStatus: "healthy" } } },
        { id: "bc", source: "b", target: "c", type: "live", data: { sourcePortLabel: "", targetPortLabel: "", label: "", enabled: true, maintenance: false, healthRule: { type: "manual", manualStatus: "down" } } },
      ],
      nodes: [dev("a", "SW-A", 0, "192.0.2.10"), dev("b", "SW-B", 200, "192.0.2.11"), dev("c", "SW-C", 400, "192.0.2.12"), dev("d", "NO-ADDR", 600, null)] }],
  },
};

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1600, height: 1000 } });
// Every Export section open, as this harness drives exports in them.
await page.addInitScript(() => { window.__cvExportGroupsOpen = true; });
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
  window.__cvEmit = (event, payload) => {
    const id = listeners[event];
    if (id && callbacks[id]) callbacks[id]({ event, id, payload });
  };
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__TAURI_INTERNALS__ = {
    transformCallback(cb) { const id = next++; callbacks[id] = cb; return id; },
    invoke(cmd, args) {
      if (cmd === "plugin:event|listen") { listeners[args.event] = args.handler; return Promise.resolve(next++); }
      window.__calls.push({ cmd, args });
      const meta = { id: p.meta.id, name: p.meta.name, customer: "", site: "", ticket: "", engineer: "",
        description: "", created_at: p.meta.createdAt, updated_at: p.meta.updatedAt, archived: false };
      if (cmd === "list_projects") return Promise.resolve([meta]);
      if (cmd === "load_project") return Promise.resolve({ meta, document_version: p.documentVersion, document: p.document });
      // The project's Discover form has SSH on 2222, which its runs used.
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1", scanPort: "2222" });
      if (cmd === "vault_status") return Promise.resolve({ exists: true, unlocked: true, credentials: 1, minimumPassphrase: 12 });
      if (cmd === "list_credentials") return Promise.resolve([
        { id: "snmp-ro", label: "Read-only SNMP", kind: "snmp", username: "", detail: "", hasSecondSecret: false },
        { id: "ssh-ro", label: "Read-only SSH", kind: "ssh", username: "reader", detail: "", hasSecondSecret: false },
      ]);
      if (cmd === "probe_history") return Promise.resolve(Array.from({ length: 40 }, (_, i) => ({
        timestampMs: 1000 + i * 5000, status: i === 20 ? "down" : "healthy", outcome: i === 20 ? "timeout" : "success", rttMs: i === 20 ? null : 3 + (i % 5),
      })));
      if (cmd === "test_probe_now") return Promise.resolve(args.config.kind === "snmp" ? {
        probe_id: args.config.id, timestamp_ms: 1, outcome: "restarted", rtt_ms: 3, resolved: [],
        summary: "Restarted: up 2m (was 58d 2h)", error_message: null,
      } : { probe_id: args.config.id, timestamp_ms: 1, outcome: "success", rtt_ms: 2, resolved: [], summary: "Connected to port 443, 2 ms", error_message: null });
      if (cmd === "list_sessions") return Promise.resolve([
        { id: "s2", startedAt: 1756100000000, stoppedAt: 1756103600000, samples: 720, transitions: 3 },
        { id: "s1", startedAt: 1756000000000, stoppedAt: 1756003600000, samples: 700, transitions: 0 },
      ]);
      if (cmd === "session_summary") {
        const probe = window.__cvStore.getState().doc.probes.find((x) => x.objectId === "b");
        return Promise.resolve(args.sessionId === "s1"
          ? [{ probeId: probe.id, samples: 700, healthy: 700, warning: 0, down: 0, avgRttMs: 3, p95RttMs: 5 }]
          : [{ probeId: probe.id, samples: 720, healthy: 648, warning: 0, down: 72, avgRttMs: 30, p95RttMs: 80 }]);
      }
      if (cmd === "list_crawl_runs") return Promise.resolve([
        { id: "c2", takenAt: 1756100000000, seed: "192.0.2.10", devices: 1 },
        { id: "c1", takenAt: 1756000000000, seed: "192.0.2.10", devices: 1 },
      ]);
      if (cmd === "crawl_run_result") {
        const d = (version) => ({ hostname: "SW-A", address: "192.0.2.10", addresses: [], probeTarget: "", class: "switch", platform: null, serial: null, version, neighbors: [], hops: 0, reachedBy: "ssh", attached: [] });
        return Promise.resolve({ devices: [d(args.id === "c1" ? "15.2(6)E" : "15.2(7)E")], notVisited: [], failures: [], cancelled: false });
      }
      if (cmd === "plugin:dialog|save") return Promise.resolve("/tmp/corelens-compare.out");
      if (cmd === "pick_export_target") return Promise.resolve({ token: `t-${next++}`, path: args.folder ? `${args.folder}/${args.filename}` : `/tmp/${args.filename}` });
      if (cmd === "pick_export_folder") return Promise.resolve({ token: `f-${next++}`, path: args.folder ?? "/tmp/picked" });
      if (cmd === "save_export") {
        const bytes = Uint8Array.from(atob(args.contentsB64), (c) => c.charCodeAt(0));
        (window.__exports ??= []).push(new TextDecoder().decode(bytes));
        return Promise.resolve(null);
      }
      if (cmd === "ping_from_device") return Promise.resolve({ sent: 3, received: 2, minMs: 1, avgMs: 2, maxMs: 4, output: "" });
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
const select = (id) => st((id) => window.__cvStore.getState().select(id, null), id);
const probes = () => st(() => window.__cvStore.getState().doc.probes);

await select("a");
await settle(page);
const inspector = page.locator(".cv-inspector");
await inspectorTab("Checks");
await inspector.locator("button", { hasText: /^Add probe$/ }).click();
await settle(page);
const editor = inspector.locator(".cv-probe").first();
const typeSelect = editor.locator(".cv-field", { hasText: /^Type/ }).locator("select");

// ------------------------------------------------------------ UDP
await typeSelect.selectOption("udp");
await settle(page);
check("a probe can check a UDP service", (await editor.locator(".cv-field", { hasText: /^Send/ }).count()) === 1);
check("defaulting to port 53", (await editor.locator(".cv-field", { hasText: /^Port/ }).locator("input").inputValue()) === "53");
await editor.locator(".cv-field", { hasText: /^Send/ }).locator("select").selectOption("ntp");
await editor.locator(".cv-field", { hasText: /^Port/ }).locator("input").fill("123");
let saved = (await probes())[0];
check("with what to send kept on the probe", saved.kind === "udp" && saved.udpPayload === "ntp" && saved.tcpPort === 123, JSON.stringify(saved));
await editor.locator(".cv-field", { hasText: /^Send/ }).locator("select").selectOption("hex");
await editor.locator(".cv-field", { hasText: /^Hex bytes/ }).locator("input").fill("deadbeef");
check("or bytes in hex", (await probes())[0].udpPayload === "deadbeef");

// ----------------------------------------------------- DNS server
await typeSelect.selectOption("dns");
await editor.locator(".cv-field", { hasText: /^Ask this server/ }).locator("input").fill("192.0.2.53");
await editor.locator(".cv-field", { hasText: /^Record/ }).locator("select").selectOption("MX");
saved = (await probes())[0];
check("a DNS probe can ask one server for one record type", saved.dnsServer === "192.0.2.53" && saved.dnsRecord === "MX", JSON.stringify(saved));

// ------------------------------------------------------- SNMP uptime
await typeSelect.selectOption("snmp");
await settle(page);
const cred = editor.getByLabel("Saved SNMP credential for this check");
check("an SNMP uptime probe offers the vault's SNMP credentials", (await cred.locator("option").allTextContents()).join("|") === "None|Read-only SNMP");
await cred.selectOption("snmp-ro");
await editor.locator("button", { hasText: /^Test now$/ }).click();
await settle(page);
const sent = await st(() => window.__calls.filter((c) => c.cmd === "test_probe_now").at(-1)?.args.config);
check("and sends only the credential's id to be tested", sent?.kind === "snmp" && sent?.snmp_credential_id === "snmp-ro" && !JSON.stringify(sent).includes("community"),
  JSON.stringify(sent));
check("a restart reads as reachable, with what happened", /OK — Restarted: up 2m \(was 58d 2h\)/.test(await editor.textContent()));

// ---------------------------------------------------------- templates
await editor.locator("button", { hasText: /^Save as template$/ }).click();
await editor.getByLabel("Template name").fill("Core SNMP uptime");
await editor.locator(".cv-probe-template-save button", { hasText: "Save" }).click();
await settle(page);
const templates = await st(() => window.__cvStore.getState().doc.probeTemplates);
check("a probe saves as a template without its target", templates?.length === 1 && templates[0].name === "Core SNMP uptime" &&
  templates[0].snmpCredentialId === "snmp-ro" && !JSON.stringify(templates).includes("192.0.2.10"), JSON.stringify(templates));

await select("b");
await settle(page);
await inspector.getByLabel("Add a probe from a template").selectOption({ label: "Core SNMP uptime" });
await settle(page);
const forB = (await probes()).filter((p) => p.objectId === "b");
check("another device gets it from the template, aimed at its own address", forB.length === 1 && forB[0].target === "192.0.2.11" && forB[0].kind === "snmp",
  JSON.stringify(forB));

await st(() => {
  const s = window.__cvStore.getState();
  s.onNodesChange(["b", "c", "d"].map((id) => ({ type: "select", id, selected: true })));
});
await settle(page);
const past = await st(() => window.__cvStore.getState().past.length);
await inspector.getByLabel("Add a check from a template to the selection").selectOption({ label: "Core SNMP uptime" });
await settle(page);
const all = await probes();
check("a selection gets it at once, each device aimed at its own address",
  all.filter((p) => p.name === "Core SNMP uptime" && p.objectId === "c" && p.target === "192.0.2.12").length === 1 &&
  all.filter((p) => p.objectId === "b").length === 2, JSON.stringify(all.map((p) => [p.objectId, p.target])));
check("skipping a device with no address, and saying so",
  !all.some((p) => p.objectId === "d") && /NO-ADDR has no address/.test(await st(() => window.__cvStore.getState().statusMessage ?? "")));
check("as one undo step", await st((n) => window.__cvStore.getState().past.length === n + 1, past));

// ---------------------------------------------------------- history
await st(() => {
  const s = window.__cvStore.getState();
  s.onNodesChange(s.doc.pages[0].nodes.map((n) => ({ type: "select", id: n.id, selected: n.id === "b" })));
  s.select("b", null);
});
await settle(page);
const bProbe = (await probes()).find((p) => p.objectId === "b");
await page.evaluate((id) => {
  // Samples are the run's, so a run is going when they arrive —
  // before that fix they were applied with nothing running at all.
  window.__cvStore.setState({ session: { id: "s1", state: "running", startedAt: 1 } });
  const emit = (e) => window.__cvEmit("corelens://engine", e);
  [4, 6, 5, null, 7].forEach((rtt, i) => emit({
    kind: "sample", session_id: "s1", status: rtt === null ? "down" : "healthy",
    result: { probe_id: id, timestamp_ms: 2000 + i, outcome: rtt === null ? "timeout" : "success", rtt_ms: rtt, resolved: [], summary: "", error_message: null },
  }));
  window.__cvStore.setState({ session: { id: null, state: "stopped", startedAt: null } });
}, bProbe.id);
await settle(page);
const history = inspector.locator(".cv-probe-history").first();
check("a probe shows its live results as a sparkline", (await history.locator("svg.cv-sparkline path.cv-sparkline-line").count()) === 1 &&
  (await history.locator("rect.cv-sparkline-bar").count()) === 5);
check("with availability and the response time range", /5 results · 80% up · 4–7 ms/.test(await history.textContent()), await history.textContent());
await history.getByLabel("History window").selectOption({ label: "24 hours" });
await settle(page);
const asked = await st(() => window.__calls.filter((c) => c.cmd === "probe_history").at(-1)?.args);
check("and a stored window, asked for by probe and time", asked?.probeId === bProbe.id && asked.sinceMs > Date.now() - 86_400_000 - 60_000, JSON.stringify(asked));
check("drawn the same way", /40 results · 97\.5% up · 3–7 ms/.test(await history.textContent()) &&
  (await history.locator("rect.cv-sparkline-bar.is-down").count()) === 1, await history.textContent());

// ------------------------------------------------------------ path check
await page.locator(".cv-panel button", { hasText: /^Path check$/ }).click();
await settle(page);
const pathPanel = page.locator(".cv-path-check");
await pathPanel.locator("label", { hasText: /^To/ }).locator("select").selectOption({ label: "SW-C (192.0.2.12)" });
await pathPanel.locator("label", { hasText: /^Protocol/ }).locator("select").selectOption("tcp");
await pathPanel.locator("button", { hasText: /^Check$/ }).click();
await settle(page);
const fromMachine = await st(() => window.__calls.filter((c) => c.cmd === "test_probe_now").at(-1)?.args.config);
check("from this machine, a path check tests the protocol and port", fromMachine?.kind === "tcp" && fromMachine?.tcp_port === 443 && fromMachine?.target === "192.0.2.12",
  JSON.stringify(fromMachine));
check("and says whether it got through", /Reachable\. From this machine to SW-C \(192\.0\.2\.12 TCP 443\): Connected/.test(await pathPanel.locator(".cv-path-result").textContent()));

await pathPanel.locator("label", { hasText: /^From/ }).locator("select").selectOption({ label: "SW-A (192.0.2.10)" });
await settle(page);
const hops = await pathPanel.locator(".cv-path-hop").allTextContents();
check("from a device, the drawn path between them is shown hop by hop", hops.join(" → ") === "SW-A → SW-B → SW-C", hops.join(" → "));
check("with the first hop that is down named", /Down on the drawing at the link after SW-B/.test(await pathPanel.textContent()), await pathPanel.textContent());
// A check that was never made is not a verdict on the destination. With no
// login chosen it read "Not reachable. Choose a saved SSH credential…", the
// words for a ping that ran and got no reply.
await pathPanel.locator("button", { hasText: /^Check$/ }).click();
await settle(page);
{
  const said = (await pathPanel.locator(".cv-path-result").textContent().catch(() => "")) ?? "";
  check("a check that could not be made says so, and why, not \"Not reachable\"",
    /^Not checked\./.test(said) && /Choose a saved SSH credential/.test(said) && !/Not reachable/.test(said), said);
  check("and is not drawn as a failed result", (await pathPanel.locator(".cv-path-result.is-bad").count()) === 0);
}
await pathPanel.getByLabel("Saved SSH credential for the source device").selectOption("ssh-ro");
await pathPanel.locator("button", { hasText: /^Check$/ }).click();
await settle(page);
const fromDevice = await st(() => window.__calls.filter((c) => c.cmd === "ping_from_device").at(-1)?.args);
check("and the device's own ping is asked for, by address and credential id, on the SSH port its run reached it on", JSON.stringify(fromDevice) ===
  JSON.stringify({ device: "192.0.2.10", credentialId: "ssh-ro", target: "192.0.2.12", count: 3, port: 2222 }), JSON.stringify(fromDevice));
check("with its result", /Reachable\. SW-A pinged SW-C \(192\.0\.2\.12\): 2 of 3 replies, 2 ms average\./.test(await pathPanel.locator(".cv-path-result").textContent()));
// The check and the drawn path save as CSV, through the save dialog.
await pathPanel.locator('[data-action="path-check-csv"]').click();
await settle(page);
{
  const target = await st(() => window.__calls.filter((c) => c.cmd === "pick_export_target").at(-1)?.args);
  const csv = (await st(() => window.__exports ?? [])).at(-1) ?? "";
  const lines = csv.split("\r\n");
  check("a path check saves as CSV, named for the destination", /-path-check-sw-c\.csv$/.test(target?.filename ?? ""), JSON.stringify(target));
  check("with the check and its verdict",
    lines[0] === "From,To,Protocol,Port,Result,Detail" && /^SW-A \(192\.0\.2\.10\),SW-C \(192\.0\.2\.12\),icmp,,reachable,/.test(lines[1] ?? ""), csv);
  check("and the drawn path, a row a device", lines[3] === "Step,Device,Device status,Link to next" && /^1,SW-A,/.test(lines[4] ?? "") && /^3,SW-C,/.test(lines[6] ?? ""), csv);
  check("and says where it went", /Saved to .*path-check-sw-c\.csv/.test(await pathPanel.textContent()), await pathPanel.textContent());
}

// ------------------------------------------------------- compare
// Comparing two runs is watching what changed: the dock's Monitor group.
await page.locator(".cv-panel .cv-tabs button", { hasText: /^Compare runs$/ }).first().click();
await settle(page);
const cmp = page.locator(".cv-compare");
await cmp.locator("label", { hasText: /^First/ }).locator("select").selectOption({ index: 2 });
await cmp.locator("label", { hasText: /^Second/ }).locator("select").selectOption({ index: 1 });
await cmp.locator("button", { hasText: /^Compare$/ }).click();
await settle(page);
let cmpRows = await cmp.locator("tbody tr").evaluateAll((trs) => trs.map((tr) => [...tr.querySelectorAll("td")].map((td) => td.textContent).join("|")));
check("two sessions compared show what got worse, worst first", JSON.stringify(cmpRows) === JSON.stringify([
  "SW-B — Core SNMP uptime|▼ Less available|100%|90%",
  "SW-B — Core SNMP uptime|▼ Slower at the 95th percentile|5 ms|80 ms",
  "SW-B — Core SNMP uptime|▼ Slower on average|3 ms|30 ms",
]), JSON.stringify(cmpRows));
await cmp.locator("button", { hasText: /^Save as Markdown$/ }).click();
await settle(page);
const md = await page.evaluate(() => (window.__exports ?? []).at(-1) ?? "");
check("and save as Markdown", md.startsWith("# Validation sessions compared") && md.includes("| SW-B — Core SNMP uptime | Less available | 100% | 90% |"), md.slice(0, 200));
await cmp.locator("button", { hasText: /^Crawls$/ }).click();
await settle(page);
await cmp.locator("label", { hasText: /^First/ }).locator("select").selectOption({ index: 2 });
await cmp.locator("label", { hasText: /^Second/ }).locator("select").selectOption({ index: 1 });
await cmp.locator("button", { hasText: /^Compare$/ }).click();
await settle(page);
cmpRows = await cmp.locator("tbody tr").evaluateAll((trs) => trs.map((tr) => [...tr.querySelectorAll("td")].map((td) => td.textContent).join("|")));
check("two crawls compared show firmware that changed", JSON.stringify(cmpRows) === JSON.stringify(["SW-A|Firmware changed|15.2(6)E|15.2(7)E"]), JSON.stringify(cmpRows));
await cmp.locator("button", { hasText: /^Save as CSV$/ }).click();
await settle(page);
const csvOut = await page.evaluate(() => (window.__exports ?? []).at(-1) ?? "");
check("and save as CSV", csvOut === "What,Change,First,Second\r\nSW-A,Firmware changed,15.2(6)E,15.2(7)E", JSON.stringify(csvOut));

// A save is not a new project. The autosave follows every edit by a few
// seconds, and what is chosen and compared here used to be cleared, and the
// runs read from the backend again, each time it did.
{
  const asked = (cmd) => st((cmd) => window.__calls.filter((c) => c.cmd === cmd).length, cmd);
  const chosen = () => cmp.locator("select").evaluateAll((els) => els.map((e) => e.value));
  const listedBefore = await asked("list_crawl_runs");
  await st(() => window.__cvStore.getState().saveProject());
  await settle(page);
  await st(() => { window.__cvStore.getState().addPage("Drawn later"); return window.__cvStore.getState().saveProject({ auto: true }); });
  await settle(page);
  check("the project was saved meanwhile", (await asked("save_project")) >= 2);
  check("a save leaves the two runs chosen", JSON.stringify(await chosen()) === JSON.stringify(["c1", "c2"]), JSON.stringify(await chosen()));
  check("and the comparison on screen", (await cmp.locator("tbody tr").count()) === 1);
  check("and does not list the runs again", (await asked("list_crawl_runs")) === listedBefore, `${listedBefore} -> ${await asked("list_crawl_runs")}`);
  // A crawl that ends while the tab is in front is one more run to choose.
  await st(() => window.__cvEmit("corelens://job", { id: 91, kind: "crawl", state: "complete", phase: "Done", done: 1, total: 1, startedMs: 1 }));
  await settle(page);
  check("a crawl that ends is listed", (await asked("list_crawl_runs")) === listedBefore + 1, `${listedBefore} -> ${await asked("list_crawl_runs")}`);
  check("with what was chosen and compared still there", JSON.stringify(await chosen()) === JSON.stringify(["c1", "c2"]) && (await cmp.locator("tbody tr").count()) === 1, JSON.stringify(await chosen()));
  await cmp.locator("button", { hasText: /^Validation sessions$/ }).click();
  await settle(page);
  check("another kind of run starts with nothing chosen", JSON.stringify(await chosen()) === JSON.stringify(["", ""]), JSON.stringify(await chosen()));
}

// ------------------------------------------------ macOS local network
// macOS refuses every send to a private address until the program is
// allowed onto the local network, while the internet still answers. Each
// case is its own window, the platform the backend reports set per case.
const NO_ROUTE_PING = "Destination unreachable (No route to host (os error 65))";
const NO_ROUTE_TCP = "No route to host (os error 65)";
const localRun = async (os, results) => {
  const lanProbe = (id, target, kind = "icmp") => ({ id, projectId: "lan", objectKind: "node", objectId: id, name: `${id} check`, kind, target,
    tcpPort: kind === "tcp" ? 22 : null, intervalSeconds: 10, timeoutMs: 1000, failureThreshold: 1, recoveryThreshold: 1,
    enabled: true, maintenance: false, isPrimary: true });
  const lan = {
    meta: { id: "lan", name: "Local network", createdAt: NOW, updatedAt: NOW },
    documentVersion: 1,
    document: {
      activePageId: "p1",
      probes: [lanProbe("x", "192.168.1.10"), lanProbe("y", "10.0.0.1", "tcp"), lanProbe("z", "198.51.100.7")],
      pages: [{ id: "p1", name: "P", canvas: { gridEnabled: true, snapEnabled: true, minimap: false, nodeStyle: "glyph" }, edges: [],
        nodes: [dev("x", "LAN-1", 0, "192.168.1.10"), dev("y", "LAN-2", 200, "10.0.0.1"), dev("z", "WAN", 400, "198.51.100.7")] }],
    },
  };
  const win = await browser.newPage({ viewport: { width: 1600, height: 1000 } });
  await win.addInitScript(({ p, os }) => {
    const listeners = {}, callbacks = {};
    let next = 1;
    window.__cvEmit = (event, payload) => {
      const id = listeners[event];
      if (id && callbacks[id]) callbacks[id]({ event, id, payload });
    };
    window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
    window.__TAURI_INTERNALS__ = {
      transformCallback(cb) { const id = next++; callbacks[id] = cb; return id; },
      invoke(cmd, args) {
        if (cmd === "plugin:event|listen") { listeners[args.event] = args.handler; return Promise.resolve(next++); }
        const meta = { id: p.meta.id, name: p.meta.name, customer: "", site: "", ticket: "", engineer: "",
          description: "", created_at: p.meta.createdAt, updated_at: p.meta.updatedAt, archived: false };
        if (cmd === "app_info") return Promise.resolve({ version: "2.30.5", dataDir: "/nowhere", documentVersion: 1, os });
        if (cmd === "list_projects") return Promise.resolve([meta]);
        if (cmd === "load_project") return Promise.resolve({ meta, document_version: p.documentVersion, document: p.document });
        if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1" });
        if (cmd === "vault_status") return Promise.resolve({ exists: true, unlocked: true, credentials: 0, minimumPassphrase: 12 });
        return Promise.resolve([]);
      },
    };
  }, { p: lan, os });
  win.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));
  await win.goto(URL, { waitUntil: "networkidle" });
  await settle(win);
  await win.locator(".cv-project-open").first().click();
  await settle(win);
  await win.evaluate((results) => {
    window.__cvStore.setState({ session: { id: "s9", state: "running", startedAt: 1 } });
    results.forEach(([probe, summary], i) => window.__cvEmit("corelens://engine", {
      kind: "sample", session_id: "s9", status: summary.startsWith("Reply") ? "healthy" : "down",
      result: { probe_id: probe, timestamp_ms: 3000 + i, outcome: summary.startsWith("Reply") ? "success" : /^No route/.test(summary) ? "os_error" : "unreachable",
        rtt_ms: summary.startsWith("Reply") ? 3 : null, resolved: [], summary, error_message: summary.startsWith("Reply") ? null : summary },
    }));
  }, results);
  await settle(win);
  await win.waitForTimeout(400);
  return win;
};
const lanBanner = (win) => win.locator('[data-region="local-network-banner"]');
{
  const win = await localRun("macos", [["x", NO_ROUTE_PING], ["y", NO_ROUTE_TCP], ["z", "Reply, 12 ms"]]);
  const banner = lanBanner(win);
  const said = (await banner.textContent().catch(() => "")) ?? "";
  check("on macOS, every private address refused and a public one answering shows the local network banner",
    (await banner.count()) === 1 && said.includes("macOS may be blocking Corelens from your local network.") &&
    said.includes("Turn on Corelens Desktop AI in System Settings > Privacy & Security > Local Network, then quit and reopen Corelens."), said);
  if ((await banner.count()) === 1) await banner.locator('[data-action="local-network-dismiss"]').click();
  await settle(win);
  check("and it can be dismissed", (await lanBanner(win).count()) === 0);
  await win.close();
}
{
  const win = await localRun("windows", [["x", NO_ROUTE_PING], ["y", NO_ROUTE_TCP], ["z", "Reply, 12 ms"]]);
  check("never on Windows, the same results or not", (await lanBanner(win).count()) === 0);
  await win.close();
}
{
  const win = await localRun("macos", [["x", NO_ROUTE_PING], ["y", "Reply, 2 ms"], ["z", "Reply, 12 ms"]]);
  check("and not on macOS when one private address answers", (await lanBanner(win).count()) === 0);
  await win.close();
}

await browser.close();
console.log(failures === 0 ? "\nall checks passed" : `\n${failures} check(s) failed`);
process.exit(failures === 0 ? 0 : 1);
