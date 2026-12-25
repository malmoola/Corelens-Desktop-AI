// An administrator's policy in Settings: each setting it manages says
// "Managed by your organisation" and its control is disabled; Support lists
// the policy and where it was read. Without a policy, nothing is managed.
// The stub stands in for the backend; the policy and its file are invented.
import { chromium, settle, openSettingsSection } from "./harness.mjs";

const URL = process.env.CV_URL ?? "http://localhost:5173/";
const NOW = 1756000000000;

let failures = 0;
const check = (name, ok, detail = "") => {
  if (ok) console.log(`ok   ${name}`);
  else { failures++; console.log(`FAIL ${name}${detail ? `  ${detail}` : ""}`); }
};

const ORIGIN = "/etc/corelens-desktop-ai/policy.json";
const POLICY = {
  aiMode: "off",
  aiProviders: null,
  updateCheckOff: true,
  telnetOff: true,
  changesOff: true,
  requireApprover: false,
  auditSyslog: null,
  sharedProjectsOff: true,
  mcpBridgeOff: true,
  entries: [
    { key: "aiMode", value: "off", origin: ORIGIN },
    { key: "updateCheck", value: "off", origin: ORIGIN },
    { key: "telnet", value: "off", origin: ORIGIN },
    { key: "changes", value: "off", origin: ORIGIN },
    { key: "sharedProjects", value: "off", origin: ORIGIN },
    { key: "mcpBridge", value: "off", origin: ORIGIN },
  ],
  problems: [],
  looked: [ORIGIN, "/home/someone/.config/corelens-desktop-ai/policy.json"],
};

const meta = { id: "ap", name: "Policy", customer: "", site: "", ticket: "", engineer: "", description: "", created_at: NOW, updated_at: NOW, archived: false };
// One device with an address: what its right-click menu offers to connect with.
const doc = {
  activePageId: "p1", probes: [],
  pages: [{ id: "p1", name: "Core",
    canvas: { gridEnabled: true, snapEnabled: true, minimap: false, nodeStyle: "glyph" },
    edges: [],
    nodes: [{ id: "a", type: "device", position: { x: 0, y: 0 }, width: 76, height: 76,
      data: { label: "EDGE-SW1", deviceType: "core-switch", tags: [],
        addresses: [{ id: "x", label: "Mgmt", address: "192.0.2.10", isPrimary: true }] } }] }],
};

const browser = await chromium.launch();

/** A fresh page whose backend answers `admin_policy` with `policy`. */
const start = async (policy, { settings = true } = {}) => {
  const page = await browser.newPage({ viewport: { width: 1500, height: 1000 } });
  await page.addInitScript(({ meta, policy, doc }) => {
    window.__calls = [];
    let next = 1;
    window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
    window.__TAURI_INTERNALS__ = {
      transformCallback() { return next++; },
      invoke(cmd, args = {}) {
        window.__calls.push({ cmd, args });
        if (cmd === "plugin:event|listen") return Promise.resolve(next++);
        if (cmd === "list_projects") return Promise.resolve([meta]);
        if (cmd === "load_project") return Promise.resolve({ meta, documentVersion: 1, document: doc });
        if (cmd === "get_settings") return Promise.resolve({ welcomeSeen: "1" });
        if (cmd === "app_info") return Promise.resolve({ version: "2.9.0", dataDir: "/nowhere", documentVersion: 1 });
        if (cmd === "admin_policy") return Promise.resolve(policy ?? []);
        if (cmd === "ai_settings") return Promise.resolve({ localOnly: false, localOnlyApp: false, chatEnabled: false, provider: "anthropic", models: { anthropic: "claude-opus-5-5", openai: "gpt-6-astra", ollama: "qwen3" }, openaiBaseUrl: "https://api.openai.com/v1", openaiStyle: "responses", ollamaBaseUrl: "http://localhost:11434", maxToolCalls: 15, toolOutputChars: 12000, chatRetentionDays: 90, auditRetentionDays: 90, proposalTimeoutMinutes: 10, keys: {}, mayChange: {} });
        if (cmd === "forward_status") {
          const to = policy?.auditSyslog;
          return Promise.resolve({ configured: !!to, enabled: !!to, host: to?.host ?? "", port: to?.port ?? 6514, transport: to?.transport ?? "tls", caPem: null, optedInMs: null, sentSeq: 4, headSeq: 4, pending: 0, lastSentMs: null, lastError: null, lastErrorMs: null, offReason: null });
        }
        if (cmd === "mcp_status") return Promise.resolve({ enabled: false, localOnly: false, listening: false });
        return Promise.resolve([]);
      },
    };
  }, { meta, policy, doc });
  page.on("pageerror", (e) => console.log("PAGE EXCEPTION:", String(e).slice(0, 300)));
  await page.goto(URL, { waitUntil: "networkidle" });
  await settle(page);
  if (!settings) return page;
  await page.locator('[data-action="app-settings"]').click();
  await settle(page);
  return page;
};

/**
 * The project opened and its device's right-click menu shown, with each
 * group opened by the pointer until the telnet entry shows.
 */
const telnetEntry = async (page) => {
  await page.locator(".cv-project-open").first().click();
  await settle(page);
  await page.locator(".react-flow__node", { hasText: "EDGE-SW1" }).first().click({ button: "right" });
  await settle(page);
  const items = page.locator(".cv-menu button", { hasText: "Telnet to this device" });
  for (const group of await page.locator(".cv-menu > button.has-submenu").all()) {
    if (await items.count()) break;
    await group.hover();
    await settle(page);
  }
  return items.first();
};

const managed = (region, key) => region.locator(`[data-managed="${key}"]`);

// ------------------------------------------------- with a policy
let page = await start(POLICY);
check("Settings reads the policy when it opens", (await page.evaluate(() => window.__calls.filter((c) => c.cmd === "admin_policy").length)) >= 1);

await openSettingsSection(page, "updates");
let region = page.locator('[data-region="updates"]');
check("Updates: the check is managed", (await managed(region, "updateCheck").first().innerText()) === "Managed by your organisation");
check("and its button is disabled", await region.locator('[data-action="check-updates"]').isDisabled());
check("and so is the at-start tick", await region.locator('[data-field="update-on-start"]').isDisabled());
check("the label says where the policy was read", (await managed(region, "updateCheck").first().getAttribute("title"))?.includes(ORIGIN));
// Going back to the previous version asks the same address: off with it.
{
  const goBack = region.locator('[data-region="go-back"]');
  check("going back to the previous version is managed by the same key", (await managed(goBack, "updateCheck").count()) === 1 && (await managed(region, "updateCheck").count()) === 2);
  check("and its button is disabled", await goBack.locator('[data-action="ask-previous"]').isDisabled());
}

await openSettingsSection(page, "shared");
region = page.locator('[data-region="shared-settings"]');
check("Shared projects: managed", (await managed(region, "sharedProjects").count()) === 1);
check("and the folder cannot be chosen", await region.locator('[data-action="shared-choose"]').isDisabled());

await openSettingsSection(page, "ai");
region = page.locator('[data-region="ai-chat-settings"]');
check("AI chat: managed", (await managed(region, "aiMode").count()) === 1);
check("and the chat cannot be turned on", await region.locator('[data-field="ai-chat-enabled"]').isDisabled());
region = page.locator('[data-region="ai-mcp"]');
check("the AI bridge: managed", (await managed(region, "mcpBridge").count()) === 1);
check("and it cannot be turned on", await region.locator('[data-field="mcp-enabled"]').isDisabled());

await openSettingsSection(page, "support");
region = page.locator('[data-region="admin-policy"]');
const rows = await region.locator("[data-policy-key]").allInnerTexts();
check("Support lists each key the policy sets", rows.length === POLICY.entries.length, String(rows.length));
check("with its value and where it was read", rows.some((r) => r.includes("updateCheck") && r.includes("off") && r.includes(ORIGIN)), rows.join(" | "));
check("and the places looked in", (await region.locator('[data-hint="policy-looked"]').innerText()).includes(".config/corelens-desktop-ai/policy.json"));
await page.close();

// ------------------------------------------------- the terminal's telnet, on the canvas
// Read at start, before Settings is ever opened: the device's telnet entry
// is still offered, disabled, and says the organisation manages it.
page = await start(POLICY, { settings: false });
{
  const entry = await telnetEntry(page);
  check("the device menu still offers telnet", (await entry.count()) === 1);
  check("telnet is disabled by the policy", await entry.isDisabled());
  const note = entry.locator('[data-managed="telnet"]');
  check("and says it is managed by the organisation", (await note.count()) === 1 && (await note.innerText()) === "Managed by your organisation");
  check("and where the policy was read", (await note.count()) === 1 && (await note.getAttribute("title"))?.includes(ORIGIN));
  check("the policy was read at start", (await page.evaluate(() => window.__calls.filter((c) => c.cmd === "admin_policy").length)) >= 1);
  await entry.click({ force: true }).catch(() => undefined);
  await settle(page);
  check("pressing it opens no telnet session", (await page.evaluate(() => window.__calls.filter((c) => c.cmd === "telnet_open").length)) === 0);
}
await page.close();

// ------------------------------------------------- a policy that could not be read
page = await start({ ...POLICY, entries: [{ key: "aiMode", value: "off", origin: ORIGIN }, { key: "changes", value: "off", origin: ORIGIN }], problems: [`${ORIGIN} could not be read (it is not valid JSON), so AI and changes are off until it is fixed.`] });
await openSettingsSection(page, "support");
check("a policy that could not be read says so in Support", (await page.locator('[data-field="policy-problems"]').innerText()).includes("could not be read"));
await page.close();

// ------------------------------------------------- only local providers, and a syslog server
page = await start({
  ...POLICY,
  aiMode: "allowed",
  aiProviders: ["ollama", "local"],
  auditSyslog: { host: "192.0.2.50", port: 514, transport: "udp" },
  mcpBridgeOff: false,
  entries: [
    { key: "aiProviders", value: "ollama, local", origin: ORIGIN },
    { key: "auditSyslog", value: "udp://192.0.2.50:514", origin: ORIGIN },
  ],
});
await openSettingsSection(page, "ai");
region = page.locator('[data-region="ai-mcp"]');
check("only local providers allowed: the AI bridge is managed by that key", (await managed(region, "aiProviders").count()) === 1);
check("and it cannot be turned on", await region.locator('[data-field="mcp-enabled"]').isDisabled());
{
  const hint = page.locator('[data-hint="ai-local-only-policy-syslog"]');
  check("Local only says the policy's syslog server still gets the ledger", (await hint.count()) === 1 && (await hint.innerText()).includes("192.0.2.50"));
}
// In a project the forwarding page does not say it waits to be turned on.
await page.locator('[data-action="app-settings"]').click();
await settle(page);
await page.locator(".cv-project-open").first().click();
await settle(page);
await page.locator(".cv-nav-item", { hasText: /^Settings$/ }).click();
await settle(page);
await openSettingsSection(page, "audit");
{
  region = page.locator('[data-region="audit-forward"]');
  const words = await region.innerText();
  check("forwarding turned on by the policy says so, and where the records go", /organisation.s policy/.test(words) && /192\.0\.2\.50/.test(words), words);
  check("and never that it is off until turned on", !/until you turn it on|before you turn it on|Local only keeps/.test(words), words);
  check("and it is managed", (await managed(region, "auditSyslog").count()) === 1);
}
await page.close();

// ------------------------------------------------- without one
page = await start(null);
await openSettingsSection(page, "updates");
region = page.locator('[data-region="updates"]');
check("without a policy nothing is managed", (await page.locator("[data-managed]").count()) === 0);
check("and the update button can be pressed", await region.locator('[data-action="check-updates"]').isEnabled());
check("and the previous version can be asked for", await region.locator('[data-action="ask-previous"]').isEnabled());
await openSettingsSection(page, "ai");
check("and the chat can be turned on", await page.locator('[data-field="ai-chat-enabled"]').isEnabled());
check("and Local only says nothing of a policy's syslog server", (await page.locator('[data-hint="ai-local-only-policy-syslog"]').count()) === 0);
await openSettingsSection(page, "support");
check("Support says no policy is set", (await page.locator('[data-hint="policy-none"]').count()) === 1);
await page.close();

page = await start(null, { settings: false });
{
  const entry = await telnetEntry(page);
  check("without a policy the device's telnet entry can be pressed", (await entry.count()) === 1 && (await entry.isEnabled()));
  check("and says nothing of the organisation", (await entry.locator("[data-managed]").count()) === 0);
}
await page.close();

await browser.close();
console.log(failures === 0 ? "\nall checks passed" : `\n${failures} check(s) failed`);
process.exit(failures === 0 ? 0 : 1);
