// The controllers and their approvals, against a stubbed backend that
// records every message the page sends and lets the harness play Rust's
// events: a change through the Meraki Dashboard and one through an FMC,
// shown in full (target, organisation and network or device, settings
// before and after, the API calls, risk and reach, the FMC's deploy
// targets, read from the FMC before approval with what already waits on
// them, Approve held off where the FMC names a device otherwise, what a
// rollback cannot put back), approved only with the name typed, denied,
// downloaded as a document without deciding anything, followed through
// its status (not read back, made but not deployed), and rolled back with
// the name typed; a Meraki live tool asked for by the
// AI, approved, declined, or closed, which declines it; known advisories
// for one device, from the inspector and the device's menu, and for every
// device from the Inventory, the approval showing exactly what each host
// is sent before anything is; Settings > Known advisories; FMC and ISE
// in a project's Settings, each project's own (the application's Settings
// only says where they went), with no key or password ever given back to
// the page, the connections saved before they were a project's offered to
// copy in or delete, and its Test connection: the certificate shown, the
// login sent only once it is trusted, a changed one warned of, a refused
// sign-in said plainly; and the Diagnose form's client, online advisories
// and Meraki networks.
// Invented names, fake serials and documentation-range addresses only.
import { chromium, settle, openSettingsSection, answerAsk } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;
// What the stub's clipboard holds when a key is pasted: it must never
// reach the page.
const CLIPBOARD = "FAKE-CLIPBOARD-KEY-0000";
const PASSWORD = "FAKE-PASSWORD-NOT-REAL";

let failures = 0;
let passed = 0;
const check = (name, ok, detail = "") => {
  if (ok) { passed++; console.log(`ok   ${name}`); }
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const device = (id, label, x, address, extra) => ({
  id, type: "device", position: { x, y: 220 },
  data: { label, deviceType: "switch", tags: [], addresses: [{ id: `${id}-a`, label: "Management", address, isPrimary: true }], ...extra },
});
const project = {
  meta: { id: "p1", name: "Example project", createdAt: NOW, updatedAt: NOW },
  document: {
    nodes: [
      device("n1", "SW1", 200, "192.0.2.10", { vendor: "Cisco", model: "C9300-48P", serial: "FAKE0001", osVersion: "17.9.1" }),
      device("n2", "FW1", 480, "192.0.2.1", { deviceType: "firewall", vendor: "Palo Alto Networks", model: "PA-440", serial: "FAKE0002", osVersion: "10.2.3" }),
      device("n3", "SW2", 760, "192.0.2.11", { vendor: "Cisco", model: "C9200L", serial: "FAKE0003" }),
    ],
    edges: [],
    probes: [],
    canvas: {},
  },
};

const browser = await chromium.launch();
const page = await browser.newPage({ viewport: { width: 1500, height: 1000 } });
await page.addInitScript(({ p, clip }) => {
  window.__calls = [];
  window.__listeners = {};
  let next = 1;
  let runs = 0;
  const S = (window.__stub = {
    apiChanges: [],
    preflight: {},
    live: [],
    managers: [],
    before: [{ id: "old-1", kind: "ise", label: "Old ISE", host: "192.0.2.50", username: "reader", pinned: true }],
    adv: { cisco: true, nvd: true, kev: true, paloAlto: false, ciscoClientId: false, ciscoClientSecret: null, nvdKey: false, localOnly: false },
    scope: null,
    asked: [],
    nets: [{ id: "N_1", name: "Branch Office 1" }, { id: "N_2", name: "Branch Office 2" }, { id: "N_3", name: "Warehouse" }],
  });
  const PLATFORM = (d) => (/cisco/i.test(d.vendor ?? "") ? ["iosxe", "Cisco IOS XE"] : /palo/i.test(d.vendor ?? "") ? ["panos", "PAN-OS"] : [null, null]);
  const plan = (devices) => {
    const ds = devices.map((d) => {
      const [platform, platformLabel] = PLATFORM(d);
      const ok = platform && d.software;
      const requests = [];
      if (ok && platform === "iosxe") requests.push({ source: "ciscoPsirt", host: "apix.cisco.com", platform, model: null, version: d.software, sent: `GET /security/advisories/v2/OSType/iosxe?version=${d.software}` });
      if (ok) requests.push({ source: "nvd", host: "services.nvd.nist.gov", platform, model: d.model || null, version: d.software, sent: `GET /rest/json/cves/2.0?virtualMatchString=cpe:2.3:o:${platform}:${d.model}:${d.software}` });
      return { key: d.key, label: d.label, platform, platformLabel, version: d.software || null, model: d.model ?? "", requests, unchecked: ok ? [] : [{ source: null, reason: "noVersion", detail: "" }] };
    });
    const requests = ds.flatMap((d) => d.requests);
    return {
      plan: { devices: ds, requests, downloads: [{ source: "cisaKev", host: "www.cisa.gov", sent: "GET /sites/default/files/feeds/known_exploited_vulnerabilities.json" }] },
      approval: requests.length ? "adv-approval-1" : null,
      localOnly: false,
      sources: ["builtin", "ciscoPsirt", "nvd", "cisaKev"],
    };
  };
  const results = (devices, approval) => ({
    online: !!approval,
    results: devices.map((d) => {
      const [platform, platformLabel] = PLATFORM(d);
      return {
        key: d.key, label: d.label, platform, platformLabel, version: d.software || null,
        advisories: d.label === "SW1"
          ? [
            { id: "EXAMPLE-SA-1", cves: ["CVE-2099-0001"], title: "A made-up web interface flaw", severity: "Critical", cvss: 9.8, affected: "17.9.1", fixed: ["17.9.4a"], exploited: true, source: "ciscoPsirt", url: "https://example.invalid/EXAMPLE-SA-1", condition: null },
            { id: "CVE-2099-0002", cves: ["CVE-2099-0002"], title: "A made-up denial of service", severity: "Medium", cvss: 5.3, affected: "17.9.1", fixed: [], exploited: false, source: "builtin", url: "https://example.invalid/CVE-2099-0002", condition: "only with the web interface on" },
          ]
          : [],
        checked: approval ? ["builtin", "ciscoPsirt", "nvd"] : ["builtin"],
        unchecked: approval ? [] : [{ source: "nvd", reason: "notApproved", detail: "" }],
      };
    }),
  });
  const emit = (event, payload) => {
    for (const { handler } of window.__listeners[event] ?? []) if (window[`_${handler}`]) window[`_${handler}`]({ event, id: handler, payload });
  };
  window.__emit = emit;
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__TAURI_INTERNALS__ = {
    transformCallback(cb) { const id = next++; window[`_${id}`] = cb; return id; },
    invoke(cmd, args = {}) {
      window.__calls.push({ cmd, args: JSON.parse(JSON.stringify(args ?? {})) });
      if (cmd === "plugin:event|listen") { const eid = next++; (window.__listeners[args.event] ??= []).push({ eid, handler: args.handler }); return Promise.resolve(eid); }
      if (cmd === "plugin:event|unlisten") { window.__listeners[args.event] = (window.__listeners[args.event] ?? []).filter((l) => l.eid !== args.eventId); return Promise.resolve(); }
      const meta = { id: p.meta.id, name: p.meta.name, customer: "", site: "", ticket: "", engineer: "", description: "", created_at: p.meta.createdAt, updated_at: p.meta.updatedAt, archived: false };
      switch (cmd) {
        case "list_projects": return Promise.resolve([meta]);
        case "save_project": return Promise.resolve();
        case "load_project": return Promise.resolve({ meta, document_version: 1, document: p.document });
        case "get_settings": return Promise.resolve({ welcomeSeen: "1" });
        case "app_info": return Promise.resolve({ version: "2.13.0", dataDir: "/nowhere", documentVersion: 1 });
        case "mcp_status": return Promise.resolve({ enabled: false, listening: false, error: null, executable: "x", setups: [] });
        // API changes
        case "api_change_list": return Promise.resolve(S.apiChanges);
        case "api_change_decide": {
          const c = S.apiChanges.find((x) => x.id === args.id);
          const out = { ...c, status: args.approve ? "running" : "denied", decidedMs: Date.now(), decidedBy: "engineer", note: args.note ?? "" };
          return Promise.resolve(out);
        }
        case "api_change_preflight": return Promise.resolve(S.preflight[args.id] ?? []);
        case "api_change_rollback": {
          const c = S.apiChanges.find((x) => x.id === args.id);
          return Promise.resolve({ ...c, status: "running" });
        }
        case "proposal_download": return Promise.resolve([35, 32, 80, 114, 111, 112, 111, 115, 97, 108, 10]);
        case "pick_export_target": return Promise.resolve({ token: `t-${next++}`, path: `/exports/${args.filename}` });
        case "save_export": return Promise.resolve();
        case "open_external_url": return Promise.resolve();
        // Meraki live tools
        case "meraki_live_proposals": return Promise.resolve(S.live);
        case "meraki_live_decide":
          S.live = S.live.filter((x) => x.id !== args.id);
          setTimeout(() => emit("corelens://meraki-live-proposals", S.live), 0);
          return Promise.resolve();
        // Known advisories
        case "advisories_settings": return Promise.resolve({ ...S.adv });
        case "advisories_setting_set": S.adv[args.source] = args.on; return Promise.resolve({ ...S.adv });
        case "advisories_key_import": S.adv[args.which] = true; window.__clipboardRead = clip; return Promise.resolve({ ...S.adv });
        case "advisories_key_forget": S.adv[args.which] = false; return Promise.resolve({ ...S.adv });
        case "advisories_plan": return Promise.resolve(plan(args.devices));
        case "advisories_decline": return Promise.resolve();
        case "advisories_check": return Promise.resolve(results(args.devices, args.approval));
        // FMC and ISE
        case "manager_connections": return Promise.resolve(S.managers.map((m) => ({ id: m.id, kind: m.kind, label: m.label, host: m.host, username: m.username, pinned: m.pinned })));
        case "manager_connection_save": {
          const id = args.id ?? `m-${next++}`;
          const was = S.managers.find((m) => m.id === id);
          const kept = { id, kind: args.kind, label: args.label, host: args.host, username: args.username, pinned: was?.pinned ?? false, secret: args.secret ?? was?.secret };
          S.managers = [...S.managers.filter((m) => m.id !== id), kept];
          return Promise.resolve(id);
        }
        case "manager_connections_before": return Promise.resolve(S.before.map((m) => ({ ...m })));
        case "manager_connection_adopt": {
          const m = S.before.find((x) => x.id === args.id);
          if (!m) return Promise.reject("No such connection saved before connections were a project's.");
          const id = `m-${next++}`;
          S.managers = [...S.managers, { ...m, id }];
          return Promise.resolve(id);
        }
        case "manager_connection_delete_before": S.before = S.before.filter((m) => m.id !== args.id); return Promise.resolve();
        case "manager_connection_delete": S.managers = S.managers.filter((m) => m.id !== args.id); return Promise.resolve();
        case "manager_connection_forget_pin": S.managers = S.managers.map((m) => (m.id === args.id ? { ...m, pinned: false, fp: undefined } : m)); return Promise.resolve();
        // Plays Rust's connection test: the certificate the server presents
        // is S.cert; the login is sent only with a kept or trusted one.
        case "manager_connection_test": {
          const m = S.managers.find((x) => x.id === args.id);
          if (!m) return Promise.reject("No such FMC or ISE connection is saved.");
          const base = { id: m.id, reachable: true, failedAt: null, reachMessage: null, keptFingerprint: m.fp ?? null, needsTrust: false, signedIn: null, signInMessage: null, version: null, domains: [], node: null, notes: [], testedMs: Date.now() };
          if (S.unreachable) return Promise.resolve({ ...base, reachable: false, failedAt: "tcp", reachMessage: `${m.host} refused the connection on port 443: nothing listens there, or a firewall turns it away.`, certificate: null, certificateState: null, pinned: !!m.pinned });
          const certificate = { fingerprint: S.cert, subject: "CN=fmc.example.net, O=Example Lab", issuer: "CN=fmc.example.net, O=Example Lab", validFrom: "2026-01-01 00:00 UTC", validUntil: "2028-01-01 00:00 UTC", expired: false };
          let state = m.fp === S.cert ? "kept" : null;
          if (!state && args.trust === S.cert) { state = "trusted"; m.fp = S.cert; m.pinned = true; }
          if (!state) return Promise.resolve({ ...base, certificate, certificateState: m.fp ? "changed" : "new", needsTrust: true, pinned: !!m.pinned });
          S.signIns = (S.signIns ?? 0) + 1;
          if (S.refuse) return Promise.resolve({ ...base, certificate, certificateState: state, signedIn: false, signInMessage: "The FMC refused the login (HTTP 401): the user name, password or token is not accepted. It was sent once and not again, so this test cannot lock the account out.", pinned: true });
          return Promise.resolve({ ...base, certificate, certificateState: state, signedIn: true, signInMessage: "The FMC accepted the login.", version: "7.7.0 (build 91)", domains: ["Global", "Global/Lab"], pinned: true });
        }
        // Diagnose
        case "meraki_scope": return Promise.resolve(S.scope);
        case "meraki_scope_networks": return Promise.resolve(S.nets);
        case "meraki_scope_asked": return Promise.resolve(S.asked);
        case "meraki_scope_allow": {
          const a = S.asked.find((x) => x.organizationId === args.organizationId);
          S.asked = S.asked.filter((x) => x.organizationId !== args.organizationId);
          S.scope = { organizations: [...(S.scope?.organizations ?? []), { organizationId: args.organizationId, organizationName: a?.organizationName ?? "", networks: [] }] };
          return Promise.resolve(S.scope);
        }
        case "diagnose_start": runs++; window.__lastRun = `d${runs}`; return Promise.resolve(window.__lastRun);
        case "diagnose_meraki_start": runs++; window.__lastRun = `dm${runs}`; return Promise.resolve(window.__lastRun);
        case "diagnose_cancel": return Promise.resolve(true);
        default: return Promise.resolve([]);
      }
    },
  };
}, { p: project, clip: CLIPBOARD });
page.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));
await page.goto(URL, { waitUntil: "networkidle" });
await settle(page);

const sent = (cmd) => page.evaluate((c) => window.__calls.filter((x) => x.cmd === c).map((x) => x.args), cmd);
const count = async (cmd) => (await sent(cmd)).length;
const last = async (cmd) => (await sent(cmd)).at(-1);
const emit = async (event, payload) => { await page.evaluate(([e, p]) => window.__emit(e, p), [event, payload]); await settle(page); };
const stub = (fn, arg) => page.evaluate(fn, arg);
const pageText = () => page.evaluate(() => document.body.innerText);
const inputValues = () => page.evaluate(() => [...document.querySelectorAll("input, textarea")].map((i) => i.value));

// ================================================= the application's Settings: no FMC and ISE
await page.locator('[data-action="app-settings"]').click();
await settle(page);
{
  const entries = await page.locator(".cv-settings-nav-item").evaluateAll((els) => els.map((el) => el.dataset.section));
  check("the application's Settings has no FMC and ISE entry and no page for it: they are each project's",
    entries.length > 0 && !entries.includes("managers") && (await page.locator('[data-region="managers"], [data-region="managers-moved"]').count()) === 0, JSON.stringify(entries));
  check("and asks Rust for no connection from the start screen",
    (await page.evaluate(() => window.__calls.filter((c) => c.cmd.startsWith("manager_connection")).length)) === 0);
  check("the application's lead names FMC and ISE among each project's own", /Meraki, FMC and ISE, host keys/.test(await pageText()));
}

// ================================================= Settings > Known advisories
await openSettingsSection(page, "advisories");
const advSet = page.locator('[data-region="advisories-settings"]');
{
  const toggles = advSet.locator(".cv-advisories-toggles label");
  const titles = await toggles.evaluateAll((ls) => ls.map((l) => l.getAttribute("title") ?? ""));
  check("each online source is a switch with a tooltip", titles.length === 4 && titles.every((x) => x.length > 10), JSON.stringify(titles));
  check("the switches show what Rust has", (await advSet.locator('[data-field="advisories-on-cisco"]').isChecked()) && !(await advSet.locator('[data-field="advisories-on-paloAlto"]').isChecked()));
  await advSet.locator('[data-field="advisories-on-paloAlto"]').click();
  await settle(page);
  const a = await last("advisories_setting_set");
  check("turning one on tells Rust which", a?.source === "paloAlto" && a.on === true && (await advSet.locator('[data-field="advisories-on-paloAlto"]').isChecked()), JSON.stringify(a));
  const keyTitles = await advSet.locator('[data-field^="advisories-cisco"], [data-field="advisories-nvdKey"]').evaluateAll((fs) => fs.map((f) => f.getAttribute("title") ?? ""));
  check("each key field has a tooltip saying what goes in it", keyTitles.length === 3 && keyTitles.every((x) => x.length > 10), JSON.stringify(keyTitles));
  check("no key is typed into the page: the key fields have no input", (await advSet.locator('[data-field^="advisories-cisco"] input, [data-field="advisories-nvdKey"] input').count()) === 0);
  check("a key the keychain could not be asked about is not said to be missing", /could not be read/.test(await advSet.locator('[data-field="advisories-ciscoClientSecret"]').innerText()) && !/Not saved/.test(await advSet.locator('[data-field="advisories-ciscoClientSecret"]').innerText()));
  check("a key not saved says so", /Not saved/.test(await advSet.locator('[data-field="advisories-nvdKey"]').innerText()));
  await advSet.locator('[data-action="advisories-paste-nvdKey"]').click();
  await settle(page);
  check("Paste asks Rust to read that key from the clipboard", (await last("advisories_key_import"))?.which === "nvdKey");
  check("the key is then said to be saved, and its value is nowhere in the page",
    /Saved in the system keychain/.test(await advSet.locator('[data-field="advisories-nvdKey"]').innerText()) && !(await pageText()).includes(CLIPBOARD) && !(await inputValues()).includes(CLIPBOARD));
  await advSet.locator('[data-action="advisories-forget-nvdKey"]').click();
  check("Forget asks first, and keeping it forgets nothing", /Forget the NVD/i.test(await answerAsk(page, false) ?? "") && !(await last("advisories_key_forget")));
  await advSet.locator('[data-action="advisories-forget-nvdKey"]').click();
  await answerAsk(page, true);
  check("Forget asks Rust to forget it", (await last("advisories_key_forget"))?.which === "nvdKey" && /Not saved/.test(await advSet.locator('[data-field="advisories-nvdKey"]').innerText()));
}
await page.locator('[data-action="app-settings"]').click();
await settle(page);

// ================================================= the project
await page.locator(".cv-project-open").first().click();
await settle(page);

// ------------------------------------------------- the project's Settings > FMC and ISE
await page.locator(".cv-nav-item", { hasText: /^Settings$/ }).click();
await settle(page);
await openSettingsSection(page, "managers");
const managers = page.locator('[data-region="managers"]');
check("the project's Settings has FMC and ISE, none of its own at first", (await managers.count()) === 1 && /No FMC or ISE connection is saved in this project/.test(await managers.innerText()));
{
  const earlier = managers.locator('[data-region="managers-before"]');
  const text = await earlier.innerText().catch(() => "");
  check("a connection saved before they were per project is listed apart, under its own heading, with Use in this project and Delete",
    /Connections saved before they were per project/.test(text) && /Old ISE/.test(text) && /192\.0\.2\.50/.test(text)
      && (await earlier.locator('[data-action="managers-use-here"]').count()) === 1 && (await earlier.locator('[data-action="managers-delete-before"]').count()) === 1, text);
  check("nothing is given to the project by itself", (await count("manager_connection_adopt")) === 0 && (await managers.locator('[data-region="managers-list"]').count()) === 0);
  await earlier.locator('[data-action="managers-use-here"]').click();
  await settle(page);
  check("Use in this project asks Rust to copy that one into the open project", JSON.stringify(await last("manager_connection_adopt")) === JSON.stringify({ projectId: "p1", id: "old-1" }), JSON.stringify(await last("manager_connection_adopt")));
  const row = managers.locator('[data-region="managers-list"] tbody tr');
  check("it is then one of the project's connections, its kept certificate with it, and says so",
    (await row.count()) === 1 && /Old ISE/.test(await row.innerText()) && /Kept/.test(await row.innerText()) && /Old ISE is now one of this project.s connections/.test(await managers.innerText()));
  check("and stays offered for other projects until deleted", (await earlier.count()) === 1);
  await earlier.locator('[data-action="managers-delete-before"]').click();
  check("Delete asks first, naming the connection", /Old ISE/.test(await answerAsk(page, true) ?? ""));
  check("Delete asks Rust to delete the one saved before, and it goes from the list",
    JSON.stringify(await last("manager_connection_delete_before")) === JSON.stringify({ projectId: "p1", id: "old-1" }) && (await earlier.count()) === 0 && (await row.count()) === 1);
  await row.locator("button", { hasText: "Remove" }).click();
  await answerAsk(page, true);
  check("the project's copy is removed with Remove", /No FMC or ISE connection is saved in this project/.test(await managers.innerText()));
}
await managers.locator('[data-action="managers-add"]').click();
await settle(page);
const form = managers.locator('[data-region="managers-form"]');
check("Add a connection opens the form on an FMC", (await form.count()) === 1 && (await form.locator("select").first().inputValue()) === "fmc");
check("Save waits for a name, an address, a user and a password", await form.locator('[data-action="managers-save"]').isDisabled());
await form.locator('[data-region="managers-howto-fmc"]').click();
await settle(page);
check("the help button says how to make the FMC login", /REST API Preferences/.test(await managers.locator('[data-hint="managers-howto-fmc"]').innerText().catch(() => "")));
check("the address field says what it takes", /host name or address/.test((await form.locator("label", { hasText: "Address" }).getAttribute("title")) ?? ""));
const field = (name) => form.locator("label", { hasText: new RegExp(`^${name}`) }).locator("input");
await field("Name").fill("Example FMC");
await field("Address").fill("fmc.example.net");
await field("User").fill("corelens-api");
await field("Password").fill(PASSWORD);
check("the password is typed into a hidden field", (await field("Password").getAttribute("type")) === "password");
check("and Save is offered", !(await form.locator('[data-action="managers-save"]').isDisabled()));
await form.locator('[data-action="managers-save"]').click();
await settle(page);
{
  const a = await last("manager_connection_save");
  check("Save sends the open project, kind, name, address, user and the password to Rust once", a?.projectId === "p1" && a?.id === null && a.kind === "fmc" && a.label === "Example FMC" && a.host === "fmc.example.net" && a.username === "corelens-api" && a.secret === PASSWORD, JSON.stringify(a));
  const row = managers.locator('[data-region="managers-list"] tbody tr');
  const rowText = await row.innerText().catch(() => "");
  check("the connection is listed with its certificate not trusted yet", (await row.count()) === 1 && /Example FMC/.test(rowText) && /fmc\.example\.net/.test(rowText) && /Not trusted yet: use Test connection/.test(rowText), rowText);
  check("it says it was saved", /Saved\./.test(await managers.innerText()));
  check("after saving, the password is nowhere in the page, not even in a field", !(await pageText()).includes(PASSWORD) && !(await inputValues()).includes(PASSWORD));
  const listed = await page.evaluate(() => window.__calls.filter((c) => c.cmd === "manager_connections").length);
  check("the list is read again from Rust after the save", listed >= 2, String(listed));
}
// Changing it: the password field starts empty and leaving it so keeps the saved one.
await managers.locator('[data-region="managers-list"] button', { hasText: "Change" }).click();
await settle(page);
check("Change opens the form with the password empty, saying an empty one keeps what is saved",
  (await field("Password").inputValue()) === "" && /Leave empty to keep/.test((await field("Password").getAttribute("placeholder")) ?? ""));
await field("Name").fill("Example FMC primary");
await form.locator('[data-action="managers-save"]').click();
await settle(page);
{
  const a = await last("manager_connection_save");
  check("a change without a new password sends none", a?.id && a.secret === null && a.label === "Example FMC primary", JSON.stringify(a));
}
// Test connection: the certificate is shown and the login waits until it is trusted.
const FP1 = "1a".repeat(32);
const FP2 = "2b".repeat(32);
await stub((fp) => { window.__stub.cert = fp; }, FP1);
{
  const row = managers.locator('[data-region="managers-list"] tbody tr').first();
  const testBtn = row.locator('[data-action="managers-test"]');
  check("each connection offers Test connection, saying the login waits for a trusted certificate",
    (await testBtn.count()) === 1 && /only with a certificate that is kept or that you trust/.test((await testBtn.getAttribute("title")) ?? ""));
  await testBtn.click();
  await settle(page);
  const id = await stub(() => window.__stub.managers[0].id);
  const a = await last("manager_connection_test");
  check("Test connection asks Rust to test that connection of the open project, trusting nothing", a?.projectId === "p1" && a?.id === id && a.trust === null, JSON.stringify(a));
  const result = managers.locator(`[data-region="managers-test-result"][data-id="${id}"]`);
  const text = await result.innerText().catch(() => "");
  check("the result is shown under the connection with the time of the test", (await result.count()) === 1 && /Tested /.test(text) && /Reachable\./.test(text), text);
  check("it shows the certificate: subject, issuer, valid until and SHA-256 fingerprint",
    /Subject: CN=fmc\.example\.net/.test(text) && /Issuer: CN=fmc\.example\.net/.test(text) && /Valid until: 2028-01-01/.test(text) && text.includes(`SHA-256 fingerprint: ${FP1}`), text);
  const trust = result.locator('[data-action="managers-trust"]');
  check("a certificate not kept yet waits for Trust this certificate, nothing sent with the login",
    (await trust.count()) === 1 && /No certificate is kept for this connection yet/.test(text) && /Nothing has been sent with the login/.test(text) && !/Sign-in/.test(text) && (await stub(() => window.__stub.signIns ?? 0)) === 0, text);
  await trust.click();
  await settle(page);
  const b = await last("manager_connection_test");
  check("Trust this certificate tests again, trusting the fingerprint shown", b?.id === id && b.trust === FP1, JSON.stringify(b));
  const after = await result.innerText().catch(() => "");
  check("then the certificate is kept and the sign-in is accepted, with the FMC's version and domains",
    /trusted and kept/.test(after) && /Sign-in accepted\./.test(after) && /Version: 7\.7\.0 \(build 91\)/.test(after) && /Domains: Global, Global\/Lab/.test(after) && (await result.locator('[data-action="managers-trust"]').count()) === 0, after);
  check("and the list says the certificate is kept", /Kept/.test(await row.innerText()));
  // The server shows another certificate: both fingerprints and a warning.
  await stub((fp) => { window.__stub.cert = fp; }, FP2);
  const signIns = await stub(() => window.__stub.signIns);
  await testBtn.click();
  await settle(page);
  const changed = await result.innerText().catch(() => "");
  check("a changed certificate shows both fingerprints and a warning",
    changed.includes(`Kept: ${FP1}`) && changed.includes(`Presented now: ${FP2}`) && /Warning: this is not the certificate kept/.test(changed) && (await result.locator('[data-hint="managers-test-trust"][role="alert"]').count()) === 1, changed);
  check("and nothing is sent with the login until it is trusted", (await stub(() => window.__stub.signIns)) === signIns && (await result.locator('[data-action="managers-trust"]').count()) === 1);
  // Trusted, and the login refused: said plainly, sent once.
  await stub(() => { window.__stub.refuse = true; });
  await result.locator('[data-action="managers-trust"]').click();
  await settle(page);
  const refused = await result.innerText().catch(() => "");
  check("a refused sign-in is said plainly, and the login was sent once",
    /Sign-in refused: The FMC refused the login \(HTTP 401\)/.test(refused) && /sent once and not again/.test(refused) && (await stub(() => window.__stub.signIns)) === signIns + 1 && (await last("manager_connection_test"))?.trust === FP2, refused);
  check("the password is nowhere in the page after testing", !(await pageText()).includes(PASSWORD) && !(await inputValues()).includes(PASSWORD));
  // Unreachable: where it failed, in plain words.
  await stub(() => { window.__stub.unreachable = true; window.__stub.refuse = false; });
  await testBtn.click();
  await settle(page);
  const down = await result.innerText().catch(() => "");
  check("an unreachable host says where it failed", /Not reachable at the connection \(TCP\): fmc\.example\.net refused the connection on port 443/.test(down), down);
  await stub(() => { window.__stub.unreachable = false; });
}
// The certificate the first connection saw is kept; Forget certificate lets the next one be kept.
await stub(() => { window.__stub.managers = window.__stub.managers.map((m) => ({ ...m, pinned: true })); });
await page.locator(".cv-nav-item", { hasText: /^Diagram$/ }).click();
await settle(page);
await page.locator(".cv-nav-item", { hasText: /^Settings$/ }).click();
await settle(page);
await openSettingsSection(page, "managers");
{
  const row = managers.locator('[data-region="managers-list"] tbody tr');
  check("a connection whose certificate was seen says it is kept", /Kept/.test(await row.innerText()));
  const forget = row.locator("button", { hasText: "Forget certificate" });
  check("and offers to forget it, saying when to", (await forget.count()) === 1 && /new certificate is genuine/.test((await forget.getAttribute("title")) ?? ""));
  await forget.click();
  check("Forget certificate asks first, naming the connection", /Example FMC primary/.test(await answerAsk(page, true) ?? ""));
  const id = (await stub(() => window.__stub.managers[0].id));
  check("Forget certificate asks Rust to forget that connection's, in the open project", (await last("manager_connection_forget_pin"))?.id === id && (await last("manager_connection_forget_pin"))?.projectId === "p1");
  check("and says so, the list read again", /certificate kept for Example FMC primary is forgotten/.test(await managers.innerText()) && /Not trusted yet: use Test connection/.test(await row.innerText()));
  await row.locator("button", { hasText: "Remove" }).click();
  check("Remove asks first, and keeping it removes nothing", /Remove Example FMC primary/.test(await answerAsk(page, false) ?? "") && (await row.count()) === 1);
  await row.locator("button", { hasText: "Remove" }).click();
  await answerAsk(page, true);
  check("Remove deletes the connection", (await last("manager_connection_delete"))?.id === id && (await last("manager_connection_delete"))?.projectId === "p1" && /No FMC or ISE connection is saved/.test(await managers.innerText()));
}
// A cloud-delivered FMC takes a region and a token, no address or user.
await managers.locator('[data-action="managers-add"]').click();
await settle(page);
await form.locator("select").first().selectOption("cdfmc");
await settle(page);
check("a cloud-delivered FMC asks for a region and a token, not an address or a user",
  (await form.locator("label", { hasText: /^Region/ }).count()) === 1 && (await form.locator("label", { hasText: /^API token/ }).count()) === 1 && (await form.locator("label", { hasText: /^User/ }).count()) === 0);
await form.locator("button", { hasText: "Cancel" }).click();
await settle(page);
check("every FMC and ISE call names the open project and no other",
  (await page.evaluate(() => window.__calls.filter((c) => c.cmd.startsWith("manager_connection")).every((c) => c.args.projectId === "p1"))));
await page.locator(".cv-nav-item", { hasText: /^Diagram$/ }).click();
await settle(page);


// ------------------------------------------------- an API change through the Meraki Dashboard
const apiChange = (id, proposal, over = {}) => ({
  id, projectId: "p1", source: "chat", proposer: "Corelens chat (anthropic, claude-opus-5-5)", createdMs: Date.now(), proposal, touchesSecret: false,
  status: "pending", decidedMs: null, decidedBy: "", note: "", downloads: [], before: [], beforeTouchesSecret: false, after: [], created: [], applied: 0,
  exchanges: [], deployment: null, verification: [], rollbackDeployment: null, updatedMs: Date.now(), ...over,
});
const merakiProposal = {
  target: "meraki", host: "api.meraki.com", credentialId: "meraki-application-key",
  touches: { organization: "Example Org", network: "Branch Office 1", device: null, object: null, name: "Guest wifi" },
  title: "Move Guest wifi to 5 GHz only", why: "The 2.4 GHz channels are crowded.",
  evidence: ["Channel use on 2.4 GHz averaged 41% over 24 hours"],
  settings: [{ name: "Band selection", before: "Dual band operation", after: "5 GHz band only" }],
  steps: [{ method: "PUT", path: "/networks/N_1/wireless/ssids/2", body: { bandSelection: "5 GHz band only" }, read: "/networks/N_1/wireless/ssids/2", what: "Sets the SSID's band selection" }],
  expect: [{ path: "/networks/N_1/wireless/ssids/2", pointer: "/bandSelection", value: "5 GHz band only" }],
  risk: "Low: clients that only speak 2.4 GHz can no longer join", blastRadius: "One SSID on one network",
  deployTo: [], manualSteps: ["Wireless > Access control, choose Guest wifi, set Band selection to 5 GHz band only, Save"], undoSteps: [],
};
const fmcProposal = {
  target: "fmc", host: "fmc.example.net", credentialId: "m-1",
  touches: { organization: null, network: null, device: "FTD-EDGE-1", object: "Block-Telnet", name: "Block-Telnet" },
  title: "Block telnet at the edge", why: "Telnet reaches the management network from outside.",
  evidence: ["Rule 4 allows TCP 23 from outside-zone"],
  settings: [{ name: "Rule 4 action", before: "Allow", after: "Block" }],
  steps: [{ method: "PUT", path: "/api/fmc_config/v1/domain/D1/policy/accesspolicies/AP1/accessrules/R4", body: { action: "BLOCK" }, read: "/api/fmc_config/v1/domain/D1/policy/accesspolicies/AP1/accessrules/R4", what: "Changes the rule's action" }],
  expect: [], risk: "Medium: anything still using telnet stops", blastRadius: "Two firewalls share this policy",
  deployTo: [{ id: "dev-1", name: "FTD-EDGE-1" }, { id: "dev-2", name: "FTD-EDGE-2" }], manualSteps: [], undoSteps: [],
};
const dialog = page.locator('[data-region="api-change-approval"]');
await stub((c) => { window.__stub.apiChanges = [c]; }, apiChange("api-m1", merakiProposal));
await emit("corelens://api-change", apiChange("api-m1", merakiProposal));
{
  check("a Meraki change that arrives opens its approval", (await dialog.count()) === 1 && (await dialog.getAttribute("data-change")) === "api-m1");
  const text = await dialog.innerText();
  check("it shows the title, why and the evidence", /Move Guest wifi to 5 GHz only/.test(text) && /crowded/.test(text) && /averaged 41%/.test(text), text);
  const target = await dialog.locator('[data-hint="api-change-target"]').innerText();
  check("it says it goes through the Meraki Dashboard at its host, and what it touches", /Meraki Dashboard · api\.meraki\.com/.test(target) && /Touches Guest wifi/.test(target), target);
  const where = await dialog.locator('[data-hint="api-change-where"]').innerText().catch(() => "");
  check("it names the organisation and the network the change is in", /Example Org/.test(where) && /Branch Office 1/.test(where), where);
  const settingsRows = await dialog.locator('[data-region="api-change-settings"] tbody tr').allInnerTexts();
  check("each setting is shown before and after", settingsRows.length === 1 && /Band selection\s+Dual band operation\s+5 GHz band only/.test(settingsRows[0]), settingsRows.join(" | "));
  const steps = await dialog.locator('[data-region="api-change-steps"] li').allInnerTexts();
  check("each API call is listed with its method, path and what it sets", steps.length === 1 && /PUT \/networks\/N_1\/wireless\/ssids\/2/.test(steps[0]) && /bandSelection becomes 5 GHz band only/.test(steps[0]), steps.join(" | "));
  const risk = await dialog.locator('[data-hint="api-change-risk"]').innerText();
  check("its risk and what it reaches are shown", /Risk:.*only speak 2\.4 GHz/.test(risk) && /Reaches:.*One SSID on one network/.test(risk), risk);
  check("a Meraki change deploys nothing", (await dialog.locator('[data-hint="api-change-deploy"]').count()) === 0);
  check("the dialog asks for the name to be typed", /Type Guest wifi to approve/.test(text));
}
const approve = dialog.locator('[data-action="api-change-approve"]');
const typed = dialog.locator('[data-field="api-change-typed"]');
check("Approve is off until the name is typed", await approve.isDisabled());
await typed.fill("Guest");
check("a part of the name does not approve", await approve.isDisabled());
await typed.fill("Guest wifi");
check("the whole name does", !(await approve.isDisabled()));
// The proposal as a document, downloaded twice: nothing decided.
await dialog.locator('[data-action="api-change-download-md"]').click();
await settle(page);
await dialog.locator('[data-action="api-change-download-pdf"]').click();
await settle(page);
{
  const asked = await sent("proposal_download");
  check("Download proposal asks for the change as Markdown and as PDF", asked.length === 2 && asked[0].id === "api-m1" && asked[0].format === "md" && asked[1].format === "pdf", JSON.stringify(asked));
  const picks = (await sent("pick_export_target")).map((x) => x.filename);
  check("and saves each where the save dialog said", (await count("save_export")) === 2 && /proposal-api-m1\.md$/.test(picks[0]) && /proposal-api-m1\.pdf$/.test(picks[1]), JSON.stringify(picks));
  check("downloading decides nothing and leaves the dialog open", (await count("api_change_decide")) === 0 && (await dialog.count()) === 1);
}
await approve.click();
await settle(page);
{
  const a = await last("api_change_decide");
  check("Approve sends approve=true with the name typed", a?.id === "api-m1" && a.approve === true && a.typed === "Guest wifi", JSON.stringify(a));
  check("the dialog then follows the change: being made", /Being made/.test(await dialog.locator('[data-hint="api-change-status"]').innerText()));
}
// Rust's events: applied and read back.
const verified = apiChange("api-m1", merakiProposal, {
  status: "verified", applied: 1, decidedMs: Date.now(), decidedBy: "engineer",
  before: [{ step: 0, path: "/networks/N_1/wireless/ssids/2", body: { bandSelection: "Dual band operation" } }],
  exchanges: [
    { atMs: Date.now(), phase: "read", method: "GET", path: "/networks/N_1/wireless/ssids/2", ok: true, said: "200" },
    { atMs: Date.now(), phase: "apply", method: "PUT", path: "/networks/N_1/wireless/ssids/2", ok: true, said: "200" },
  ],
  verification: [{ path: "/networks/N_1/wireless/ssids/2", pointer: "/bandSelection", expected: "5 GHz band only", found: "5 GHz band only", ok: true }],
});
await emit("corelens://api-change", verified);
{
  check("an event that it was made and read back updates the status", /Made and read back as expected/.test(await dialog.locator('[data-hint="api-change-status"]').innerText()));
  check("the calls made and the read-back are listed", (await dialog.locator('[data-region="api-change-calls"] li').count()) === 2 && /bandSelection: 5 GHz band only = 5 GHz band only/.test(await dialog.locator('[data-region="api-change-verification"]').innerText()));
  const steps = await dialog.locator('[data-region="api-change-steps"] li').allInnerTexts();
  check("with what was read before, each setting reads before and after", /bandSelection: Dual band operation, becomes 5 GHz band only/.test(steps[0]), steps[0]);
  const rb = dialog.locator('[data-action="api-change-rollback"]');
  check("Roll back is offered, off until the name is typed", (await rb.count()) === 1 && (await rb.isDisabled()) && /Type Guest wifi to roll back/.test(await dialog.innerText()));
  await typed.fill("Guest wifi");
  await rb.click();
  await settle(page);
  const a = await last("api_change_rollback");
  check("Roll back sends the name typed", a?.id === "api-m1" && a.typed === "Guest wifi", JSON.stringify(a));
}
await emit("corelens://api-change", { ...verified, status: "rolledBack" });
check("a rollback that finished says so and offers nothing more", /Rolled back/.test(await dialog.innerText()) && (await dialog.locator('[data-action="api-change-rollback"]').count()) === 0);
await dialog.locator('[data-action="api-change-close"]').click();
await settle(page);
check("Close puts it away", (await dialog.count()) === 0);

// ------------------------------------------------- an API change through an FMC, denied
// Before it is approved the dialog reads, through api_change_preflight,
// the FMC's own name for each device it deploys to and what already
// waits there; a rollback's limits come with the change.
const ROLLBACK_LIMIT = "A rule deleted from an ordered list is not re-created in its place.";
const f1 = apiChange("api-f1", fmcProposal, { rollbackLimits: [ROLLBACK_LIMIT] });
await stub((c) => {
  window.__stub.apiChanges.push(c);
  window.__stub.preflight["api-f1"] = [
    { id: "dev-1", shown: "FTD-EDGE-1", named: "FTD-EDGE-1", listed: true, pending: ["EDGE-POLICY (AccessPolicy)", "Interfaces (PG.PLATFORM.PixInterface), changed by api-writer"] },
    { id: "dev-2", shown: "FTD-EDGE-2", named: "FTD-EDGE-2", listed: false, pending: [] },
  ];
}, f1);
await emit("corelens://api-change", f1);
{
  check("an FMC change reads its devices from the FMC through api_change_preflight", JSON.stringify(await last("api_change_preflight")) === JSON.stringify({ id: "api-f1" }));
  const pre = dialog.locator('[data-region="api-change-deploy-check"]');
  const dev1 = await pre.locator('[data-device="dev-1"]').innerText().catch(() => "");
  const dev2 = await pre.locator('[data-device="dev-2"]').innerText().catch(() => "");
  check("each device is shown with the FMC's name for it", /The devices it deploys to, as the FMC names them/.test(await pre.innerText().catch(() => "")) && /FTD-EDGE-1 \(dev-1\)/.test(dev1) && /FTD-EDGE-2 \(dev-2\)/.test(dev2), `${dev1} | ${dev2}`);
  check("and what already waits on it, sent with this deployment", /Already waiting on it, and sent with this deployment: EDGE-POLICY \(AccessPolicy\), Interfaces \(PG\.PLATFORM\.PixInterface\), changed by api-writer/.test(dev1), dev1);
  check("a device with nothing else waiting says so", /Nothing else waits on it/.test(dev2) && (await pre.locator("li.is-failed").count()) === 0, dev2);
  await typed.fill("Block-Telnet");
  check("with the names as the FMC has them, the name typed approves", !(await approve.isDisabled()));
  await typed.fill("");
  await dialog.locator("details", { hasText: "How it is rolled back" }).locator("summary").click();
  const limits = await dialog.locator('[data-region="api-change-rollback-limits"] li').allInnerTexts();
  check("what a rollback cannot put back is said", /What a rollback cannot put back:/.test(await dialog.innerText()) && limits.length === 1 && limits[0] === ROLLBACK_LIMIT, limits.join(" | "));
  check("an FMC change opens its own approval", (await dialog.getAttribute("data-change")) === "api-f1");
  const target = await dialog.locator('[data-hint="api-change-target"]').innerText();
  check("it says it goes through the Firewall Management Center at its host", /Firewall Management Center · fmc\.example\.net/.test(target) && /Touches Block-Telnet/.test(target), target);
  const where = await dialog.locator('[data-hint="api-change-where"]').innerText().catch(() => "");
  check("it names the device the change is on", /FTD-EDGE-1/.test(where), where);
  const deploy = await dialog.locator('[data-hint="api-change-deploy"]').innerText().catch(() => "");
  check("and the devices it deploys to", /Then deploys to:.*FTD-EDGE-1 \(dev-1\), FTD-EDGE-2 \(dev-2\)/.test(deploy), deploy);
  check("its settings and calls", /Rule 4 action\s+Allow\s+Block/.test(await dialog.locator('[data-region="api-change-settings"]').innerText()) && /action becomes BLOCK/.test(await dialog.locator('[data-region="api-change-steps"]').innerText()));
  check("its risk and reach", /anything still using telnet stops/.test(await dialog.locator('[data-hint="api-change-risk"]').innerText()) && /Two firewalls/.test(await dialog.locator('[data-hint="api-change-risk"]').innerText()));
  await dialog.locator('[data-action="api-change-deny"]').click();
  await settle(page);
  const a = await last("api_change_decide");
  check("Deny sends approve=false and nothing typed", a?.id === "api-f1" && a.approve === false && a.typed === null, JSON.stringify(a));
  check("and the dialog says nothing was sent", /Denied: nothing was sent/.test(await dialog.innerText()) && (await dialog.locator('[data-action="api-change-approve"]').count()) === 0);
  await dialog.locator('[data-action="api-change-close"]').click();
  await settle(page);
}

// ------------------------------------------------- an FMC change whose device the FMC names otherwise
const f2 = apiChange("api-f2", { ...fmcProposal, touches: { ...fmcProposal.touches, name: "Block-Telnet-2" } });
await stub((c) => {
  window.__stub.apiChanges.push(c);
  window.__stub.preflight["api-f2"] = [
    { id: "dev-1", shown: "FTD-EDGE-1", named: "FTD-EDGE-1", listed: false, pending: [] },
    { id: "dev-2", shown: "FTD-EDGE-2", named: "FTD-BRANCH-9", listed: false, pending: [] },
  ];
}, f2);
await emit("corelens://api-change", f2);
{
  check("a second FMC change opens its approval", (await dialog.getAttribute("data-change")) === "api-f2");
  const bad = await dialog.locator('[data-region="api-change-deploy-check"] li.is-failed').allInnerTexts();
  check("a device the FMC names otherwise is marked and said to stop the change", bad.length === 1 && /The FMC names dev-2 FTD-BRANCH-9, not FTD-EDGE-2: the change will not be made/.test(bad[0]), bad.join(" | "));
  await typed.fill("Block-Telnet-2");
  check("and Approve stays off even with the name typed", await approve.isDisabled());
  await dialog.locator('[data-action="api-change-deny"]').click();
  await settle(page);
  check("it can still be denied", (await last("api_change_decide"))?.id === "api-f2");
  await dialog.locator('[data-action="api-change-close"]').click();
  await settle(page);
}

// ------------------------------------------------- a Meraki change whose key the engineer types
const SLOT = "<secret-typed-at-approval>";
const TYPED_PSK = "FAKE-TYPED-PSK-0001";
const m3 = apiChange(
  "api-m3",
  {
    ...merakiProposal,
    touches: { ...merakiProposal.touches, name: "Guest psk" },
    steps: [{ method: "PUT", path: "/networks/N_1/wireless/ssids/2", body: { psk: SLOT }, what: "Set the guest key" }],
  },
  { secretSlots: [{ step: 0, pointer: "/psk", field: "psk" }] },
);
await stub((c) => { window.__stub.apiChanges.push(c); }, m3);
await emit("corelens://api-change", m3);
{
  check("a change with a secret field opens its approval", (await dialog.getAttribute("data-change")) === "api-m3");
  const field = dialog.locator('[data-field="api-change-secret-value"]');
  check("the field waiting for a secret is asked for in a password field", (await field.count()) === 1 && (await field.getAttribute("type")) === "password" && /Step 1: psk/.test(await dialog.locator('[data-region="api-change-secret-values"]').innerText()));
  await typed.fill("Guest psk");
  check("Approve stays off until the secret is typed", await approve.isDisabled());
  await field.fill(TYPED_PSK);
  check("and is on once it is", !(await approve.isDisabled()));
  check("the value typed is never shown as text", !(await dialog.innerText()).includes(TYPED_PSK));
  await approve.click();
  await settle(page);
  const a = await last("api_change_decide");
  check("Approve sends the value for its field with the name typed", a?.id === "api-m3" && a.approve === true && a.typed === "Guest psk" && JSON.stringify(a.values) === JSON.stringify([{ step: 0, pointer: "/psk", value: TYPED_PSK }]), JSON.stringify({ ...a, values: a?.values?.map((v) => ({ ...v, value: v.value === TYPED_PSK ? "typed" : "other" })) }));
  check("and the field is gone once decided", (await field.count()) === 0);
  await dialog.locator('[data-action="api-change-close"]').click();
  await settle(page);
}

// ------------------------------------------------- an FMC change made but not read back, and one not deployed
const f3 = apiChange("api-f3", { ...fmcProposal, touches: { ...fmcProposal.touches, name: "Block-Telnet-3" } });
await stub((c) => { window.__stub.apiChanges.push(c); }, f3);
await emit("corelens://api-change", f3);
await typed.fill("Block-Telnet-3");
await approve.click();
await settle(page);
await emit("corelens://api-change", { ...f3, status: "unverified", applied: 1, decidedMs: Date.now(), decidedBy: "engineer", verification: [{ path: "/api/fmc_config/v1/domain/D1/policy/accesspolicies/AP1/accessrules/R4", pointer: "/action", expected: "BLOCK", found: null, ok: false, unread: true }] });
{
  const status = await dialog.locator('[data-hint="api-change-status"]').innerText();
  check("a change that could not be read back says so", /Made, but it could not be read back/.test(status), status);
  check("the setting not read is marked not read", /\/action: not read/.test(await dialog.locator('[data-region="api-change-verification"]').innerText().catch(() => "")));
  check("and Roll back is offered, off until the name is typed", (await dialog.locator('[data-action="api-change-rollback"]').count()) === 1 && (await dialog.locator('[data-action="api-change-rollback"]').isDisabled()));
  check("no preflight is read once the change is decided", (await dialog.locator('[data-region="api-change-deploy-check"]').count()) === 0);
}
await emit("corelens://api-change", { ...f3, status: "notDeployed", applied: 1, decidedMs: Date.now(), decidedBy: "engineer", deployment: { task: null, status: "nothing to deploy", ok: true, said: "The FMC listed no pending change for dev-1, dev-2, so no deployment was requested.", nothingPending: true } });
{
  const status = await dialog.locator('[data-hint="api-change-status"]').innerText();
  check("a change made on the FMC but not deployed says so", /Made on the FMC, not deployed/.test(status), status);
  check("with what the deployment said", /listed no pending change/.test(await dialog.locator('[data-hint="api-change-deployment"]').innerText().catch(() => "")));
  check("and Roll back is offered", (await dialog.locator('[data-action="api-change-rollback"]').count()) === 1);
  await typed.fill("Block-Telnet-3");
  await dialog.locator('[data-action="api-change-rollback"]').click();
  await settle(page);
  check("which sends the name typed", JSON.stringify(await last("api_change_rollback")) === JSON.stringify({ id: "api-f3", typed: "Block-Telnet-3" }));
  await dialog.locator('[data-action="api-change-close"]').click();
  await settle(page);
}

// ------------------------------------------------- one that fails
const m2 = apiChange("api-m2", { ...merakiProposal, touches: { ...merakiProposal.touches, name: "Staff wifi" }, title: "Move Staff wifi to 5 GHz only" });
await stub((c) => { window.__stub.apiChanges.push(c); }, m2);
await emit("corelens://api-change", m2);
await typed.fill("Staff wifi");
await approve.click();
await settle(page);
await emit("corelens://api-change", { ...m2, status: "failed", applied: 1, note: "The read-back did not match; the state read before was put back.", exchanges: [{ atMs: Date.now(), phase: "apply", method: "PUT", path: "/networks/N_1/wireless/ssids/3", ok: false, said: "400 Bad Request" }] });
{
  const status = await dialog.locator('[data-hint="api-change-status"]').innerText();
  check("a failed change says so, with Rust's note", /Failed/.test(status) && /state read before was put back/.test(status), status);
  check("the failed call is marked", (await dialog.locator('[data-region="api-change-calls"] li.is-failed').count()) === 1);
  check("a failure Rust already put back offers no rollback", (await dialog.locator('[data-action="api-change-rollback"]').count()) === 0);
}
await emit("corelens://api-change", { ...m2, status: "rollbackFailed", applied: 1, note: "The PUT back was refused." });
{
  check("a failure that could not all be put back offers Roll back", /not everything could be put back/.test(await dialog.innerText()) && (await dialog.locator('[data-action="api-change-rollback"]').count()) === 1);
  check("which needs the name typed", await dialog.locator('[data-action="api-change-rollback"]').isDisabled());
  await typed.fill("Staff wifi");
  await dialog.locator('[data-action="api-change-rollback"]').click();
  await settle(page);
  check("and calls api_change_rollback with it", JSON.stringify(await last("api_change_rollback")) === JSON.stringify({ id: "api-m2", typed: "Staff wifi" }));
  await dialog.locator('[data-action="api-change-close"]').click();
  await settle(page);
}

// ================================================= Meraki live tools
const live = page.locator('[data-region="meraki-live-approval"]');
const liveAsk = (id, over) => ({ id, projectId: "p1", serial: "Q2XX-FAKE-0001", tool: "ping", what: "Pings 192.0.2.1 five times from the device", disruptive: false, why: "To see whether the uplink drops packets", askedBy: "Corelens chat", createdMs: Date.now(), ...over });
await emit("corelens://meraki-live-proposals", [liveAsk("ml-other", { projectId: "p9" })]);
check("a live tool asked for in another project is not shown here", (await live.count()) === 0);
const ping = liveAsk("ml-1");
await stub((l) => { window.__stub.live = l; }, [ping]);
await emit("corelens://meraki-live-proposals", [ping]);
{
  check("a ping the AI asks for opens its approval", (await live.count()) === 1 && (await live.getAttribute("data-proposal")) === "ml-1");
  check("it says which device it runs on", (await live.locator('[data-field="meraki-live-serial"]').innerText()) === "Q2XX-FAKE-0001");
  check("what it runs and why", /Pings 192\.0\.2\.1 five times/.test(await live.locator('[data-field="meraki-live-what"]').innerText()) && /uplink drops packets/.test(await live.locator('[data-field="meraki-live-why"]').innerText()));
  check("that it changes no configuration, and a ping is not marked disruptive", /changes no configuration/.test(await live.innerText()) && !/takes the tested ports/.test(await live.innerText()));
  check("nothing is answered while it waits", (await count("meraki_live_decide")) === 0);
  await live.locator('[data-action="meraki-live-approve"]').click();
  await settle(page);
  check("Approve answers meraki_live_decide with approve=true", JSON.stringify(await last("meraki_live_decide")) === JSON.stringify({ id: "ml-1", approve: true, note: null }));
  check("and the dialog goes when Rust takes it off the list", (await live.count()) === 0);
}
const cable = liveAsk("ml-2", { tool: "cableTest", what: "Runs a cable test on ports 3 and 4", disruptive: true });
await stub((l) => { window.__stub.live = l; }, [cable]);
await emit("corelens://meraki-live-proposals", [cable]);
{
  check("a cable test says it takes the ports' links down", /takes the tested ports’ links down/.test(await live.innerText()) && /ports 3 and 4/.test(await live.innerText()));
  await live.locator('[data-field="meraki-live-note"]').fill("Not during opening hours");
  await live.locator('[data-action="meraki-live-decline"]').click();
  await settle(page);
  check("Decline answers approve=false with the note", JSON.stringify(await last("meraki_live_decide")) === JSON.stringify({ id: "ml-2", approve: false, note: "Not during opening hours" }));
  check("and the dialog goes", (await live.count()) === 0);
}
const third = liveAsk("ml-3", { tool: "arpTable", what: "Reads the ARP table" });
await stub((l) => { window.__stub.live = l; }, [third]);
await emit("corelens://meraki-live-proposals", [third]);
{
  // This dialog opens by itself, over whatever was being typed in: Escape
  // pressed there was meant for that, and a decline is kept in the record.
  // So the key answers nothing here, as on every other approval; it used to
  // decline.
  const before = await count("meraki_live_decide");
  await page.keyboard.press("Escape");
  await settle(page);
  check("Escape decides nothing: no answer is sent and the approval stays", (await count("meraki_live_decide")) === before && (await live.count()) === 1);
  await live.locator('[data-field="meraki-live-note"]').click();
  await page.keyboard.press("Escape");
  await settle(page);
  check("nor from its note", (await count("meraki_live_decide")) === before && (await live.count()) === 1);
  if (await live.count()) { await live.locator('[data-action="meraki-live-decline"]').click(); await settle(page); }
  const a = await last("meraki_live_decide");
  check("Decline does, and runs nothing", (await count("meraki_live_decide")) === before + 1 && a?.id === "ml-3" && a.approve === false, JSON.stringify(a));
  check("and the dialog goes", (await live.count()) === 0);
  check("no live tool was ever approved but the one approved", (await sent("meraki_live_decide")).filter((x) => x.approve).map((x) => x.id).join(",") === "ml-1");
}

// ================================================= known advisories
const approval = page.locator('[data-region="advisories-approval"]');
const resultsBox = page.locator('[data-region="advisories-results"]');
await page.evaluate(() => window.__cvStore.getState().selectOnly("n1", null));
await settle(page);
{
  const button = page.locator('[data-action="advisories-device"]');
  check("the inspector offers Advisories for a device", (await button.count()) === 1 && /software version/.test((await button.getAttribute("title")) ?? ""));
  await button.click();
  await settle(page);
  const planned = await last("advisories_plan");
  check("it asks Rust what a check would send, for that device alone", planned?.devices.length === 1 && planned.devices[0].label === "SW1" && planned.devices[0].software === "17.9.1", JSON.stringify(planned));
  const keys = Object.keys(planned?.devices[0] ?? {}).sort().join(",");
  check("the device is given as vendor, model and software only, no address or serial", keys === "key,label,model,software,vendor", keys);
  check("the approval opens first, and nothing is checked before it", (await approval.count()) === 1 && (await count("advisories_check")) === 0);
  const devices = await approval.locator('[data-field="advisories-devices"] li').allInnerTexts();
  check("it lists the device with its platform and version", devices.length === 1 && /SW1\s+Cisco IOS XE 17\.9\.1/.test(devices[0]), devices.join(" | "));
  check("and the sources asked", /Cisco PSIRT openVuln/.test(await approval.locator('[data-field="advisories-sources"]').innerText()) && /NIST NVD/.test(await approval.locator('[data-field="advisories-sources"]').innerText()));
  const hosts = await approval.locator("section.cv-advisories-host").evaluateAll((s) => s.map((x) => x.dataset.host));
  check("each host it would reach is listed", JSON.stringify(hosts) === '["apix.cisco.com","services.nvd.nist.gov"]', JSON.stringify(hosts));
  const heads = await approval.locator("section.cv-advisories-host").first().locator("th").allInnerTexts();
  check("with the platform, model and version each request carries", /Platform/i.test(heads[0]) && /Model/i.test(heads[1]) && /Version/i.test(heads[2]), heads.join(" | "));
  const sentText = (await approval.locator("section.cv-advisories-host").allInnerTexts()).join("\n");
  check("the requests carry 17.9.1 and C9300-48P and never the name, address or serial", /17\.9\.1/.test(sentText) && /C9300-48P/.test(sentText) && !/SW1|192\.0\.2\.10|FAKE0001/.test(sentText), sentText);
  check("a model a source is not sent says so", /not sent/.test(await approval.locator('section[data-host="apix.cisco.com"]').innerText()));
  check("the list downloaded whole is named with its host", (await approval.locator('[data-host="www.cisa.gov"]').count()) === 1);
  check("it says only platform, model and version are sent", /Only platform, model and software version/.test(await approval.innerText()));
  await approval.locator('[data-action="advisories-approve"]').click();
  await settle(page);
  const a = await last("advisories_check");
  check("Approve and check sends the approval with the same device", a?.approval === "adv-approval-1" && a.devices.length === 1 && a.devices[0].label === "SW1", JSON.stringify(a));
  check("the results replace the approval", (await approval.count()) === 0 && (await resultsBox.count()) === 1);
  const crit = resultsBox.locator('li[data-advisory="EXAMPLE-SA-1"]');
  const critText = await crit.innerText().catch(() => "");
  check("an advisory shows its severity and score, the exploited mark, its id and title", /Critical 9\.8/.test(critText) && /Exploited/.test(critText) && /EXAMPLE-SA-1.*\(CVE-2099-0001\).*made-up web interface flaw/s.test(critText), critText);
  check("where it is fixed and where it came from", /Fixed in 17\.9\.4a/.test(critText) && /Cisco PSIRT openVuln/.test(critText), critText);
  const med = await resultsBox.locator('li[data-advisory="CVE-2099-0002"]').innerText().catch(() => "");
  check("a lower one shows its own severity and the condition it needs", /Medium 5\.3/.test(med) && /only with the web interface on/.test(med) && (await resultsBox.locator('li[data-severity="Medium"]').count()) === 1, med);
  const link = crit.locator("a", { hasText: "Advisory" });
  check("each advisory links to the vendor's page", (await link.getAttribute("href")) === "https://example.invalid/EXAMPLE-SA-1");
  await link.click();
  await settle(page);
  check("and the link opens outside the app", (await last("open_external_url"))?.url === "https://example.invalid/EXAMPLE-SA-1" && page.url().startsWith(URL));
  check("the summary counts the devices and those affected", /1 device checked, 1 with advisories/.test(await resultsBox.locator('[data-hint="advisories-summary"]').innerText()));
  await resultsBox.locator('[data-action="advisories-close"]').click();
  await settle(page);
  check("Close puts it away", (await resultsBox.count()) === 0);
}
// The device's own menu, answered with the built-in list only.
await page.evaluate(() => window.__cvStore.getState().selectNone());
await page.locator(".react-flow__node", { hasText: "FW1" }).first().click({ button: "right" });
await settle(page);
await page.locator(".cv-menu > button.has-submenu", { hasText: "Ask AI and diagnose" }).hover();
await settle(page);
{
  const item = page.locator(".cv-menu button", { hasText: "Check known advisories" });
  check("a device's right-click menu offers Check known advisories", (await item.count()) === 1);
  const checksBefore = await count("advisories_check");
  await item.click();
  await settle(page);
  const planned = await last("advisories_plan");
  check("it plans for that device", planned?.devices.length === 1 && planned.devices[0].label === "FW1" && planned.devices[0].model === "PA-440");
  check("and asks first, checking nothing", (await approval.count()) === 1 && (await count("advisories_check")) === checksBefore);
  check("the request carries PAN-OS 10.2.3 and the model", /panos/.test(await approval.locator('section[data-host="services.nvd.nist.gov"]').innerText()) && /10\.2\.3/.test(await approval.locator('section[data-host="services.nvd.nist.gov"]').innerText()));
  await approval.locator('[data-action="advisories-builtin-only"]').click();
  await settle(page);
  check("Built-in list only declines the online part", (await last("advisories_decline"))?.approval === "adv-approval-1");
  const a = await last("advisories_check");
  check("and checks with no approval", a?.approval === null && a.devices[0].label === "FW1", JSON.stringify(a));
  check("the result says the online sources were not approved", /not approved for this check/.test(await resultsBox.innerText()) && (await resultsBox.locator('[data-hint="advisories-none"]').count()) === 1);
  await resultsBox.locator('[data-action="advisories-close"]').click();
  await settle(page);
}
// Several devices selected: one check for all of them, from the menu of
// any of them and from the selection's inspector.
{
  await page.evaluate(() => {
    const s = window.__cvStore.getState();
    const pg = s.doc.pages.find((p) => p.id === s.doc.activePageId);
    s.onNodesChange(pg.nodes.map((n) => ({ type: "select", id: n.id, selected: ["SW1", "FW1"].includes(n.data?.label) })));
  });
  await settle(page);
  await page.locator(".react-flow__node", { hasText: "FW1" }).first().click({ button: "right" });
  await settle(page);
  await page.locator(".cv-menu > button.has-submenu", { hasText: "Ask AI and diagnose" }).hover();
  await settle(page);
  const item = page.locator(".cv-menu button", { hasText: /^Check advisories for these 2$/ });
  check("two selected devices offer one advisory check for both, beside the one for the device pointed at",
    (await item.count()) === 1 && (await page.locator(".cv-menu button", { hasText: "Check known advisories" }).count()) === 1,
    JSON.stringify(await page.locator(".cv-menu button").allInnerTexts()));
  const checksBefore = await count("advisories_check");
  await item.click();
  await settle(page);
  const planned = await last("advisories_plan");
  check("it plans for both, and checks nothing before it is answered",
    JSON.stringify(planned?.devices.map((d) => d.label).sort()) === '["FW1","SW1"]' && (await approval.count()) === 1 && (await count("advisories_check")) === checksBefore,
    JSON.stringify(planned?.devices.map((d) => d.label)));
  await approval.locator('[data-action="advisories-cancel"]').click();
  await settle(page);
  const button = page.locator('.cv-inspector [data-action="advisories-selection"]');
  check("the inspector of the two offers the same",
    (await button.count()) === 1 && (await button.innerText()).trim() === "Check advisories for these 2", await button.innerText().catch(() => "absent"));
  await page.evaluate(() => window.__cvStore.getState().selectNone());
  await settle(page);
}
// Every device, from the Inventory.
await page.locator(".cv-nav-item", { hasText: /^Inventory$/ }).click();
await settle(page);
{
  const all = page.locator('[data-action="advisories-all"]');
  check("the Inventory offers a check of every device", (await all.count()) === 1);
  const checksBefore = await count("advisories_check");
  await all.click();
  await settle(page);
  const planned = await last("advisories_plan");
  check("it plans for every device", JSON.stringify(planned?.devices.map((d) => d.label).sort()) === '["FW1","SW1","SW2"]', JSON.stringify(planned?.devices.map((d) => d.label)));
  const listed = await approval.locator('[data-field="advisories-devices"] li').allInnerTexts();
  check("the approval lists every device first, one with no version saying why", listed.length === 3 && listed.some((l) => /SW2.*software version is not known/.test(l)), listed.join(" | "));
  check("nothing is checked before it is answered", (await count("advisories_check")) === checksBefore);
  await approval.locator('[data-action="advisories-cancel"]').click();
  await settle(page);
  check("Cancel declines, checks nothing and closes", (await last("advisories_decline"))?.approval === "adv-approval-1" && (await count("advisories_check")) === checksBefore && (await approval.count()) === 0);
}
await page.locator(".cv-nav-item", { hasText: /^Diagram$/ }).click();
await settle(page);

// ================================================= Diagnose
const panel = page.locator('[data-region="diagnose"]');
const finishRun = async () => {
  const runId = await page.evaluate(() => window.__lastRun);
  await emit("corelens://diagnose", { runId, projectId: "p1", kind: "failed", scope: "the whole project", devices: [], device: "", state: "", done: 0, total: 0, command: "", summary: [], error: "stopped by the harness" });
  // One that did not run leaves the form as it was filled in.
  await panel.locator('[data-action="diagnose-run"]').waitFor();
  await settle(page);
};
await page.locator('[data-action="diagnose-open"]').click();
await settle(page);
{
  check("Diagnose asks which Meraki organisations the project has", (await count("meraki_scope")) >= 1);
  check("without one, no Meraki choice is offered", (await panel.locator('[data-field="diagnose-scope-meraki"]').count()) === 0);
  check("and nothing is offered to allow while no device was found outside them", (await panel.locator('[data-region="diagnose-meraki-asked"]').count()) === 0);
  const client = panel.locator('[data-field="diagnose-client"]');
  check("the form has a client field with a tooltip", (await client.count()) === 1 && ((await client.getAttribute("title")) ?? "").length > 10);
  await client.fill("02:00:5e:00:53:01");
  const plansBefore = await count("advisories_plan");
  await panel.locator('[data-action="diagnose-run"]').click();
  await settle(page);
  const a = await last("diagnose_start");
  check("Run sends the client, and no advisory approval when online advisories are off", a?.client === "02:00:5e:00:53:01" && a.advisoryApproval === null && (await count("advisories_plan")) === plansBefore, JSON.stringify(a));
  await finishRun();
  const online = panel.locator('[data-field="diagnose-online-advisories"]');
  check("the online advisories option is off by default and has a tooltip", !(await online.isChecked()) && (((await online.locator("xpath=..").getAttribute("title")) ?? "").length > 10));
  await online.check();
  const starts = await count("diagnose_start");
  await panel.locator('[data-action="diagnose-run"]').click();
  await settle(page);
  check("with it ticked, Run opens the advisory approval first and starts nothing", (await approval.count()) === 1 && (await count("diagnose_start")) === starts);
  check("for the devices the run covers", JSON.stringify((await last("advisories_plan"))?.devices.map((d) => d.label).sort()) === '["FW1","SW1","SW2"]');
  await approval.locator('[data-action="advisories-cancel"]').click();
  await settle(page);
  check("Cancel starts no run and checks nothing", (await count("diagnose_start")) === starts && (await count("advisories_check")) === 2);
  await panel.locator('[data-action="diagnose-run"]').click();
  await settle(page);
  await approval.locator('[data-action="advisories-approve"]').click();
  await settle(page);
  const b = await last("diagnose_start");
  check("Approve starts the run with the approval, and the panel checks nothing itself", (await count("diagnose_start")) === starts + 1 && b?.advisoryApproval === "adv-approval-1" && b.client === "02:00:5e:00:53:01" && (await count("advisories_check")) === 2, JSON.stringify(b));
  await finishRun();
  await panel.locator('[data-action="diagnose-run"]').click();
  await settle(page);
  await approval.locator('[data-action="advisories-builtin-only"]').click();
  await settle(page);
  const c = await last("diagnose_start");
  check("Built-in list only starts the run without the approval", (await count("diagnose_start")) === starts + 2 && c?.advisoryApproval === null, JSON.stringify(c));
  await finishRun();
  await online.uncheck();
}
// A project limited to a Meraki organisation offers its networks.
await panel.locator('[data-region="diagnose-close"]').click();
await settle(page);
// A Meraki device of the project found in an organisation not allowed:
// the panel offers to allow it, through the window's own command.
await stub(() => { window.__stub.asked = [{ organizationId: "o2", organizationName: "Second Org", devices: ["Lobby AP"] }]; });
await page.locator('[data-action="diagnose-open"]').click();
await settle(page);
{
  const offer = panel.locator('[data-region="diagnose-meraki-asked"]');
  check("a device in an organisation not allowed is named with the offer to allow it",
    /Lobby AP of this project: in Second Org, which this project has not been allowed to use/.test(await offer.innerText().catch(() => ""))
      && (await panel.locator('[data-action="diagnose-meraki-allow-o2"]', { hasText: "Allow Second Org for this project" }).count()) === 1);
  await panel.locator('[data-action="diagnose-meraki-allow-o2"]').click();
  await settle(page);
  check("Allow goes through the backend for that organisation, and the offer is gone",
    (await last("meraki_scope_allow"))?.organizationId === "o2" && (await offer.count()) === 0);
}
await panel.locator('[data-region="diagnose-close"]').click();
await settle(page);
await stub(() => { window.__stub.scope = { organizations: [
  { organizationId: "o1", organizationName: "Example Org", networks: [{ id: "N_1", name: "Branch Office 1" }, { id: "N_3", name: "Warehouse" }] },
  { organizationId: "o2", organizationName: "Second Org", networks: [] },
] }; });
await page.locator('[data-action="diagnose-open"]').click();
await settle(page);
{
  const radio = panel.locator('[data-field="diagnose-scope-meraki"]');
  check("with a Meraki scope, Meraki networks is a choice", (await radio.count()) === 1 && !(await radio.isChecked()));
  check("whose networks are not read until it is chosen", (await count("meraki_scope_networks")) === 0);
  await radio.check();
  await settle(page);
  const box = panel.locator('[data-region="diagnose-meraki"]');
  check("choosing it lists the scope's networks, read from the Dashboard", (await count("meraki_scope_networks")) === 1 && (await box.locator('input[type="checkbox"]').count()) === 3 && /Example Org, Second Org/.test(await box.innerText()));
  check("the client field and online advisories are not offered for Meraki", (await panel.locator('[data-field="diagnose-client"]').count()) === 0 && (await panel.locator('[data-field="diagnose-online-advisories"]').count()) === 0);
  check("Run waits for a network to be ticked", await panel.locator('[data-action="diagnose-run"]').isDisabled());
  await box.locator('[data-field="diagnose-meraki-N_1"]').check();
  await box.locator('[data-field="diagnose-meraki-N_3"]').check();
  await panel.locator('[data-field="diagnose-depth"]').selectOption("full");
  await panel.locator('[data-field="diagnose-symptom"]').fill("guests drop off the wifi");
  const starts = await count("diagnose_start");
  await panel.locator('[data-action="diagnose-run"]').click();
  await settle(page);
  const a = await last("diagnose_meraki_start");
  check("Run diagnoses the ticked networks with the application's Meraki key",
    JSON.stringify(a) === JSON.stringify({ credentialId: "meraki-application-key", networkIds: ["N_1", "N_3"], depth: "full", symptom: "guests drop off the wifi" }), JSON.stringify(a));
  check("and starts no device diagnosis", (await count("diagnose_start")) === starts);
  check("the run's progress is shown", (await panel.locator('[data-region="diagnose-progress"]').count()) === 1);
}

console.log(`\n${passed} passed, ${failures} failed`);
await browser.close();
process.exit(failures ? 1 : 0);
