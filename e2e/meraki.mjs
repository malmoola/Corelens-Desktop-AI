// Drives the Meraki tab through the real path.
//
// There is no Meraki key on this machine and no Dashboard to talk to, so the
// Tauri bridge is stubbed and the backend's answers handed back the way Rust
// hands them back. Everything above the stub is the real application: the real
// Settings screen, the real pickers, the real report.
//
// This is the check that catches the failure this feature is most likely to
// have — a tab that renders and never calls anything, or calls with the wrong
// argument names and silently shows nothing. The unit tests cannot see that.
//
//     npm run dev            # in another terminal
//     node e2e/meraki.mjs
import { chromium, settle, openSettingsSection } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const project = {
  meta: { id: "mk", name: "Meraki", customer: "", site: "", ticket: "", engineer: "",
    description: "", createdAt: NOW, updatedAt: NOW, archived: false },
  documentVersion: 1,
  document: { nodes: [], edges: [], probes: [], canvas: {} },
};

// Invented throughout: the shapes are Meraki's, the values are not.
const credentials = [
  { id: "cred-ssh", label: "Core switches", kind: "ssh", username: "admin", detail: "", hasSecondSecret: false },
];
// The Meraki key is the application's, one for every project: the page sees
// its label and the fixed id that names it, never the key.
const APP_KEY_ID = "meraki-application-key";

const organizations = [
  { id: "111", name: "Example Group", url: null },
  { id: "222", name: "Second Customer", url: null },
];

const networks = {
  111: [
    { id: "N_1", name: "Head Office", productTypes: ["appliance", "switch", "wireless"], organizationId: "111", timeZone: null, tags: [] },
    { id: "N_2", name: "Branch", productTypes: ["appliance"], organizationId: "111", timeZone: null, tags: [] },
  ],
  222: [],
};

const profiles = [
  { id: "smb", label: "Small business", summary: "Only faults that affect service count as actions.",
    thresholds: { latencyMs: 250, lossPct: 3, chanUtilPct: 65, nonWifiPct: 30, wifiFailPct: 15, clientFailCount: 5, licenceDays: 30, stpEventCount: 20 },
    defaultSeverity: "advisory", actions: ["uplink.down"] },
  { id: "regulated", label: "High security", summary: "Every gap counts as an action.",
    thresholds: { latencyMs: 120, lossPct: 1, chanUtilPct: 45, nonWifiPct: 20, wifiFailPct: 5, clientFailCount: 3, licenceDays: 90, stpEventCount: 8 },
    defaultSeverity: "action", actions: ["uplink.down", "ids.not_prevention"] },
];

const report = (profileId) => ({
  takenAt: "2026-09-23T10:15:00Z",
  organization: "Example Group",
  network: "Head Office",
  profile: profiles.find((p) => p.id === profileId) ?? profiles[0],
  dataWindows: "settings as they are now; clients over 24 hours; security events over 7 days.",
  notes: ["Port-level data was read for the first 30 of 48 switches."],
  checks: [
    { id: "mx-device-status", section: "firewall", num: "1", title: "Device Status and Connectivity",
      navigation: "Security & SD-WAN > Appliance status",
      checklist: ["Uplink status (WAN 1, WAN 2 – online, latency, loss)", "Review Recent Events for reboots or failovers"],
      status: "attention", summary: "1 device of 3 not online.", observations: ["Both are on the same switch."],
      details: [{ label: "Devices not online", columns: ["Kind", "Name"], rows: [["switch", "Closet B"]] }],
      steps: ["Open the appliance status page and select the device reported as down.",
              "Confirm the cable to the modem or ISP handoff is seated."],
      findings: [{ code: "device.switch_offline", severity: "action" }] },
    { id: "mx-threat-protection", section: "firewall", num: "5", title: "Threat Protection Configuration",
      navigation: "Security & SD-WAN > Threat protection",
      checklist: ["Advanced Malware Protection (AMP)", "Intrusion Detection and Prevention (IDS/IPS)"],
      status: profileId === "regulated" ? "attention" : "advisory",
      summary: "IDS is in detection mode.", observations: [], details: [],
      steps: ["Open Security & SD-WAN > Threat protection.", "Set intrusion detection to Prevention."],
      findings: [{ code: "ids.not_prevention", severity: profileId === "regulated" ? "action" : "advisory" }] },
    { id: "mx-content-filtering", section: "firewall", num: "6", title: "Content Filtering",
      navigation: "Security & SD-WAN > Content filtering",
      checklist: ["Ensure appropriate category-based filtering is enabled"],
      status: "manual", summary: "Content filtering was not returned.", observations: [], details: [],
      steps: ["Not returned by the API for this network — the dashboard page named above shows it."], findings: [] },
    { id: "wifi-health", section: "wireless", num: "2", title: "Wireless Health Tool",
      navigation: "Wireless > Wireless Health",
      checklist: ["Client connection failures (authentication, DHCP, DNS)"],
      status: "pass", summary: "2.0% of connection attempts failed.", observations: [], details: [], steps: [], findings: [] },
    { id: "sw-ports", section: "switching", num: "2", title: "Port Status and Utilization",
      navigation: "Switch > Switch ports",
      checklist: ["Errors: CRCs, collisions, STP changes, high utilization"],
      status: "pass", summary: "48 ports across 2 switches reporting normally.",
      observations: [], details: [], steps: [], findings: [] },
  ],
});

const calls = [];

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1500, height: 1100 } });
await page.addInitScript(({ p, creds, orgs, nets, profs, rep, appKeyId }) => {
  localStorage.setItem("corelens.projects.v1", JSON.stringify({ [p.meta.id]: p }));
  window.__cvCalls = [];
  // A device of the project was found in an organisation not yet allowed.
  window.__cvAsked = [{ organizationId: "222", organizationName: "Second Customer", devices: ["Lobby AP"] }];
  const listeners = {}, callbacks = {};
  let next = 1;
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__TAURI_INTERNALS__ = {
    transformCallback(cb) { const id = next++; callbacks[id] = cb; return id; },
    invoke(cmd, args) {
      if (cmd === "plugin:event|listen") { listeners[args.event] = args.handler; return Promise.resolve(next++); }
      window.__cvCalls.push({ cmd, args });
      const meta = { id: p.meta.id, name: p.meta.name, customer: "", site: "", ticket: "",
        engineer: "", description: "", created_at: p.meta.createdAt, updated_at: p.meta.updatedAt, archived: false };
      if (cmd === "list_projects") return Promise.resolve([meta]);
      if (cmd === "load_project")
        return Promise.resolve({ meta, document_version: p.documentVersion, document: p.document });
      if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1", welcomeSeen: "1" });
      if (cmd === "list_credentials") return Promise.resolve(creds);
      if (cmd === "vault_status") return Promise.resolve({ exists: true, unlocked: true, remembered: false });

      if (cmd === "meraki_profiles") return Promise.resolve(profs);
      // The application's key: set, until a check below takes it away.
      if (cmd === "meraki_app_key") return Promise.resolve(window.__noMerakiKey ? { set: false, label: "", movedFrom: null } : { set: true, label: "Example Dashboard key", movedFrom: null });
      if (cmd === "save_project") return Promise.resolve();
      // The project's organisations, as Rust keeps them: one picked for a
      // backup, a health check or Add to diagram is added, every network.
      const scopeOrg = (id, networkIds) => ({ organizationId: id, organizationName: orgs.find((o) => o.id === id)?.name ?? "",
        networks: (nets[id] ?? []).filter((n) => networkIds.includes(n.id)).map((n) => ({ id: n.id, name: n.name })) });
      const choose = (id) => {
        const s = window.__cvScope ?? { organizations: [] };
        if (!s.organizations.some((o) => o.organizationId === id)) s.organizations.push(scopeOrg(id, []));
        window.__cvScope = s;
        window.__cvAsked = (window.__cvAsked ?? []).filter((a) => a.organizationId !== id);
      };
      if (["meraki_backup", "meraki_health_check", "meraki_discover"].includes(cmd)) choose(args.organizationId);
      if (cmd === "meraki_scope") return Promise.resolve(window.__cvScope?.organizations.length ? window.__cvScope : null);
      if (cmd === "meraki_scope_asked") return Promise.resolve(window.__cvAsked);
      if (cmd === "meraki_scope_allow") { choose(args.organizationId); return Promise.resolve(window.__cvScope); }
      if (cmd === "meraki_scope_set") {
        window.__cvScope = { organizations: args.organizations.map((c) => scopeOrg(c.organizationId, c.networkIds)) };
        return Promise.resolve(window.__cvScope.organizations.length ? window.__cvScope : null);
      }
      if (cmd === "meraki_organizations") {
        // The page must send the id that names the application's key, never a key.
        if (args.credentialId !== appKeyId) return Promise.reject("wrong credential");
        return Promise.resolve(orgs);
      }
      if (cmd === "meraki_networks") return Promise.resolve(nets[args.organizationId] ?? []);
      if (cmd === "meraki_backup")
        return Promise.resolve({ path: "/backups/Meraki-Example-Group/2026-09-23.json",
          networks: (args.networkIds ?? []).length, read: 9, asked: 10 });
      if (cmd === "meraki_health_check") return Promise.resolve(rep(args.profile));
      if (cmd === "meraki_discover")
        return Promise.resolve({
          links: 1,
          notes: [],
          devices: [
            { hostname: "Core switch", address: "192.0.2.10", probeTarget: "192.0.2.10",
              addresses: [{ ip: "192.0.2.10", interface: null, isManagement: true }],
              class: "switch", platform: "MS120-8", serial: "Q1", version: "MS 15.21",
              neighbors: [{ deviceId: "Front desk AP", shortName: "Front desk AP", serial: "Q2",
                addresses: [], localInterface: "12", remoteInterface: "wired0", platform: null,
                capabilities: [], version: null, class: "unknown", discoveredBy: "lldp",
                vendor: null, chassisId: null }],
              hops: 0, reachedBy: "reported", attached: [], portChannels: [],
              defaultNextHop: null, stack: null, routes: [], spanningTree: [], vlans: [],
              portVlans: [], ports: [], uptimeSeconds: null, counters: [], dnsName: null },
            { hostname: "Front desk AP", address: "", probeTarget: "", addresses: [],
              class: "access-point", platform: "MR46", serial: "Q2", version: null,
              neighbors: [{ deviceId: "Core switch", shortName: "Core switch", serial: "Q1",
                addresses: [], localInterface: "wired0", remoteInterface: "12", platform: null,
                capabilities: [], version: null, class: "unknown", discoveredBy: "lldp",
                vendor: null, chassisId: null }],
              hops: 0, reachedBy: "reported", attached: [], portChannels: [],
              defaultNextHop: null, stack: null, routes: [], spanningTree: [], vlans: [],
              portVlans: [], ports: [], uptimeSeconds: null, counters: [], dnsName: null },
          ],
        });
      return Promise.resolve([]);
    },
  };
}, { p: project, creds: credentials, orgs: organizations, nets: networks, profs: profiles,
     rep: (id) => id, appKeyId: APP_KEY_ID });

// The stub above cannot hold a function, so the report is built here instead.
await page.addInitScript((built) => {
  const inner = window.__TAURI_INTERNALS__.invoke;
  window.__TAURI_INTERNALS__.invoke = (cmd, args) => {
    if (cmd === "meraki_health_check") {
      window.__cvCalls.push({ cmd, args });
      return Promise.resolve(built[args.profile] ?? built.smb);
    }
    return inner(cmd, args);
  };
}, { smb: report("smb"), regulated: report("regulated") });

await page.goto(URL, { waitUntil: "networkidle" });
await settle(page);
await page.locator(".cv-project-open").first().click();
await settle(page);

// Settings, on the rail — where a user would look for it.
await page.locator(".cv-nav-item", { hasText: /^Settings$/ }).click();
await settle(page);
await openSettingsSection(page, "meraki");

const meraki = page.locator(".cv-meraki");
check("Meraki is on the Settings screen", (await meraki.count()) === 1);

// The project's organisations: none yet, and the section says what that
// means for Diagnose and the assistant.
check("a project with no organisation chosen says so", (await meraki.locator('[data-hint="meraki-scope-none"]').count()) === 1);
check("and that Diagnose and the assistant reach only the chosen organisations",
  /reach only these organisations/.test(await meraki.locator('[data-region="meraki-scope"]').innerText().catch(() => "")));

// Only the application's Meraki key is used: an SSH password must never be
// sendable to api.meraki.com, and the first guard against that is not
// offering any other credential as the key.
const merakiText = await meraki.innerText();
check("the application's Meraki key is named, and no other credential is offered as the key",
  /Using the application.s key .Example Dashboard key./.test(merakiText) && !/Core switches/.test(merakiText),
  merakiText.slice(0, 200).replace(/\n/g, " | "));

await meraki.locator("button", { hasText: "Connect" }).first().click();
await settle(page);

const customerOptions = await meraki.locator("select").nth(0).locator("option").allTextContents();
check("the customers come back from the key and are picked, not typed",
  customerOptions.join(" ").includes("Example Group") && customerOptions.join(" ").includes("Second Customer"),
  JSON.stringify(customerOptions));

await meraki.locator("select").nth(0).selectOption("111");
await settle(page);

const networkOptions = await meraki.locator("select").nth(1).locator("option").allTextContents();
check("choosing a customer loads its networks",
  networkOptions.join(" ").includes("Head Office") && networkOptions.join(" ").includes("Branch"),
  JSON.stringify(networkOptions));

// The backup, over the whole customer when no single network is chosen.
await meraki.locator("button", { hasText: "Back up configuration" }).first().click();
await settle(page);
const note = await meraki.locator(".cv-saved-note").first().innerText().catch(() => "");
check("a backup says where it was written", /Meraki-Example-Group/.test(note), note);
check("and says so when the key could not read everything", /9 of 10/.test(note), note);
{
  const show = meraki.locator('.cv-saved-note [data-action="show-in-folder"]').first();
  check("the backup's line offers Show in folder", (await show.count()) === 1);
  await show.click().catch(() => undefined);
  await settle(page);
  const opened = await page.evaluate(() => window.__cvCalls.filter((c) => c.cmd === "open_attachment").at(-1)?.args ?? null);
  check("which shows where the backup was written, and opens no file", opened?.path === "/backups/Meraki-Example-Group/2026-09-23.json" && opened.reveal === true, JSON.stringify(opened));
}
check("picking the customer for a backup chose it for the project",
  /Example Group, all of its networks/.test(await meraki.locator('[data-hint="meraki-scope-now"]').innerText().catch(() => "")));

await meraki.locator("select").nth(1).selectOption("N_1");
await settle(page);
await meraki.locator("button", { hasText: "Run health check" }).first().click();
await settle(page);

const reportView = page.locator(".cv-meraki-report");
check("the health check renders on screen", (await reportView.count()) === 1);

const tiles = await reportView.locator(".cv-meraki-tile").allTextContents();
check("every verdict is counted, including the ones with none",
  tiles.length === 5 && tiles.join(" ").includes("Not reported"), JSON.stringify(tiles));

// The document's front matter, which an earlier version lacked.
const reportText = await reportView.innerText();
check("the report names the customer, the networks and when it was read",
  /customer/i.test(reportText) && /Example Group/.test(reportText)
    && /networks assessed/i.test(reportText) && /date generated/i.test(reportText),
  reportText.slice(0, 260).replace(/\n/g, " | "));
check("it explains what each verdict means before using them",
  /how to read this report/i.test(reportText) && /checked and healthy/i.test(reportText));
check("it says how many items were assessed", /5 items assessed/.test(reportText), reportText.slice(0, 200));
// What the run could not read is said where the reader is told how to read
// the rest: it was written down as the run went and shown nowhere.
check("and what could not be read, in the run's own words",
  /first 30 of 48 switches/.test(await page.locator('[data-region="meraki-not-read"]').textContent().catch(() => "") ?? ""));

// Three checklists, not one flat list.
const sections = await reportView.locator(".cv-meraki-section > h4").allTextContents();
check("the items are grouped into the three health check lists",
  sections.length === 3 && sections.join(" ").includes("Firewall (MX)")
    && sections.join(" ").includes("Wireless") && sections.join(" ").includes("Switch"),
  JSON.stringify(sections));

// Ranked within a section: attention first.
const firewallTitles = await reportView.locator(".cv-meraki-section").first()
  .locator(".cv-meraki-check-title").allTextContents();
check("what needs attention is at the top of its section",
  firewallTitles[0] === "Device Status and Connectivity", JSON.stringify(firewallTitles));

const actionRows = await reportView.locator(".cv-meraki-actions").first().locator("tbody tr").count();
check("only actions are in the action items table", actionRows === 1, `${actionRows} rows`);

// And advisories get their own table, rather than being dropped.
const tables = await reportView.locator(".cv-meraki-actions").count();
check("advisories are listed separately rather than hidden", tables === 2, `${tables} summary tables`);
check("an advisory is still shown as an item",
  reportText.includes("Threat Protection Configuration"));

// Each item says where to look and what it covers, before its verdict.
check("every item names where in the dashboard it is",
  (await reportView.locator(".cv-meraki-nav").count()) === 5);

await reportView.locator(".cv-meraki-check-head", { hasText: "Device Status" }).first().click();
await settle(page);
const body = await reportView.locator(".cv-meraki-check-body").first().innerText();
check("an item shows what it covers", /checklist/i.test(body) && /Uplink status/.test(body));
check("an item shows what was observed", /observed/i.test(body));
check("a finding shows the rows it was drawn from",
  (await reportView.locator(".cv-meraki-check-body table").count()) >= 1);
check("and what to do about it, in numbered steps",
  /recommended action/i.test(body) && (await reportView.locator(".cv-meraki-steps li").count()) >= 2, body.slice(0, 300));

// The tool is not named anywhere in the customer's document.
check("the report never names the tool that made it",
  !/Corelens/i.test(reportText), (reportText.match(/.{0,40}Corelens.{0,40}/i) || [""])[0]);

// The profile changes the grading and nothing else. Same network, read again.
await meraki.locator("select").last().selectOption("regulated");
await settle(page);
await meraki.locator("button", { hasText: "Run health check" }).first().click();
await settle(page);

const regulatedRows = await reportView.locator(".cv-meraki-actions").first().locator("tbody tr").count();
check("a stricter profile promotes the same finding to an action",
  regulatedRows === 2, `${regulatedRows} rows under High security`);

const summaries = await reportView.locator(".cv-meraki-summary").allTextContents();
check("and the finding's own words do not change",
  summaries.some((s) => /IDS is in detection mode/.test(s)), JSON.stringify(summaries));

// The estate onto the diagram, the same way everything else lands.
await meraki.locator("button", { hasText: "Add to diagram" }).first().click();
await settle(page);
const placedNote = await meraki.locator(".cv-saved-note").first().innerText().catch(() => "");
check("a Meraki estate can be placed on the diagram",
  /Placed 2 devices/.test(placedNote), placedNote);

await page.locator(".cv-crumb-home").first().click();
await settle(page);
const nodeLabels = await page.locator(".react-flow__node").allTextContents();
check("the devices are really on the canvas, not just counted",
  nodeLabels.join(" ").includes("Core switch") && nodeLabels.join(" ").includes("Front desk AP"),
  JSON.stringify(nodeLabels));
check("and the link the estate reported is drawn between them",
  (await page.locator(".react-flow__edge").count()) >= 1);

// The project's organisations: a device found in one not chosen is offered
// to allow; several may be chosen, each narrowed by its networks or removed.
await page.locator(".cv-nav-item", { hasText: /^Settings$/ }).click();
await settle(page);
await openSettingsSection(page, "meraki");
const askedRow = meraki.locator('[data-region="meraki-scope-asked"]');
check("a device of the project in an organisation not chosen is named with the offer to allow it",
  /Lobby AP of this project: in Second Customer, which this project has not been allowed to use/.test(await askedRow.innerText().catch(() => ""))
    && (await meraki.locator('[data-action="meraki-scope-allow-222"]', { hasText: "Allow Second Customer for this project" }).count()) === 1);
await meraki.locator('[data-action="meraki-scope-allow-222"]').click();
await settle(page);
const allowed = await page.evaluate(() => window.__cvCalls.filter((c) => c.cmd === "meraki_scope_allow").map((c) => c.args.organizationId));
check("allowing it goes through the backend for that organisation", JSON.stringify(allowed) === JSON.stringify(["222"]), JSON.stringify(allowed));
const nowText = await meraki.locator('[data-hint="meraki-scope-now"]').innerText().catch(() => "");
check("and both organisations are listed for the project",
  /Example Group, all of its networks/.test(nowText) && /Second Customer, all of its networks/.test(nowText), nowText);
check("and the offer is gone", (await askedRow.count()) === 0);
await meraki.locator("button", { hasText: "Connect" }).first().click();
await settle(page);
await meraki.locator("select").nth(0).selectOption("111");
await settle(page);
check("a chosen organisation's networks can be ticked",
  (await meraki.locator('[data-field="meraki-scope-network-N_1"]').count()) === 1
    && (await meraki.locator('[data-field="meraki-scope-network-N_2"]').count()) === 1);
await meraki.locator('[data-field="meraki-scope-network-N_2"]').check();
await meraki.locator('[data-action="meraki-scope-save-networks"]').click();
await settle(page);
const scopeSet = await page.evaluate(() => window.__cvCalls.filter((c) => c.cmd === "meraki_scope_set").map((c) => c.args));
check("the ticks are kept through the backend, the other organisation with them",
  scopeSet.length === 1 && JSON.stringify(scopeSet[0].organizations) === JSON.stringify([{ organizationId: "111", networkIds: ["N_2"] }, { organizationId: "222", networkIds: [] }]),
  JSON.stringify(scopeSet));
check("ticked networks narrow that organisation",
  /Example Group, these networks: Branch/.test(await meraki.locator('[data-hint="meraki-scope-now"]').innerText().catch(() => "")));
await meraki.locator('[data-action="meraki-scope-remove-222"]').click();
await settle(page);
const removed = await page.evaluate(() => window.__cvCalls.filter((c) => c.cmd === "meraki_scope_set").map((c) => c.args.organizations));
check("an organisation can be removed, the rest kept",
  JSON.stringify(removed.at(-1)) === JSON.stringify([{ organizationId: "111", networkIds: ["N_2"] }])
    && !/Second Customer/.test(await meraki.locator('[data-hint="meraki-scope-now"]').innerText().catch(() => "")),
  JSON.stringify(removed));

// The key itself must never cross the bridge in either direction.
const sent = await page.evaluate(() => JSON.stringify(window.__cvCalls));
check("no API key is ever sent from the page",
  !/X-Cisco|apiKey|"secret"/.test(sent) && /credentialId/.test(sent));

const merakiCalls = await page.evaluate(() =>
  window.__cvCalls.filter((c) => c.cmd.startsWith("meraki_")).map((c) => c.cmd));
check("the page reached the backend for each step",
  merakiCalls.includes("meraki_organizations") && merakiCalls.includes("meraki_networks")
    && merakiCalls.includes("meraki_backup") && merakiCalls.includes("meraki_health_check"),
  JSON.stringify(merakiCalls));

if (process.argv[2]) await page.screenshot({ path: `${process.argv[2]}/meraki.png`, fullPage: true });

// ------------------------------------------------- no key: the way to where one is set
// With no Meraki key on this machine the section says so, and a button
// under the message opens the start screen's Settings at Meraki API key:
// the project is saved and closed first.
{
  await page.evaluate(() => { window.__noMerakiKey = true; });
  await page.locator(".cv-nav-item", { hasText: /^Diagram$/ }).click();
  await settle(page);
  await page.locator(".cv-nav-item", { hasText: /^Settings$/ }).click();
  await settle(page);
  await openSettingsSection(page, "meraki");
  const open = meraki.locator('[data-action="open-app-settings"]');
  check("with no Meraki key the section says so, with a button to where one is set",
    (await meraki.locator('[data-hint="meraki-no-key"]').count()) === 1 && (await open.count()) === 1 && (await open.innerText()).trim() === "Open Settings → Meraki API key"
      && /Saves and closes this project/.test((await open.getAttribute("title").catch(() => "")) ?? ""),
    await open.innerText().catch(() => "absent"));
  await open.click().catch(() => undefined);
  await settle(page);
  const at = await page.evaluate(() => { const s = window.__cvStore.getState(); return { open: s.meta !== null, appSettings: s.appSettings }; });
  check("pressing it closes the project and opens the start screen's Settings at Meraki API key",
    at.open === false && at.appSettings === "merakikey" && (await page.locator('.cv-settings-nav-item[data-section="merakikey"][aria-selected="true"]').count()) === 1, JSON.stringify(at));
}

await browser.close();
console.log(failures === 0 ? "\nall Meraki checks passed" : `\n${failures} failed`);
process.exit(failures === 0 ? 0 : 1);
