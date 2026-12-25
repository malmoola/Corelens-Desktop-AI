// Connected devices and AI-started discovery: Inventory's second view lists
// what is plugged into the switches, named, profiled with its confidence,
// filtered and exported as a workbook with usernames only when ticked; a
// device's note is kept. Settings > AI holds two ticks, both off. A
// discovery run the AI proposes waits in a dialog: approving starts it as
// Discover would and hands the run back; declining starts nothing.
// Stubbed backend; invented names, documentation addresses and MACs.
//
//     npm run dev            # in another terminal
//     node e2e/connected.mjs
import { chromium, settle, openSettingsSection } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const project = {
  meta: { id: "conn", name: "Connected lab", createdAt: NOW, updatedAt: NOW },
  documentVersion: 1,
  document: {
    activePageId: "p1",
    probes: [],
    pages: [{
      id: "p1", name: "Core", canvas: { gridEnabled: true, snapEnabled: true, minimap: false, nodeStyle: "glyph" },
      nodes: [{ id: "a", type: "device", position: { x: 0, y: 0 }, width: 76, height: 76,
        data: { label: "ACC-1", deviceType: "access-switch", tags: [], addresses: [{ id: "a1", label: "Mgmt", address: "192.0.2.11", isPrimary: true }], locked: false, maintenance: false, showDetails: true } }],
      edges: [],
    }],
  },
};

const profile = (kind, kindLabel, confidence, reason, extra = {}) => ({
  kind, kindLabel, confidence, os: "", evidence: [{ kind, weight: 3, reason }], notes: [], suggestedAuth: "", mabCandidate: false, dot1xSeen: false, ...extra,
});
const base = { switch: "ACC-1", switchAddress: "192.0.2.11", otherIps: [], randomized: false, dhcpClass: null, dnsName: null, localName: null, neighbour: null, power: null, auth: null, portConfig: null, confirmedKind: null, owner: "", location: "", notes: "", firstSeen: NOW, lastSeen: NOW, was: "" };
const DEVICES = [
  { ...base, port: "Gi1/0/5", mac: "00:00:5E:00:53:01", ip: "192.0.2.50", vlan: "10", vendor: "Example Phones", dhcpHost: "SEP00005E005301", name: "SEP00005E005301", nameSource: "DHCP",
    power: { watts: 6.1, class: "2", device: "Example IP Phone" }, auth: { method: "mab", status: "Authorized", domain: "VOICE", username: "fake-user" }, status: "same",
    profile: profile("ip_phone", "IP phone", "high", "In the voice domain", { suggestedAuth: "MAB, voice domain", mabCandidate: true }) },
  { ...base, port: "Gi1/0/7", mac: "00:00:5E:00:53:02", ip: "192.0.2.51", vlan: "20", vendor: "Example Printers", dhcpHost: "NPI0A0B0C", name: "NPI0A0B0C", nameSource: "DHCP", status: "new",
    profile: profile("printer", "Printer", "medium", "Name looks like a printer's") },
  { ...base, port: "Gi1/0/9", mac: "02:00:5E:00:53:03", ip: null, vlan: "20", vendor: null, dhcpHost: null, randomized: true, name: "", nameSource: "", status: "same",
    profile: profile("unknown", "Unknown", "unknown", "Nothing identifies it") },
];

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1500, height: 950 } });
await page.addInitScript(({ p, devices }) => {
  localStorage.setItem("corelens.projects.v1", JSON.stringify({ [p.meta.id]: p }));
  let next = 1;
  window.__calls = [];
  window.__listeners = {};
  window.__ai = { connectedTools: false, discoveryTools: false, diagramTools: false };
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__TAURI_INTERNALS__ = {
    transformCallback(cb) { const id = next++; window[`_${id}`] = cb; return id; },
    invoke(cmd, args = {}) {
      window.__calls.push({ cmd, args });
      if (cmd === "plugin:event|listen") { (window.__listeners[args.event] ??= []).push(args.handler); return Promise.resolve(next++); }
      const meta = { id: p.meta.id, name: p.meta.name, customer: "", site: "", ticket: "", engineer: "", description: "", created_at: p.meta.createdAt, updated_at: p.meta.updatedAt, archived: false };
      if (cmd === "list_projects") return Promise.resolve([meta]);
      if (cmd === "load_project") return Promise.resolve({ meta, document_version: p.documentVersion, document: p.document });
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1" });
      if (cmd === "connected_devices") {
        const s = args.scope ?? {};
        const shown = devices.filter((d) => (!s.kinds?.length || s.kinds.includes(d.profile.kind)) && (!s.vlans?.length || s.vlans.includes(d.vlan)));
        return Promise.resolve({ runId: "col-1", runStartedMs: 1756000000000, runFinishedMs: 1756000060000, total: devices.length, shown: shown.length, devices: shown,
          switches: ["ACC-1"], vlans: ["10", "20"], kinds: [["ip_phone", "IP phone", 1], ["printer", "Printer", 1], ["unknown", "Unknown", 1]],
          ports: 12, freePorts: 9, unplaced: 1, history: true, dnsNames: true, localNames: false });
      }
      if (cmd === "connected_devices_workbook") return Promise.resolve([80, 75, 3, 4]);
      if (cmd === "connected_device_note_set") return Promise.resolve(null);
      if (cmd === "pick_export_target") return Promise.resolve({ token: `t-${next++}`, path: `/tmp/${args.filename}` });
      if (cmd === "save_export") return Promise.resolve(null);
      if (cmd === "ai_setting_set") {
        if (args.key === "aiConnectedTools") window.__ai.connectedTools = args.value === "1";
        if (args.key === "aiDiscoveryTools") window.__ai.discoveryTools = args.value === "1";
        if (args.key === "aiDiagramTools") window.__ai.diagramTools = args.value === "1";
      }
      if (cmd === "ai_settings" || cmd === "ai_setting_set") return Promise.resolve({ ...window.__ai, localOnly: false, localOnlyApp: false, chatEnabled: false, provider: "anthropic", models: { anthropic: "claude-opus-5-5", openai: "gpt-6-astra", ollama: "qwen3" }, openaiBaseUrl: "https://api.openai.com/v1", openaiStyle: "responses", ollamaBaseUrl: "http://localhost:11434", maxToolCalls: 15, toolOutputChars: 12000, chatRetentionDays: 90, auditRetentionDays: 90, proposalTimeoutMinutes: 10, keys: { anthropic: false, openai: false } });
      if (cmd === "app_info") return Promise.resolve({ version: "2.13.0", dataDir: "/nowhere", documentVersion: 1 });
      if (cmd === "mcp_status") return Promise.resolve({ enabled: false, socket: "", exe: "", clients: [] });
      if (cmd === "list_workspaces") return Promise.resolve({ workspaces: [{ id: "unassigned", name: "Unassigned", createdMs: 0, unassigned: true }], placement: { conn: "unassigned" } });
      if (cmd === "get_workspace_settings") return Promise.resolve({});
      if (cmd === "app_log_info") return Promise.resolve({ folder: "/nowhere/logs", files: [], totalBytes: 0, limitBytes: 52428800, verboseUntilMs: 0 });
      if (cmd === "discovery_proposals") return Promise.resolve(window.__waiting ?? []);
      if (cmd === "discovery_decide") { window.__waiting = []; return Promise.resolve(null); }
      if (cmd === "start_collection") return Promise.resolve("col-ai-7");
      if (cmd === "start_sweep") return Promise.resolve(1);
      if (cmd === "collection_topology") return Promise.resolve({ devices: [], notVisited: [], leftOut: null });
      return Promise.resolve([]);
    },
  };
  window.__emit = (event, payload) => {
    for (const id of window.__listeners[event] ?? []) {
      if (window[`_${id}`]) window[`_${id}`]({ event, id, payload });
    }
  };
}, { p: project, devices: DEVICES });
page.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));
await page.goto(URL, { waitUntil: "networkidle" });
await settle(page);

const calls = (cmd) => page.evaluate((cmd) => window.__calls.filter((c) => c.cmd === cmd), cmd);

// ------------------------------------------- Settings > AI: both ticks off
await page.locator('[data-action="app-settings"]').click();
await settle(page);
await openSettingsSection(page, "ai");
const connectedTick = page.locator('[data-field="ai-connected-tools"]');
const discoveryTick = page.locator('[data-field="ai-discovery-tools"]');
check("Settings > AI has both ticks, and both start off",
  (await connectedTick.count()) === 1 && (await discoveryTick.count()) === 1 && !(await connectedTick.isChecked()) && !(await discoveryTick.isChecked()));
// The two ticks that hold only an assistant connected through the bridge
// are with the bridge's own switch, not among the chat's.
{
  const inPart = (part, field) => page.locator(`[data-region="${part}"] [data-field="${field}"]`).count();
  check("the connected-devices tick is in the chat's part",
    (await inPart("ai-chat-settings", "ai-connected-tools")) === 1 && (await inPart("ai-mcp", "ai-connected-tools")) === 0);
  check("the bridge's discovery and diagram ticks are in the bridge's part, under its switch, and not in the chat's",
    (await inPart("ai-mcp", "ai-discovery-tools")) === 1 && (await inPart("ai-mcp", "ai-diagram-tools")) === 1
    && (await inPart("ai-chat-settings", "ai-discovery-tools")) === 0 && (await inPart("ai-chat-settings", "ai-diagram-tools")) === 0
    && (await page.locator('[data-region="ai-mcp"]').evaluate((part) => {
      const order = [...part.querySelectorAll("input[data-field]")].map((i) => i.getAttribute("data-field"));
      return order.indexOf("mcp-enabled") === 0 && order.indexOf("ai-discovery-tools") > 0 && order.indexOf("ai-diagram-tools") > order.indexOf("ai-discovery-tools");
    })));
}
await connectedTick.click();
await settle(page);
const setCalls = await calls("ai_setting_set");
check("the tick shows what was saved", await connectedTick.isChecked());
check("ticking one saves only that one, as \"1\"",
  setCalls.length === 1 && setCalls[0].args.key === "aiConnectedTools" && setCalls[0].args.value === "1", JSON.stringify(setCalls));
check("and the discovery tick stays off", !(await discoveryTick.isChecked()));
await connectedTick.click();
await settle(page);
check("unticking clears it", (await calls("ai_setting_set")).at(-1).args.value === null);
// The tick that lets an assistant over the bridge change the diagram: off,
// saved under its own key, and nothing else moves with it.
const diagramTick = page.locator('[data-field="ai-diagram-tools"]');
check("the diagram tick is there and starts off", (await diagramTick.count()) === 1 && !(await diagramTick.isChecked()));
await diagramTick.click();
await settle(page);
check("ticking it saves aiDiagramTools as \"1\" and shows it",
  (await calls("ai_setting_set")).at(-1).args.key === "aiDiagramTools" && (await calls("ai_setting_set")).at(-1).args.value === "1" && (await diagramTick.isChecked()) && !(await discoveryTick.isChecked()) && !(await connectedTick.isChecked()));
await diagramTick.click();
await settle(page);
check("and unticking clears it", (await calls("ai_setting_set")).at(-1).args.key === "aiDiagramTools" && (await calls("ai_setting_set")).at(-1).args.value === null && !(await diagramTick.isChecked()));
await page.keyboard.press("Escape");
await page.goto(URL, { waitUntil: "networkidle" });
await settle(page);

// ------------------------------------------------- Inventory > Connected
await page.locator(".cv-project-open").first().click();
await settle(page);
await page.locator(".cv-nav-item", { hasText: /^Inventory$/ }).click();
await settle(page);
await page.locator('[data-view="connected"]').click();
await settle(page);
const view = page.locator('[data-region="connected-devices"]');
check("Inventory has a Connected devices view", (await view.count()) === 1);
const rows = view.locator('[data-region="connected-table"] tbody tr');
check("every device plugged into the switches is listed", (await rows.count()) === 3, String(await rows.count()));
const phone = (await view.locator('tr[data-mac="00:00:5E:00:53:01"]').innerText()).replace(/\s+/g, " ");
check("a row names the device, its address, port, VLAN, PoE, its access and its kind with how sure",
  /SEP00005E005301/.test(phone) && /192\.0\.2\.50/.test(phone) && /Gi1\/0\/5/.test(phone) && /6\.1 W/.test(phone) && /IP phone/.test(phone) && /high/i.test(phone), phone);
check("a private (randomized) MAC is marked", (await view.locator('tr[data-mac="02:00:5E:00:53:03"] .cv-inventory-drift').count()) === 1);
check("a new device says so", /new/i.test(await view.locator('tr[data-status="new"]').innerText()));
const count = await view.locator('[data-region="connected-count"]').innerText();
check("the count says how many, from which run, the ports free and what was placed nowhere", /3 of 3/.test(count) && /9/.test(count) && /1/.test(count), count);
check("the usernames never reach the table", !(await view.innerText()).includes("fake-user"));

// Narrowed by kind: the scope goes to Rust.
await view.locator('[data-field="connected-kind"]').selectOption("printer");
await settle(page);
const lastScope = (await calls("connected_devices")).at(-1).args.scope;
check("choosing a kind asks for that kind alone", JSON.stringify(lastScope.kinds) === JSON.stringify(["printer"]), JSON.stringify(lastScope));
check("and only it is listed", (await rows.count()) === 1 && (await rows.first().getAttribute("data-kind")) === "printer");
await view.locator('[data-field="connected-kind"]').selectOption("");
await settle(page);

// Details and the engineer's note. Clicked on the device's own name: the
// switch's name further along the row is a link to the switch.
await view.locator('tr[data-mac="00:00:5E:00:53:01"] td').first().click();
await settle(page);
const details = page.locator('[data-region="connected-details"]');
check("a device opens its details with why it was profiled", (await details.count()) === 1 && /voice domain/i.test(await details.innerText()), (await details.innerText()).slice(0, 300));
await details.locator('[data-field="connected-note-kind"]').selectOption("ip_phone");
await details.locator('[data-action="connected-note-save"]').click();
await settle(page);
const note = (await calls("connected_device_note_set")).at(-1);
check("saving the note keeps the engineer's word for that MAC", note && note.args.mac === "00:00:5E:00:53:01" && note.args.note.kind === "ip_phone", JSON.stringify(note?.args));

// Export: usernames only when ticked, and the tick is not remembered.
await view.locator('[data-action="connected-export"]').click();
await settle(page);
let book = (await calls("connected_devices_workbook")).at(-1);
check("the workbook is asked for without usernames by default", book && book.args.includeUsernames === false, JSON.stringify(book?.args));
const target = (await calls("pick_export_target")).at(-1);
check("and saved as an .xlsx named for the project", /connected-lab-connected-devices\.xlsx$/.test(target?.args.filename ?? ""), target?.args.filename);
await view.locator('[data-field="connected-usernames"]').check();
await view.locator('[data-action="connected-export"]').click();
await settle(page);
book = (await calls("connected_devices_workbook")).at(-1);
check("with the tick, the workbook holds usernames", book.args.includeUsernames === true);
check("the usernames tick is never saved as a setting", !(await calls("set_setting")).some((c) => /username/i.test(c.args.key)));

// ------------------------------------------ the AI proposes a collection
const proposal = (id, engine, extra = {}) => ({ id, projectId: "conn", engine, targets: ["192.0.2.11"], credentialId: "cred-1", credentialLabel: "Read-only", maxHops: 1, maxDevices: 20, within: ["192.0.2.0/24"], why: "List what is plugged into ACC-1.", askedBy: "anthropic claude-opus-5-5", createdMs: NOW, ...extra });
await page.evaluate((p) => { window.__waiting = [p]; window.__emit("corelens://discovery-proposals", [p]); }, proposal("disc-1", "collect"));
await settle(page);
const dialog = page.locator('[data-region="discovery-approval"]');
check("a proposal opens the approval dialog", (await dialog.count()) === 1);
const said = (await dialog.innerText()).replace(/\s+/g, " ");
check("it says the engine, where, the saved login, how far and inside what, and why",
  /Collection/.test(said) && /192\.0\.2\.11/.test(said) && /Read-only/.test(said) && /1 hops?/.test(said) && /192\.0\.2\.0\/24/.test(said) && /List what is plugged into ACC-1/.test(said), said);
check("nothing has started before the engineer answers", (await calls("start_collection")).length === 0);
await dialog.locator('[data-action="discovery-approve"]').click();
await settle(page);
const started = (await calls("start_collection")).at(-1);
check("approving starts the collection with the saved login by id, no password, and the boundary",
  started && started.args.input.targets === "192.0.2.11" && started.args.input.credentialId === "cred-1" && started.args.credentials === undefined
    && started.args.input.follow?.maxHops === 1 && started.args.input.follow?.subnetLimit === "192.0.2.0/24", JSON.stringify(started?.args));
const decided = (await calls("discovery_decide")).at(-1);
check("and hands the run back to the AI", decided && decided.args.id === "disc-1" && decided.args.approve === true && decided.args.runId === "col-ai-7", JSON.stringify(decided?.args));
await page.evaluate(() => window.__emit("corelens://discovery-proposals", []));
await settle(page);
check("the dialog closes once nothing waits", (await dialog.count()) === 0);
// The run the engineer approved is followed to its end although no Discover
// panel has been on the screen: its devices are listed, and when it ends it
// is not left looking under way.
await page.evaluate(() => {
  const say = (e) => window.__emit("corelens://collection", { runId: "col-ai-7", ...e });
  say({ kind: "started", targets: 1 });
  say({ kind: "device", deviceId: "dev-a", host: "192.0.2.11", phase: "connecting" });
  say({ kind: "deviceDone", deviceId: "dev-a", host: "192.0.2.11", os: null, failure: null, commands: 1 });
  say({ kind: "finished", devices: 1, failed: 0, cancelled: false });
});
await page.waitForFunction(() => window.__cvStore.getState().discoverRun === null);
const followed = await page.evaluate(() => { const s = window.__cvStore.getState(); return { topology: window.__calls.filter((c) => c.cmd === "collection_topology").length, list: s.discoverDevices && { run: s.discoverDevices.runId, ended: s.discoverDevices.ended, states: [...s.discoverDevices.rows.values()].map((r) => r.state) } }; });
check("an approved run is followed to its end with no Discover panel shown: its devices listed, its result read",
  followed.topology === 1 && followed.list?.run === "col-ai-7" && followed.list.ended === true && JSON.stringify(followed.list.states) === JSON.stringify(["collected"]), JSON.stringify(followed));

// ------------------------------------------------ a sweep, declined
await page.evaluate((p) => { window.__waiting = [p]; window.__emit("corelens://discovery-proposals", [p]); }, proposal("disc-2", "sweep", { targets: ["192.0.2.0/24"], credentialId: null, credentialLabel: null, maxHops: 0, within: [] }));
await settle(page);
check("a sweep says it scans no ports and asks for no login",
  /no port scan/i.test(await dialog.innerText()) && (await dialog.locator('[data-field="discovery-login"]').count()) === 0);
await dialog.locator('[data-field="discovery-note"]').fill("not during business hours");
await dialog.locator('[data-action="discovery-decline"]').click();
await settle(page);
const declined = (await calls("discovery_decide")).at(-1);
check("declining starts nothing and passes the note", (await calls("start_sweep")).length === 0 && declined.args.approve === false && declined.args.note === "not during business hours", JSON.stringify(declined.args));

// ------------------------------------------ another project's proposal
await page.evaluate((p) => { window.__waiting = [p]; window.__emit("corelens://discovery-proposals", [p]); }, proposal("disc-3", "collect", { projectId: "elsewhere" }));
await settle(page);
check("another project's proposal is not shown here", (await dialog.count()) === 0);

// ------------------------------------------------ from a row to its switch
// A row names the switch a device hangs off. Where that switch is drawn,
// its name is the way to it: the screen closes and the switch is selected.
{
  if ((await view.count()) === 0) {
    await page.locator(".cv-nav-item", { hasText: /^Inventory$/ }).click();
    await settle(page);
    await page.locator('[data-view="connected"]').click();
    await settle(page);
  }
  const link = view.locator('tr[data-mac="00:00:5E:00:53:01"] [data-action="show-on-diagram"]');
  check("a row's switch, where it is drawn, is a link to it", (await link.count()) === 1 && (await link.innerText()) === "ACC-1", String(await link.count()));
  await link.click();
  await settle(page);
  const went = await page.evaluate(() => { const s = window.__cvStore.getState(); return { tools: s.toolsOpen, selected: s.selectedNodeId, page: s.doc.activePageId }; });
  check("following it closes the screen and selects the switch on the diagram", went.tools === false && went.selected === "a" && went.page === "p1" && (await view.count()) === 0, JSON.stringify(went));
  check("and opens no details for the row on the way", (await page.locator('[data-region="connected-details"]').count()) === 0);
}

await browser.close();
console.log(failures ? `\n${failures} failed` : "\nall passed");
process.exit(failures ? 1 : 0);
